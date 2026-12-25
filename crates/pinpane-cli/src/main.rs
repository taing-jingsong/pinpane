//! Pinpane command-line interface (plan §12).
//!
//! Commands that need macOS permissions run in the background process (`daemon.rs`), which is
//! Pinpane.app itself, so the permissions are Pinpane's and not the terminal's (plan §8.5).

#[cfg(target_os = "macos")]
mod config;
#[cfg(target_os = "macos")]
mod daemon;
#[cfg(target_os = "macos")]
mod debug;
#[cfg(target_os = "macos")]
mod ipc;
#[cfg(target_os = "macos")]
mod restore;
#[cfg(target_os = "macos")]
mod tui;
#[cfg(target_os = "macos")]
mod video;

use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use pinpane_core::Error;

#[derive(Parser)]
#[command(
    name = "pinpane",
    version,
    about = "Pin a live view of any window on top of your desktop."
)]
struct Cli {
    /// Without a command, in a terminal: an interactive menu
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List windows that can be floated
    List {
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
        /// Include windows on other desktops (Spaces)
        #[arg(long)]
        all: bool,
    },
    /// Float a live view of a window, until you close it or the window closes
    Open(OpenArgs),
    /// Float only the video in a Chromium browser window: `open --video`
    Video(OpenArgs),
    /// List floating windows (sessions)
    Sessions {
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Change a floating window's opacity, click-through, crop or bubble
    Set {
        /// Session ID, from `pinpane sessions` (optional with one floating window)
        id: Option<u32>,
        #[command(flatten)]
        look: Look,
    },
    /// Control the video in a floating window opened with --video
    Media {
        #[arg(value_enum)]
        action: MediaAction,
        /// Session ID, from `pinpane sessions` (optional with one video window)
        id: Option<u32>,
    },
    /// Close a floating window
    Close {
        /// Session ID, from `pinpane sessions` (optional with one floating window)
        id: Option<u32>,
        /// Close every floating window
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
    /// Check permissions and setup
    Doctor,
    /// Show the config file's path and the settings in effect
    Config,
    /// Start Pinpane when you log in: on or off (with `restore = true` in the config, your
    /// floating windows come back too)
    Login {
        #[arg(value_name = "on|off", value_parser = on_off(), action = clap::ArgAction::Set)]
        on: bool,
    },
    /// Start the background process (other commands start it when needed)
    Start,
    /// Stop the background process and close every floating window
    Stop,
    /// Emergency stop: kill the background process right away, even if it hangs
    Panic,
    /// Print a tab-completion script, e.g. `pinpane completions zsh > ~/.zfunc/_pinpane`
    Completions { shell: clap_complete::Shell },
    /// Internal: run as the background process, inside Pinpane.app (see daemon.rs)
    #[command(hide = true)]
    Daemon,
    /// Developer experiments from Phase 0 (plan §21). They run in this process, so for capture
    /// permission run them inside the app: `scripts/bundle-macos.sh --run debug ...`
    #[command(hide = true, subcommand)]
    Debug(DebugCommand),
}

#[derive(Args)]
struct OpenArgs {
    #[command(flatten)]
    source: Source,
    /// With several matching windows, take the first instead of failing
    #[arg(long)]
    first: bool,
    /// Maximum initial width, in points [default: 480, or the config file's]
    #[arg(long, value_parser = positive)]
    width: Option<f64>,
    /// Maximum initial height, in points [default: 480, or the config file's]
    #[arg(long, value_parser = positive)]
    height: Option<f64>,
    /// Show only the video playing in a Chromium browser window (needs the browser's View >
    /// Developer > Allow JavaScript from Apple Events)
    #[arg(long, conflicts_with = "crop")]
    video: bool,
    /// With --video: crop the browser window to the video instead of using Picture in Picture
    /// (shows the tab in front, so switching tabs hides the video)
    #[arg(long, conflicts_with = "crop")]
    no_pip: bool,
    #[command(flatten)]
    look: Look,
}

#[derive(Args, Default)]
struct Look {
    /// Window opacity, from 0.1 to 1
    #[arg(long, value_parser = opacity)]
    opacity: Option<f64>,
    /// Let clicks pass through the window: on or off. Undo with `pinpane set <ID>
    /// --click-through off`, `pinpane close` or ⌃⌥⌘X
    #[arg(long, value_name = "on|off", value_parser = on_off())]
    click_through: Option<bool>,
    /// Show only part of the window: X,Y,WIDTH,HEIGHT in points from its top-left corner, or off
    #[arg(long, value_name = "X,Y,W,H|off", value_parser = crop, allow_hyphen_values = true)]
    crop: Option<ipc::Crop>,
    /// Shrink to a bubble showing the app's icon (click it to restore): on or off
    #[arg(long, value_name = "on|off", value_parser = on_off())]
    bubble: Option<bool>,
    /// Turn almost transparent while the pointer is over the window, to see what's behind: on or
    /// off (not on video windows)
    #[arg(long, value_name = "on|off", value_parser = on_off())]
    fade: Option<bool>,
}

impl Look {
    fn is_empty(&self) -> bool {
        self.opacity.is_none()
            && self.click_through.is_none()
            && self.crop.is_none()
            && self.bubble.is_none()
            && self.fade.is_none()
    }
}

#[derive(Args)]
#[group(multiple = false)]
struct Source {
    /// Words in the app name or window title, e.g. `brave` (in a terminal, without any:
    /// choose from a list)
    words: Vec<String>,
    /// Window ID, from `pinpane list`
    #[arg(long)]
    window_id: Option<u64>,
    /// App name, e.g. Safari (case-insensitive)
    #[arg(long)]
    app: Option<String>,
    /// Text contained in the window title (case-insensitive)
    #[arg(long)]
    title: Option<String>,
    /// Click the window in the macOS window picker
    #[arg(long)]
    pick: bool,
    /// Float a rectangle of the screen instead of a window: X,Y,WIDTH,HEIGHT in points from the
    /// main display's top-left corner, or nothing to drag one out (Esc cancels)
    #[arg(long, value_name = "X,Y,W,H", num_args = 0..=1, value_parser = region, allow_hyphen_values = true)]
    region: Option<Option<pinpane_core::Rect>>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum MediaAction {
    /// Play if paused, pause if playing
    Toggle,
    /// Back 10 seconds
    Back,
    /// Forward 10 seconds
    Forward,
    /// Mute or unmute
    Mute,
}

#[derive(Subcommand)]
enum DebugCommand {
    /// Capture a window and print FPS, CPU and memory each second (spike E1)
    Capture {
        id: u64,
        #[arg(default_value_t = 10)]
        seconds: u64,
    },
    /// Pick a window in the macOS picker and capture it through the picker's filter (spike E7)
    PickCapture {
        #[arg(default_value_t = 10)]
        seconds: u64,
    },
    /// Post one input event to a window's app (spike E5)
    Poke {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run JavaScript in the active tab of a Chromium browser window, through Apple Events
    /// (spike E11)
    Js { id: u64, code: String },
    /// Act on a window through Accessibility: raise | hit FX FY | press FX FY | scroll FX FY
    /// (spike E8)
    Ax {
        id: u64,
        action: String,
        #[arg(default_value_t = 0.5)]
        fx: f64,
        #[arg(default_value_t = 0.5)]
        fy: f64,
    },
}

fn positive(s: &str) -> Result<f64, String> {
    match s.parse::<f64>() {
        Ok(v) if v >= 50.0 => Ok(v),
        _ => Err("must be a number of at least 50".into()),
    }
}

fn on_off() -> impl clap::builder::TypedValueParser<Value = bool> {
    use clap::builder::TypedValueParser;
    clap::builder::PossibleValuesParser::new(["on", "off"]).map(|s| s == "on")
}

fn crop(s: &str) -> Result<ipc::Crop, String> {
    if s == "off" {
        return Ok(ipc::Crop::Off);
    }
    let n: Vec<f64> = s
        .split(',')
        .map(|v| v.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .map_err(|_| "expected X,Y,WIDTH,HEIGHT (numbers) or off")?;
    match n[..] {
        [x, y, width, height] => Ok(ipc::Crop::Area(pinpane_core::Rect {
            x,
            y,
            width,
            height,
        })),
        _ => Err("expected X,Y,WIDTH,HEIGHT (four numbers) or off".into()),
    }
}

fn region(s: &str) -> Result<pinpane_core::Rect, String> {
    match crop(s) {
        Ok(ipc::Crop::Area(r)) => Ok(r),
        _ => Err("expected X,Y,WIDTH,HEIGHT (four numbers)".into()),
    }
}

fn opacity(s: &str) -> Result<f64, String> {
    match s.parse::<f64>() {
        Ok(v) if (0.1..=1.0).contains(&v) => Ok(v),
        _ => Err("must be a number from 0.1 to 1".into()),
    }
}

/// Sends `look` to session `id`, unless it changes nothing.
fn set_look(id: u32, look: Look) -> Result<(), Error> {
    if !look.is_empty() {
        let _: serde_json::Value = ipc::call(ipc::Command::Set {
            id,
            opacity: look.opacity,
            click_through: look.click_through,
            crop: look.crop,
            bubble: look.bubble,
            fade: look.fade,
        })?;
    }
    Ok(())
}

/// Exit codes are part of the public interface (plan §12): never change them.
fn exit_code(err: &Error) -> u8 {
    match err {
        Error::PermissionDenied => 3,
        Error::WindowNotFound(_) | Error::SessionNotFound(_) => 4,
        Error::DaemonUnreachable(_) => 5,
        _ => 1,
    }
}

fn main() -> ExitCode {
    let command = match Cli::parse().command {
        Some(command) => command,
        #[cfg(target_os = "macos")]
        None if tui::interactive() => return finish(tui::run()),
        // As before the menu existed: scripts get the help text and exit code 2.
        None => {
            eprint!("{}", <Cli as clap::CommandFactory>::command().render_help());
            return ExitCode::from(2);
        }
    };
    finish(run(command))
}

fn finish(result: Result<(), Error>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            if matches!(err, Error::PermissionDenied) {
                eprintln!("Run `pinpane doctor` for details.");
            }
            ExitCode::from(exit_code(&err))
        }
    }
}

#[cfg(target_os = "macos")]
fn run(command: Command) -> Result<(), Error> {
    use ipc::{Command as Ipc, SessionInfo};
    use pinpane_core::{WindowId, WindowInfo};

    match command {
        Command::List { json, all } => {
            let windows: Vec<WindowInfo> = ipc::call(Ipc::List { all })?;
            if json {
                print_json(&windows);
            } else {
                println!(
                    "{:>8}  {:>7}  {:>11}  {:<20}  TITLE",
                    "ID", "PID", "SIZE", "APP"
                );
                for w in &windows {
                    let size = format!("{}x{}", w.bounds.width, w.bounds.height);
                    println!(
                        "{:>8}  {:>7}  {:>11}  {:<20}  {}",
                        w.id.0, w.process_id, size, w.app_name, w.title
                    );
                }
                // A fullscreen terminal is a desktop of its own, so the list can look empty.
                if !all {
                    let every: Vec<WindowInfo> = ipc::call(Ipc::List { all: true })?;
                    match every.len().saturating_sub(windows.len()) {
                        0 => {}
                        1 => eprintln!("1 more window on other desktops: pinpane list --all"),
                        n => eprintln!("{n} more windows on other desktops: pinpane list --all"),
                    }
                }
            }
            Ok(())
        }
        Command::Open(args) => open_args(args, false),
        Command::Video(args) => open_args(args, true),
        Command::Sessions { json } => {
            let sessions: Vec<SessionInfo> = ipc::call(Ipc::Sessions)?;
            if json {
                print_json(&sessions);
            } else if sessions.is_empty() {
                println!("No floating windows.");
            } else {
                println!("{:>4}  {:>8}  {:<20}  TITLE", "ID", "WINDOW", "APP");
                for s in sessions {
                    let WindowInfo {
                        id: WindowId(window),
                        app_name,
                        title,
                        ..
                    } = s.window;
                    let video = if s.video { "  (video)" } else { "" };
                    let bubble = if s.bubble { "  (bubble)" } else { "" };
                    println!(
                        "{:>4}  {window:>8}  {app_name:<20}  {title}{video}{bubble}",
                        s.id
                    );
                }
            }
            Ok(())
        }
        Command::Set { id, look } => {
            let Some(id) = session(id, false)? else {
                return Ok(());
            };
            if look.is_empty() {
                // A usage mistake: let clap print it and exit 2, like other bad arguments.
                <Cli as clap::CommandFactory>::command()
                    .error(
                        clap::error::ErrorKind::MissingRequiredArgument,
                        "nothing to change: pass --opacity, --click-through, --crop or --bubble",
                    )
                    .exit();
            }
            set_look(id, look)
        }
        Command::Media { id, action } => {
            let Some(id) = session(id, true)? else {
                return Ok(());
            };
            use pinpane_core::macos::overlay::MediaButton;
            let button = match action {
                MediaAction::Toggle => MediaButton::PlayPause,
                MediaAction::Back => MediaButton::Back,
                MediaAction::Forward => MediaButton::Forward,
                MediaAction::Mute => MediaButton::Mute,
            };
            let _: serde_json::Value = ipc::call(Ipc::Media { id, button })?;
            Ok(())
        }
        Command::Close { id, all } => {
            let id = match all {
                true => None,
                false => match session(id, false)? {
                    Some(id) => Some(id),
                    None => return Ok(()),
                },
            };
            let reply: serde_json::Value = ipc::call(Ipc::Close { id })?;
            match reply["closed"].as_u64().unwrap_or(0) {
                1 => println!("Closed 1 floating window."),
                n => println!("Closed {n} floating windows."),
            }
            Ok(())
        }
        Command::Doctor => doctor(),
        Command::Login { on } => login(on),
        Command::Config => {
            let path = config::path();
            if !path.exists() {
                println!(
                    "No config file; defaults in use. To change them, create {} with:\n",
                    path.display()
                );
                print!("{}", config::EXAMPLE);
                return Ok(());
            }
            let c = config::load()?;
            println!("{}\n", path.display());
            print!("{}", toml::to_string(&c).expect("plain data serializes"));
            Ok(())
        }
        Command::Start => {
            let reply: serde_json::Value = ipc::call(Ipc::Ping)?;
            println!("Pinpane is running (pid {}).", reply["pid"]);
            Ok(())
        }
        Command::Stop => match ipc::request(Ipc::Stop, false) {
            Ok(reply) => {
                println!("Stopped Pinpane (pid {}).", reply["pid"]);
                Ok(())
            }
            Err(Error::DaemonUnreachable(_)) => {
                println!("Pinpane is not running.");
                Ok(())
            }
            Err(e) => Err(e),
        },
        Command::Panic => {
            match daemon::kill_running()? {
                Some(pid) => println!("Killed Pinpane (pid {pid}); every floating window is gone."),
                None => println!("Pinpane is not running."),
            }
            Ok(())
        }
        Command::Daemon => daemon::run(),
        Command::Completions { shell } => {
            let mut cli = <Cli as clap::CommandFactory>::command();
            clap_complete::generate(shell, &mut cli, "pinpane", &mut std::io::stdout());
            Ok(())
        }
        Command::Debug(DebugCommand::Capture { id, seconds }) => {
            debug::capture(WindowId(id), seconds)
        }
        Command::Debug(DebugCommand::PickCapture { seconds }) => debug::pick_capture(seconds),
        Command::Debug(DebugCommand::Poke { args }) => debug::poke(&args),
        Command::Debug(DebugCommand::Js { id, code }) => debug::js(id, &code),
        Command::Debug(DebugCommand::Ax { id, action, fx, fy }) => debug::ax(id, &action, fx, fy),
    }
}

/// `pinpane open` and `pinpane video`.
#[cfg(target_os = "macos")]
fn open_args(args: OpenArgs, video: bool) -> Result<(), Error> {
    use ipc::Target;
    let video = video || args.video;
    let s = args.source;
    let target = match (s.window_id, s.app, s.title) {
        (Some(id), _, _) => Target::Id(id),
        (_, Some(app), _) => Target::App(app),
        (_, _, Some(title)) => Target::Title(title),
        _ if s.pick => Target::Pick,
        _ if s.region.is_some() => Target::Region(s.region.flatten()),
        _ => match find(&s.words.join(" "), video, args.first)? {
            Some(id) => Target::Id(id),
            None => return Ok(()), // cancelled in the list
        },
    };
    let video = video.then_some(!args.no_pip);
    open(target, video, args.width, args.height, args.look)
}

/// Floats `target` and prints its session. `video`: `Some(pip)` for its video only.
#[cfg(target_os = "macos")]
fn open(
    target: ipc::Target,
    video: Option<bool>,
    width: Option<f64>,
    height: Option<f64>,
    look: Look,
) -> Result<(), Error> {
    let s: ipc::SessionInfo = ipc::call(ipc::Command::Open {
        target,
        first: false,
        width,
        height,
        video: video.is_some(),
        no_pip: video == Some(false),
    })?;
    // A refused setting (e.g. a crop outside the window) fails the whole open.
    if let Err(e) = set_look(s.id, look) {
        let _: Result<serde_json::Value, _> = ipc::call(ipc::Command::Close { id: Some(s.id) });
        return Err(e);
    }
    println!(
        "Session {}: {} — {}. Close it with `pinpane close {}`.",
        s.id, s.window.app_name, s.window.title, s.id
    );
    Ok(())
}

/// The window whose app name or title contains `words` (any window when empty; only Chromium
/// browsers for `video`). Several: the first with `first`, else a list in a terminal, else an
/// error. `None` when the list was cancelled.
#[cfg(target_os = "macos")]
fn find(words: &str, video: bool, first: bool) -> Result<Option<u64>, Error> {
    let all: Vec<pinpane_core::WindowInfo> = ipc::call(ipc::Command::List { all: true })?;
    let needle = words.to_lowercase();
    let matches: Vec<_> = all
        .into_iter()
        .filter(|w| !video || CHROMIUM.contains(&w.app_name.as_str()))
        .filter(|w| {
            w.app_name.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle)
        })
        .collect();
    match &matches[..] {
        [] => Err(Error::WindowNotFound(match (words, video) {
            ("", false) => "any window".into(),
            ("", true) => "a Chromium browser".into(),
            _ => format!("\"{words}\""),
        })),
        [w] => Ok(Some(w.id.0)),
        [w, ..] if first => Ok(Some(w.id.0)),
        _ if tui::interactive() => Ok(tui::pick_window(&matches)),
        // Nothing to go on and no one to ask: a usage mistake, as before (exit 2).
        _ if words.is_empty() => <Cli as clap::CommandFactory>::command()
            .find_subcommand_mut(if video { "video" } else { "open" })
            .expect("both commands exist")
            .clone()
            .bin_name(if video {
                "pinpane video"
            } else {
                "pinpane open"
            })
            .error(
                clap::error::ErrorKind::MissingRequiredArgument,
                "say which window: words from its app name or title, --window-id, --app or --title",
            )
            .exit(),
        _ => Err(Error::AmbiguousWindow(
            matches
                .iter()
                .map(|w| format!("{}  {}  {}", w.id.0, w.app_name, w.title))
                .collect(),
        )),
    }
}

/// `id`, or the only floating window (only video windows with `video`); with several, a list in
/// a terminal. `None` when the list was cancelled.
#[cfg(target_os = "macos")]
fn session(id: Option<u32>, video: bool) -> Result<Option<u32>, Error> {
    if id.is_some() {
        return Ok(id);
    }
    let sessions: Vec<ipc::SessionInfo> = ipc::call(ipc::Command::Sessions)?;
    let sessions: Vec<_> = sessions.into_iter().filter(|s| !video || s.video).collect();
    let what = if video { "video windows" } else { "windows" };
    match &sessions[..] {
        [] => Err(Error::Platform(format!("no floating {what}"))),
        [s] => Ok(Some(s.id)),
        _ if tui::interactive() => Ok(tui::pick_session(&sessions)),
        _ => Err(Error::Platform(format!(
            "{} floating {what}: give a session ID (see `pinpane sessions`)",
            sessions.len()
        ))),
    }
}

/// `s` cut to `max` characters, with "…" when cut.
fn short(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}

#[cfg(target_os = "macos")]
fn print_json(value: &impl serde::Serialize) {
    let json = serde_json::to_string_pretty(value).expect("plain data serializes");
    println!("{json}");
}

#[cfg(target_os = "macos")]
fn doctor() -> Result<(), Error> {
    let mark = |ok: bool| if ok { "ok     " } else { "MISSING" };
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    println!("macOS             {version}");
    let r: ipc::DoctorReport = ipc::call(ipc::Command::Doctor)?;
    println!(
        "background        pid {}, {}",
        r.pid,
        r.bundle.map_or(
            "bare binary (permissions belong to the launching app)".into(),
            |p| p.display().to_string()
        )
    );
    println!("log               {}", daemon::log_path().display());
    let path = config::path();
    let state = match config::load() {
        Ok(_) if !path.exists() => "not found, defaults in use".to_string(),
        Ok(_) => "ok".to_string(),
        Err(_) => "ERROR: run `pinpane config` for details".to_string(),
    };
    println!("config            {} ({state})", path.display());
    let restore = config::load().is_ok_and(|c| c.general.restore);
    println!(
        "login             {}; restore floating windows: {}",
        if login_path().exists() {
            "starts at login"
        } else {
            "off (pinpane login on)"
        },
        if restore { "on" } else { "off" }
    );
    println!(
        "[{}] Screen Recording  required: System Settings → Privacy & Security → Screen & System Audio Recording",
        mark(r.screen_recording)
    );
    if !r.screen_recording {
        println!(
            "                    without it, float a window you pick: `pinpane open --pick` or the menu bar's Pick a Window…"
        );
    }
    println!(
        "[{}] Accessibility     optional: double-click a floating window to jump to its source",
        mark(r.accessibility)
    );
    for line in r.hotkeys {
        println!("hotkey  {line}");
    }
    for (name, ok) in running_chromium() {
        if ok {
            println!("[ok     ] {name:<17} videos keep playing when its window is hidden");
        } else {
            println!(
                "[WARN   ] {name:<17} videos stop after ~2 min when its window is hidden. Quit it, then run: open -a \"{name}\" --args {KEEP_DRAWING}"
            );
        }
    }
    if let Some(p) = r.responsible_process {
        println!("responsible process  {p}");
    }
    if r.screen_recording {
        Ok(())
    } else {
        Err(Error::PermissionDenied)
    }
}

/// The LaunchAgent that starts Pinpane at login.
#[cfg(target_os = "macos")]
fn login_path() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    std::path::PathBuf::from(home).join("Library/LaunchAgents/dev.pinpane.login.plist")
}

/// `pinpane login on|off`: starts the background process at login the way the CLI does, through
/// LaunchServices, so the permissions stay Pinpane's.
#[cfg(target_os = "macos")]
fn login(on: bool) -> Result<(), Error> {
    let path = login_path();
    let io = |e: std::io::Error| Error::Platform(format!("{}: {e}", path.display()));
    if !on {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }
        println!("Pinpane won't start at login.");
        return Ok(());
    }
    let bundle = ipc::bundle_path().ok_or_else(|| {
        Error::Platform(
            "run this from inside Pinpane.app (target/macos/Pinpane.app/Contents/MacOS/pinpane)"
                .into(),
        )
    })?;
    let bundle = bundle.display().to_string();
    let bundle = bundle
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>dev.pinpane.login</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/open</string>
        <string>-g</string>
        <string>{bundle}</string>
        <string>--args</string>
        <string>daemon</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(&path, plist).map_err(io)?;
    println!("Pinpane starts at login ({}).", path.display());
    println!("To reopen your floating windows too, add to the config (`pinpane config`):");
    println!("  [general]\n  restore = true");
    Ok(())
}

/// Chromium switch that keeps a hidden window drawing; without it videos freeze (spike E10).
const KEEP_DRAWING: &str = "--disable-backgrounding-occluded-windows";

/// App names of Chromium browsers (`doctor`, `open --video`).
const CHROMIUM: [&str; 6] = [
    "Google Chrome",
    "Brave Browser",
    "Microsoft Edge",
    "Arc",
    "Chromium",
    "Vivaldi",
];

/// Running Chromium browsers and whether each has [`KEEP_DRAWING`] (`doctor`, menu bar).
#[cfg(target_os = "macos")]
fn running_chromium() -> Vec<(&'static str, bool)> {
    let ps = std::process::Command::new("ps")
        .args(["-axo", "command="])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    chromium_browsers(&ps)
}

/// Running Chromium browsers in `ps -axo command=` output, and whether each has [`KEEP_DRAWING`].
fn chromium_browsers(ps: &str) -> Vec<(&'static str, bool)> {
    let mut found: Vec<(&str, bool)> = vec![];
    // Helper processes carry `--type=`; only the main process has the browser's switches.
    for line in ps.lines().filter(|l| !l.contains(" --type=")) {
        for name in CHROMIUM {
            let exe = format!("/{name}.app/Contents/MacOS/{name}");
            let Some(at) = line.find(&exe) else { continue };
            let rest = &line[at + exe.len()..];
            if !(rest.is_empty() || rest.starts_with(' ')) {
                continue;
            }
            let ok = rest.split_whitespace().any(|a| a == KEEP_DRAWING);
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 &= ok, // several instances: all must have it
                None => found.push((name, ok)),
            }
        }
    }
    found
}

#[cfg(not(target_os = "macos"))]
fn run(_command: Command) -> Result<(), Error> {
    Err(Error::Platform("only macOS is supported so far".into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        super::Cli::command().debug_assert();
    }

    #[test]
    fn short_cuts_on_character_boundaries() {
        assert_eq!(super::short("Brave", 10), "Brave");
        assert_eq!(super::short("YouTube — clip", 7), "YouTube…");
        assert_eq!(super::short("សម្រាយ Novel", 3), "សម្…");
    }

    #[test]
    fn finds_chromium_browsers_and_their_switch() {
        let ps = "\
/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --disable-backgrounding-occluded-windows
/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=renderer
/Applications/Brave Browser.app/Contents/MacOS/Brave Browser
/Applications/Arc.app/Contents/Frameworks/Helpers/Arc Helper.app/Contents/MacOS/Arc Helper
/System/Applications/TextEdit.app/Contents/MacOS/TextEdit";
        assert_eq!(
            super::chromium_browsers(ps),
            vec![("Google Chrome", true), ("Brave Browser", false)]
        );
    }

    #[test]
    fn crop_parses_area_or_off() {
        use super::{crop, ipc::Crop};
        assert_eq!(crop("off"), Ok(Crop::Off));
        let Ok(Crop::Area(r)) = crop("0, 20,300.5,100") else {
            panic!("area not parsed")
        };
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 20.0, 300.5, 100.0));
        for bad in ["", "1,2,3", "1,2,3,4,5", "a,b,c,d", "on"] {
            assert!(crop(bad).is_err(), "{bad}");
        }
    }
}
