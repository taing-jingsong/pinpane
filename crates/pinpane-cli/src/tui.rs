//! `pinpane` without a command, in a terminal: an arrow-key menu (↑↓ or j/k, Enter, type to
//! filter lists, Esc to go back). Every action goes through the same code as the commands.

use std::io::{IsTerminal, Write};
use std::sync::OnceLock;

use dialoguer::theme::ColorfulTheme;
use dialoguer::{FuzzySelect, Select};
use pinpane_core::macos::overlay::MediaButton;
use pinpane_core::{Error, WindowInfo};

use crate::ipc::{self, Command, SessionInfo, Target};

/// Someone can answer questions: both input and output are a terminal.
pub fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// The chosen index, or `None` for Esc. Ctrl-C usually arrives as a signal (see
/// [`restore_on_ctrl_c`]); when it arrives as an error instead, it quits the same way.
fn choose(prompt: &str, items: &[String], filter: bool) -> Option<usize> {
    let theme = ColorfulTheme::default();
    let answer = if filter {
        FuzzySelect::with_theme(&theme)
            .with_prompt(prompt)
            .items(items)
            .default(0)
            .interact_opt()
    } else {
        Select::with_theme(&theme)
            .with_prompt(prompt)
            .items(items)
            .default(0)
            .interact_opt()
    };
    answer.unwrap_or_else(|_| {
        // The list hides the cursor; `exit` skips the flush that `print!` would need.
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[?25h\n").and_then(|()| out.flush());
        std::process::exit(130)
    })
}

/// A window from `windows`, chosen in a filterable list.
pub fn pick_window(windows: &[WindowInfo]) -> Option<u64> {
    let items: Vec<String> = windows
        .iter()
        .map(|w| {
            format!(
                "{:<16} {}",
                crate::short(&w.app_name, 16),
                crate::short(&w.title, 60)
            )
        })
        .collect();
    choose("Float which window? (type to filter)", &items, true).map(|i| windows[i].id.0)
}

/// A session from `sessions`, chosen in a list.
pub fn pick_session(sessions: &[SessionInfo]) -> Option<u32> {
    let items: Vec<String> = sessions.iter().map(session_line).collect();
    choose("Which floating window?", &items, false).map(|i| sessions[i].id)
}

fn session_line(s: &SessionInfo) -> String {
    let title = crate::short(&format!("{} — {}", s.window.app_name, s.window.title), 60);
    let video = if s.video { "  ▶ video" } else { "" };
    format!("{:>2}  {title}{video}", s.id)
}

/// Terminal settings when the menu started, for the Ctrl-C handler.
static SAVED: OnceLock<libc::termios> = OnceLock::new();

/// Ctrl-C can kill Pinpane while a list has the terminal in raw mode with the cursor hidden:
/// put both back before exiting.
fn restore_on_ctrl_c() {
    extern "C" fn quit(_: libc::c_int) {
        const SHOW_CURSOR: &[u8] = b"\x1b[?25h\n";
        // Only async-signal-safe calls here.
        unsafe {
            if let Some(t) = SAVED.get() {
                libc::tcsetattr(0, libc::TCSANOW, t);
            }
            libc::write(1, SHOW_CURSOR.as_ptr().cast(), SHOW_CURSOR.len());
            libc::_exit(130);
        }
    }
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut t) == 0 {
            let _ = SAVED.set(t);
        }
        libc::signal(libc::SIGINT, quit as *const () as libc::sighandler_t);
    }
}

pub fn run() -> Result<(), Error> {
    restore_on_ctrl_c();
    loop {
        let sessions: Vec<SessionInfo> = ipc::call(Command::Sessions)?;
        let items = [
            "Pick a window (macOS picker)".to_string(),
            "Float a window".to_string(),
            "Float a video".to_string(),
            "Float a region of the screen (drag a rectangle)".to_string(),
            format!("Floating windows ({})", sessions.len()),
            "Close all floating windows".to_string(),
            "Check setup".to_string(),
            "Stop Pinpane (closes every floating window)".to_string(),
            "Quit this menu".to_string(),
        ];
        let prompt = format!("Pinpane · {} floating", sessions.len());
        let done = match choose(&prompt, &items, false) {
            Some(0) => {
                println!("Click a window in the picker (Esc there to cancel)…");
                crate::open(Target::Pick, None, None, None, crate::Look::default())
            }
            Some(1) => float(false),
            Some(2) => float(true),
            Some(3) => {
                println!("Drag a rectangle (Esc cancels)…");
                let region = Target::Region(None);
                crate::open(region, None, None, None, crate::Look::default())
            }
            Some(4) => manage(&sessions),
            Some(5) => crate::run(crate::Command::Close {
                id: None,
                all: true,
            }),
            Some(6) => crate::run(crate::Command::Doctor),
            Some(7) => return crate::run(crate::Command::Stop),
            _ => return Ok(()),
        };
        if let Err(e) = done {
            eprintln!("error: {e}");
        }
        println!();
    }
}

fn float(video: bool) -> Result<(), Error> {
    match crate::find("", video, false)? {
        Some(id) => {
            let video = video.then_some(true); // Picture in Picture, unless the config says no
            crate::open(Target::Id(id), video, None, None, crate::Look::default())
        }
        None => Ok(()),
    }
}

/// Pick a floating window, then act on it until Esc.
fn manage(sessions: &[SessionInfo]) -> Result<(), Error> {
    let id = match sessions {
        [] => {
            println!("No floating windows.");
            return Ok(());
        }
        [s] => s.id,
        _ => match pick_session(sessions) {
            Some(id) => id,
            None => return Ok(()),
        },
    };
    loop {
        // Fresh each time: the window may have closed, or a setting changed.
        let sessions: Vec<SessionInfo> = ipc::call(Command::Sessions)?;
        let Some(s) = sessions.iter().find(|s| s.id == id) else {
            return Ok(()); // closed meanwhile
        };
        let mut actions: Vec<(String, Action)> = vec![];
        if s.video {
            for (label, button) in [
                ("Play/Pause", MediaButton::PlayPause),
                ("Back 10 s", MediaButton::Back),
                ("Forward 10 s", MediaButton::Forward),
                ("Mute/Unmute", MediaButton::Mute),
            ] {
                actions.push((label.into(), Action::Media(button)));
            }
        }
        let on = |b: bool| if b { "on" } else { "off" };
        actions.extend([
            ("Opacity…".into(), Action::Opacity),
            (
                format!(
                    "Click-through: {} → turn {}",
                    on(s.click_through),
                    on(!s.click_through)
                ),
                Action::ClickThrough(!s.click_through),
            ),
            (
                format!("Bubble: {} → turn {}", on(s.bubble), on(!s.bubble)),
                Action::Bubble(!s.bubble),
            ),
            ("Close".into(), Action::Close),
            ("Back".into(), Action::Back),
        ]);
        let labels: Vec<String> = actions.iter().map(|(l, _)| l.clone()).collect();
        let Some(i) = choose(&session_line(s), &labels, false) else {
            return Ok(());
        };
        let set = |look: crate::Look| crate::set_look(id, look);
        let result = match actions[i].1 {
            Action::Media(button) => {
                ipc::call(Command::Media { id, button }).map(|_: serde_json::Value| ())
            }
            Action::Opacity => {
                let levels = [1.0, 0.75, 0.5, 0.25];
                let items: Vec<String> = levels
                    .iter()
                    .map(|o| format!("{:.0}%", o * 100.0))
                    .collect();
                match choose("Opacity", &items, false) {
                    Some(l) => set(crate::Look {
                        opacity: Some(levels[l]),
                        ..Default::default()
                    }),
                    None => Ok(()),
                }
            }
            Action::ClickThrough(on) => set(crate::Look {
                click_through: Some(on),
                ..Default::default()
            }),
            Action::Bubble(on) => set(crate::Look {
                bubble: Some(on),
                ..Default::default()
            }),
            Action::Close => {
                let _: serde_json::Value = ipc::call(Command::Close { id: Some(id) })?;
                return Ok(());
            }
            Action::Back => return Ok(()),
        };
        if let Err(e) = result {
            eprintln!("error: {e}");
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Media(MediaButton),
    Opacity,
    ClickThrough(bool),
    Bubble(bool),
    Close,
    Back,
}
