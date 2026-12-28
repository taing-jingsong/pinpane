//! The background process (plan §13): `Pinpane.app daemon`, started by the CLI on demand.
//!
//! The main thread runs the AppKit event loop (floating windows live there). A listener thread
//! accepts connections on the socket from `ipc::socket_path()`, one thread per connection.
//! Sessions (floating windows) are only touched on the main thread, through `on_main`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSBeep};
use objc2_foundation::NSTimer;
use pinpane_core::macos::hotkeys::{self, Hotkey};
use pinpane_core::macos::menubar::Entry;
use pinpane_core::macos::overlay::MediaButton;
use pinpane_core::macos::{self, input, menubar, overlay, picker, selector};
use pinpane_core::{Error, Rect, Selector, WindowId, WindowInfo};
use serde_json::{Value, json};

use crate::ipc::{
    self, Command, Crop, DoctorReport, MAX_LINE, Request, Response, SessionInfo, Target, VERSION,
};
use crate::{restore, video};

thread_local! {
    /// Main thread only. Dropping a Panel closes its floating window.
    static SESSIONS: RefCell<BTreeMap<u32, overlay::Panel>> = RefCell::default();
    /// Main thread only (F19): the floating windows `sessions.json` keeps. A session whose source
    /// closed stays (at logout apps may quit before Pinpane); one the user closed goes.
    static SAVED: RefCell<BTreeMap<u32, restore::Saved>> = RefCell::default();
    static SOURCE_GONE: RefCell<BTreeSet<u32>> = RefCell::default();
    /// Saved windows that aren't open; they stay in `sessions.json`.
    static PENDING: RefCell<Vec<restore::Saved>> = RefCell::default();
    /// Whether the `PENDING` windows are being looked for (the first 2 minutes).
    static RESTORING: Cell<bool> = const { Cell::new(false) };
    /// `None` until the daemon has read `sessions.json`.
    static STORE: RefCell<Option<restore::Store>> = const { RefCell::new(None) };
}
static NEXT_SESSION: AtomicU32 = AtomicU32::new(1);
/// One line per hotkey from `hotkeys::register`, for `pinpane doctor`.
static HOTKEY_STATUS: OnceLock<Vec<String>> = OnceLock::new();

pub fn run() -> Result<(), Error> {
    let io = |what: &str, e: std::io::Error| Error::Platform(format!("{what}: {e}"));
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("the daemon must run on the main thread".into()))?;

    // One daemon per user: the lock is released when this process ends, even by a crash.
    // Not truncated on open: it holds the running daemon's pid, for `pinpane panic`.
    let mut lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path())
        .map_err(|e| io("cannot create the lock file", e))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(()); // another daemon runs; the CLI connects to it
    }
    lock.set_len(0)
        .and_then(|()| write!(lock, "{}", std::process::id()))
        .map_err(|e| io("cannot write the lock file", e))?;
    log_to_file();
    log(&format!("started, pid {}", std::process::id()));

    // A leftover socket from a crashed daemon refuses connections: replace it.
    let path = ipc::socket_path();
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| io("cannot create the socket", e))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .map_err(|e| io("cannot restrict the socket", e))?;

    let app = NSApplication::sharedApplication(mtm);
    // Accessory: no Dock icon or menu bar, and Pinpane never becomes the active app by itself.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let _menu = menubar::install(mtm, menu);
    let hotkey_status = hotkeys::register(
        mtm,
        &[
            Hotkey {
                key: hotkeys::KEY_X,
                modifiers: hotkeys::CONTROL | hotkeys::OPTION | hotkeys::CMD,
                label: "⌃⌥⌘X close all floating windows:",
                action: || {
                    close_all();
                },
            },
            Hotkey {
                key: hotkeys::KEY_F,
                modifiers: hotkeys::CONTROL | hotkeys::OPTION | hotkeys::CMD,
                label: "⌃⌥⌘F float the front window:",
                action: float_front,
            },
            Hotkey {
                key: hotkeys::KEY_SPACE,
                modifiers: hotkeys::CONTROL | hotkeys::OPTION | hotkeys::CMD,
                label: "⌃⌥⌘Space play/pause the newest video window:",
                action: || press_newest(MediaButton::PlayPause),
            },
            Hotkey {
                key: hotkeys::KEY_LEFT,
                modifiers: hotkeys::CONTROL | hotkeys::OPTION | hotkeys::CMD,
                label: "⌃⌥⌘← back 10 s:",
                action: || press_newest(MediaButton::Back),
            },
            Hotkey {
                key: hotkeys::KEY_RIGHT,
                modifiers: hotkeys::CONTROL | hotkeys::OPTION | hotkeys::CMD,
                label: "⌃⌥⌘→ forward 10 s:",
                action: || press_newest(MediaButton::Forward),
            },
        ],
    );
    let _ = HOTKEY_STATUS.set(hotkey_status);
    let restore = crate::config::load().map(|c| c.general.restore);
    let start = restore::Store::open(restore::path(), restore);
    for problem in &start.problems {
        log(problem);
    }
    STORE.set(Some(start.store));
    PENDING.set(start.pending);
    if start.reopen {
        RESTORING.set(true);
        std::thread::spawn(restore_pending);
    }
    let save = RcBlock::new(|_: NonNull<NSTimer>| save_sessions());
    let _save_timer =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(2.0, true, &save) };
    static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);
    std::thread::spawn(move || listen(&listener, &CONNECTIONS));
    let _lock = lock;
    app.run(); // ends the process through terminate
    Ok(())
}

/// Most connections served at once. Work queued for the main thread is bounded too: `on_main`
/// waits, so each connection has at most one job there.
const MAX_CONNECTIONS: usize = 32;
/// For a client to send its whole request, and for each write of the reply.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

/// One of the `MAX_CONNECTIONS`, counted until dropped.
struct Permit(&'static AtomicUsize);

impl Permit {
    fn take(count: &'static AtomicUsize) -> Option<Permit> {
        let before = count.fetch_add(1, Ordering::Relaxed);
        let permit = Permit(count); // refused: dropped, which takes it off again
        (before < MAX_CONNECTIONS).then_some(permit)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Serves each connection on its own thread; closes those over the limit.
fn listen(listener: &UnixListener, count: &'static AtomicUsize) {
    let mut full = false;
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                log(&format!("cannot accept a connection: {e}"));
                std::thread::sleep(Duration::from_secs(1)); // it may fail again at once
                continue;
            }
        };
        let Some(permit) = Permit::take(count) else {
            if !full {
                log("too many connections: closing new ones");
            }
            full = true;
            continue;
        };
        full = false;
        // A failed start drops the closure, and with it the connection and the permit.
        let started = std::thread::Builder::new().spawn(move || {
            let _permit = permit;
            serve(stream);
        });
        if let Err(e) = started {
            log(&format!("cannot serve a connection: {e}"));
        }
    }
}

/// The request line, or `None` if it isn't complete within `limit`, is too long or isn't text.
fn read_request(mut stream: &UnixStream, limit: Duration) -> Option<String> {
    let deadline = Instant::now() + limit;
    let mut line = vec![];
    let mut buf = [0; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || line.len() as u64 > MAX_LINE {
            return None;
        }
        // Fails if the client has gone; then reading doesn't wait.
        let _ = stream.set_read_timeout(Some(left));
        let n = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        line.extend_from_slice(&buf[..n]);
        if n == 0 || buf[..n].contains(&b'\n') {
            return String::from_utf8(line).ok();
        }
    }
}

fn serve(stream: UnixStream) {
    if !same_user(&stream) {
        return;
    }
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let Some(line) = read_request(&stream, CLIENT_TIMEOUT) else {
        return;
    };
    let command = parse(&line);
    let stop = matches!(command, Ok(Command::Stop));
    let name = command.as_ref().map_or("request", Command::name);
    let result = command.and_then(handle);
    if let Err(e) = &result {
        log(&format!("{name}: {}", without_titles(e)));
    }
    let mut reply = serde_json::to_string(&Response {
        version: VERSION,
        result,
    })
    .expect("plain data serializes");
    reply.push('\n');
    let _ = (&stream).write_all(reply.as_bytes());

    if stop {
        DispatchQueue::main().exec_async(quit);
    }
}

fn lock_path() -> PathBuf {
    ipc::dir().join("pinpane.lock")
}

pub fn log_path() -> PathBuf {
    ipc::dir().join("pinpane-daemon.log") // pinpane.log is the bundle script's
}

/// Sends this process's stderr (`log`, panics) to `log_path()`, started afresh past 1 MB.
fn log_to_file() {
    let path = log_path();
    let big = fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20);
    let file = OpenOptions::new()
        .create(true)
        .append(!big)
        .write(true)
        .truncate(big)
        .mode(0o600)
        .open(&path);
    if let Ok(file) = file {
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600)); // also when it existed
        unsafe { libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO) };
    }
}

/// One line in the log, with the local time.
fn log(msg: &str) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    unsafe { libc::localtime_r(&now, &mut tm) };
    eprintln!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02} {msg}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    );
}

/// `e` for the log, which users post in bug reports: without window titles, page texts or what the
/// user searched for. Messages quote those.
fn without_titles(e: &Error) -> String {
    match e {
        Error::AmbiguousWindow(matches) => format!("{} windows match", matches.len()),
        Error::WindowNotFound(_) => "no window found".into(),
        _ => {
            let text = e.to_string();
            match (text.find('"'), text.rfind('"')) {
                (Some(a), Some(b)) => format!("{}\"…\"{}", &text[..a], &text[b..][1..]),
                _ => text,
            }
        }
    }
}

/// Main thread. Also stops restoring, so no window appears afterwards; the saved windows not
/// reopened yet stay in `sessions.json` for the next start. Returns how many it closed.
fn close_all() -> usize {
    RESTORING.set(false);
    let all = SESSIONS.with_borrow_mut(std::mem::take);
    all.len() // dropped after the borrow: dropping closes the windows
}

/// Main thread. Beeps if there is no window to float or it cannot be captured.
fn float_front() {
    let opened = crate::config::load().and_then(|c| {
        let w = macos::front_window()?;
        open(overlay::Source::Window(w.id), &c.window)
    });
    if let Err(e) = opened {
        log(&format!("float front window: {}", without_titles(&e)));
        NSBeep();
    }
}

/// Main thread: media hotkeys act on the newest `--video` session. Beeps if there is none.
fn press_newest(button: MediaButton) {
    let pressed = SESSIONS.with_borrow(|s| s.values().rev().any(|p| p.press_media(button)));
    if !pressed {
        NSBeep();
    }
}

/// Main thread: the menu bar menu, built each time it opens.
fn menu() -> Vec<Entry> {
    let title = |w: &WindowInfo| crate::short(&format!("{} — {}", w.app_name, w.title), 60);
    // shortcut: lists windows on the main thread (~0.1 s while the menu opens); move to a
    // background refresh if that ever feels slow.
    let windows = macos::list_windows(true).unwrap_or_default();
    let float = |video: bool| {
        let list: Vec<Entry> = windows
            .iter()
            .filter(|w| !video || crate::CHROMIUM.contains(&w.app_name.as_str()))
            .map(|w| {
                let id = w.id;
                Entry::action(title(w), move || {
                    open_in_background(Target::Id(id.0), video)
                })
            })
            .collect();
        if list.is_empty() {
            vec![Entry::Label("No windows".into())]
        } else {
            list
        }
    };
    let mut entries = vec![
        Entry::action("Pick a Window…", || {
            open_in_background(Target::Pick, false)
        }),
        Entry::action("Float a Region…", || {
            open_in_background(Target::Region(None), false)
        }),
        Entry::Submenu("Float Window".into(), float(false)),
        Entry::Submenu("Float Video".into(), float(true)),
        Entry::Separator,
    ];

    SESSIONS.with_borrow(|s| {
        if s.is_empty() {
            entries.push(Entry::Label("No floating windows".into()));
        }
        for (&id, panel) in s {
            entries.push(Entry::Submenu(
                title(&panel.source),
                session_menu(id, panel),
            ));
        }
    });

    let mut status = vec![
        Entry::Label(check(macos::screen_capture_allowed(), "Screen Recording")),
        Entry::Label(check(macos::input::post_access(false), "Accessibility")),
    ];
    for (name, ok) in crate::running_chromium() {
        let what = if ok {
            "videos keep playing when hidden"
        } else {
            "videos freeze when hidden: run `pinpane doctor`"
        };
        status.push(Entry::Label(check(ok, &format!("{name}: {what}"))));
    }
    entries.extend([
        Entry::Separator,
        Entry::Submenu("Status".into(), status),
        Entry::action("Close All Floating Windows   ⌃⌥⌘X", || {
            close_all();
        }),
        Entry::action("Quit Pinpane", quit),
    ]);
    entries
}

/// Main thread: one floating window's submenu.
fn session_menu(id: u32, panel: &overlay::Panel) -> Vec<Entry> {
    // Actions run later, when the session may be gone: look it up again.
    let mut entries = vec![];
    if panel.has_media() {
        for (title, button) in [
            ("Play/Pause   ⌃⌥⌘Space", MediaButton::PlayPause),
            ("Back 10 s   ⌃⌥⌘←", MediaButton::Back),
            ("Forward 10 s   ⌃⌥⌘→", MediaButton::Forward),
            ("Mute/Unmute", MediaButton::Mute),
        ] {
            entries.push(Entry::action(title, move || {
                SESSIONS.with_borrow(|s| s.get(&id).map(|p| p.press_media(button)));
            }));
        }
        entries.push(Entry::Separator);
    }
    let opacity = [1.0, 0.75, 0.5, 0.25].map(|o| {
        let now = (panel.opacity() - o).abs() < 0.01;
        Entry::check(format!("{:.0}%", o * 100.0), now, move || {
            SESSIONS.with_borrow(|s| s.get(&id).map(|p| p.set_opacity(o)));
        })
    });
    let (through, bubble, fade) = (panel.is_click_through(), panel.is_bubble(), panel.is_fade());
    entries.push(Entry::Submenu("Opacity".into(), opacity.into()));
    if !panel.has_media() {
        entries.push(Entry::check("Fade on Hover", fade, move || {
            SESSIONS.with_borrow(|s| s.get(&id).map(|p| p.set_fade(!fade)));
        }));
    }
    entries.extend([
        Entry::check("Click-Through", through, move || {
            SESSIONS.with_borrow(|s| s.get(&id).map(|p| p.set_click_through(!through)));
        }),
        Entry::check("Bubble", bubble, move || {
            SESSIONS.with_borrow(|s| s.get(&id).map(|p| p.set_bubble(!bubble)));
        }),
        Entry::action("Close", move || {
            let panel = SESSIONS.with_borrow_mut(|s| s.remove(&id));
            drop(panel); // after the borrow: dropping closes the window
        }),
    ]);
    entries
}

fn check(ok: bool, what: &str) -> String {
    format!("{} {what}", if ok { "✓" } else { "⚠" })
}

/// Main thread: opens `target` from the menu, like `pinpane open`. In the background, because
/// `video` asks the browser (0.2 s, longer the first time) and the picker waits for the user;
/// errors show in an alert.
fn open_in_background(target: Target, video: bool) {
    std::thread::spawn(move || {
        if let Err(e) = handle(Command::Open {
            target,
            first: false,
            width: None,
            height: None,
            video,
            no_pip: false,
        }) && !matches!(&e, Error::Platform(m) if m == NOT_PICKED)
        {
            log(&format!("menu: {}", without_titles(&e)));
            DispatchQueue::main().exec_async(move || menubar::alert(&e.to_string()));
        }
    });
}

const NOT_PICKED: &str = "no window picked";

/// Off the main thread: lets the user drag out a screen region (F26) and waits for it.
fn select_region() -> Result<Rect, Error> {
    let (tx, rx) = mpsc::channel();
    on_main(move || {
        let mtm = MainThreadMarker::new().expect("on_main runs on the main thread");
        selector::select(
            mtm,
            Box::new(move |region| {
                let _ = tx.send(region);
            }),
        );
    });
    match rx.recv_timeout(Duration::from_secs(120)) {
        Ok(Some(r)) => Ok(r),
        Ok(None) => Err(Error::Platform(NOT_PICKED.into())),
        Err(_) => {
            on_main(selector::cancel); // don't leave the screen dimmed
            Err(Error::Platform(
                "no region selected within 2 minutes".into(),
            ))
        }
    }
}

/// Off the main thread: shows the system window picker and waits for the user's choice.
fn pick() -> Result<picker::Picked, Error> {
    let (tx, rx) = mpsc::channel();
    on_main(move || {
        let on_pick = Box::new(move |picked| {
            let _ = tx.send(picked);
        });
        picker::pick(on_pick, "dev.pinpane.app");
    });
    match rx.recv_timeout(Duration::from_secs(120)) {
        Ok(Ok(Some(picked))) => Ok(picked),
        Ok(Ok(None)) => Err(Error::Platform(NOT_PICKED.into())),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            on_main(picker::cancel); // a picker left on screen would ignore the choice
            Err(Error::Platform("no window picked within 2 minutes".into()))
        }
    }
}

/// Main thread. Ends the process.
fn quit() {
    log("stopped");
    let _ = fs::remove_file(ipc::socket_path());
    let mtm = MainThreadMarker::new().expect("quit runs on the main thread");
    NSApplication::sharedApplication(mtm).terminate(None);
}

/// `pinpane panic`: kills the running daemon without talking to it, so it works even if the
/// daemon hangs. Returns its pid, or `None` if none runs.
pub fn kill_running() -> Result<Option<i32>, Error> {
    let Ok(mut lock) = File::open(lock_path()) else {
        return Ok(None);
    };
    // Getting the lock means no daemon holds it (and the pid inside may belong to anyone now).
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0 {
        return Ok(None);
    }
    let mut pid = String::new();
    let _ = lock.read_to_string(&mut pid);
    let pid: i32 = pid
        .trim()
        .parse()
        .map_err(|_| Error::Platform(format!("no pid in {}", lock_path().display())))?;
    if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
        let e = std::io::Error::last_os_error();
        return Err(Error::Platform(format!("cannot stop pid {pid}: {e}")));
    }
    Ok(Some(pid))
}

/// Checks the version before the command, so a newer CLI gets a clear message.
fn parse(line: &str) -> Result<Command, Error> {
    let bad = |e: serde_json::Error| Error::Platform(format!("bad request: {e}"));
    let value: Value = serde_json::from_str(line).map_err(bad)?;
    match value.get("version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        v => {
            return Err(Error::Platform(format!(
                "protocol version {} not supported; this Pinpane speaks {VERSION}. \
                 Run `pinpane stop` to restart it",
                v.map_or("(missing)".into(), |v| v.to_string())
            )));
        }
    }
    serde_json::from_value::<Request>(value)
        .map(|r| r.command)
        .map_err(bad)
}

/// Runs on a connection thread; window work goes to the main thread.
fn handle(command: Command) -> Result<Value, Error> {
    match command {
        Command::Ping | Command::Stop => Ok(json!({ "pid": std::process::id() })),
        Command::List { all } => to_json(macos::list_windows(all)?),
        Command::Open {
            target,
            first,
            width,
            height,
            video,
            no_pip,
        } => {
            let config = crate::config::load()?;
            let window = crate::config::Window {
                width: width.unwrap_or(config.window.width),
                height: height.unwrap_or(config.window.height),
                ..config.window
            };
            // The CLI checks this too; NaN or tiny sizes would make a broken window.
            if !(window.width >= 50.0 && window.height >= 50.0) {
                return Err(Error::Platform(
                    "width and height must be at least 50".into(),
                ));
            }
            if video && matches!(target, Target::Region(_)) {
                return Err(Error::Platform(
                    "--video needs a window, not a region".into(),
                ));
            }
            let (id, picked, region) = match target {
                Target::Id(id) => (WindowId(id), None, None),
                Target::App(app) => (find(&Selector::App(app), first)?, None, None),
                Target::Title(title) => (find(&Selector::Title(title), first)?, None, None),
                Target::Pick => {
                    let picked = pick()?;
                    (picked.info.id, Some(picked), None)
                }
                Target::Region(r) => (WindowId(0), None, Some(r.map_or_else(select_region, Ok)?)),
            };
            // Before the window opens, so a page without a video opens nothing. Off the main
            // thread: osascript takes 0.2 s, more on first use.
            let (id, video) = match video {
                true => {
                    let v = video_source(id, !no_pip && config.video.pip)?;
                    (v.pip.unwrap_or(id), Some(v))
                }
                false => (id, None),
            };
            // A video window is found again (PiP), so its pick doesn't apply.
            let picked = picked.filter(|_| video.is_none());
            to_json(on_main(move || {
                let what = match (region, &picked) {
                    (Some(r), _) => overlay::Source::Region(r),
                    (None, Some(p)) => overlay::Source::Picked(p),
                    (None, None) => overlay::Source::Window(id),
                };
                let info = open(what, &window)?;
                let Some(v) = video else {
                    return Ok(info);
                };
                let (tx, rx) = mpsc::channel();
                let added = SESSIONS.with_borrow(|s| {
                    let panel = &s[&info.id];
                    if v.pip.is_none() {
                        panel.set_crop(Some(v.crop))?;
                    }
                    panel.set_media(Box::new(move |button| {
                        let _ = tx.send(button);
                    }))
                });
                if let Err(e) = added {
                    let panel = SESSIONS.with_borrow_mut(|s| s.remove(&info.id));
                    drop(panel); // after the borrow: dropping closes the window
                    return Err(e);
                }
                std::thread::spawn(move || follow_video(info.id, v, rx));
                Ok(SessionInfo {
                    video: true,
                    ..info
                })
            })?)
        }
        Command::Sessions => to_json(on_main(|| {
            SESSIONS.with_borrow(|s| {
                s.iter()
                    .map(|(&id, panel)| SessionInfo {
                        id,
                        window: panel.source.clone(),
                        bubble: panel.is_bubble(),
                        video: panel.has_media(),
                        click_through: panel.is_click_through(),
                    })
                    .collect::<Vec<_>>()
            })
        })),
        Command::Set {
            id,
            opacity,
            click_through,
            crop,
            bubble,
            fade,
        } => {
            // The CLI checks this too; below 0.1 the window is lost on screen.
            if let Some(o) = opacity
                && !(0.1..=1.0).contains(&o)
            {
                return Err(Error::Platform("opacity must be between 0.1 and 1".into()));
            }
            on_main(move || {
                SESSIONS.with_borrow(|s| {
                    let panel = s.get(&id).ok_or(Error::SessionNotFound(id))?;
                    // First: unlike the next two, it can be refused.
                    match crop {
                        Some(Crop::Off) => panel.set_crop(None)?,
                        Some(Crop::Area(r)) => panel.set_crop(Some(r))?,
                        None => {}
                    }
                    if let Some(o) = opacity {
                        panel.set_opacity(o);
                    }
                    if let Some(on) = click_through {
                        panel.set_click_through(on);
                    }
                    if let Some(on) = fade {
                        panel.set_fade(on);
                    }
                    if let Some(on) = bubble {
                        panel.set_bubble(on)?;
                    }
                    Ok(())
                })
            })?;
            Ok(json!({}))
        }
        Command::Media { id, button } => on_main(move || {
            SESSIONS.with_borrow(|s| {
                let panel = s.get(&id).ok_or(Error::SessionNotFound(id))?;
                match panel.press_media(button) {
                    true => Ok(json!({})),
                    false => Err(Error::Platform(format!(
                        "session {id} has no media controls: open it with --video"
                    ))),
                }
            })
        }),
        Command::Close { id } => {
            let closed = on_main(move || {
                let Some(id) = id else {
                    return Ok(close_all());
                };
                // Taken out first: the panel closes when dropped, after the borrow ends.
                let panel = SESSIONS.with_borrow_mut(|s| s.remove(&id));
                panel.map(|_| 1).ok_or(Error::SessionNotFound(id))
            })?;
            Ok(json!({ "closed": closed }))
        }
        Command::Doctor => to_json(DoctorReport {
            pid: std::process::id(),
            bundle: ipc::bundle_path(),
            screen_recording: macos::screen_capture_allowed(),
            accessibility: macos::input::post_access(false),
            hotkeys: HOTKEY_STATUS.get().cloned().unwrap_or_default(),
            #[cfg(debug_assertions)]
            responsible_process: Some(crate::debug::responsible_process()),
            #[cfg(not(debug_assertions))]
            responsible_process: None,
        }),
    }
}

fn to_json(value: impl serde::Serialize) -> Result<Value, Error> {
    Ok(serde_json::to_value(value).expect("plain data serializes"))
}

/// Main thread: floats `what` with the config's size and opacity, as a new session.
fn open(what: overlay::Source, config: &crate::config::Window) -> Result<SessionInfo, Error> {
    let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    // The user closed the window, or the source window closed: end the session. Deferred,
    // because this can run inside the window's close notification.
    let kind = match &what {
        overlay::Source::Window(_) => "window",
        overlay::Source::Picked(_) => "picked window",
        overlay::Source::Region(_) => "region",
    };
    let on_close: overlay::OnClose = Arc::new(move |why| {
        DispatchQueue::main().exec_async(move || {
            // Kept for restore only if the source's app quit too (logout); a window closed in a
            // running app was closed on purpose.
            let pid = SESSIONS.with_borrow(|s| s.get(&session).map(|p| p.source.process_id));
            let app_quit = pid.is_some_and(|pid| unsafe { libc::kill(pid as i32, 0) } != 0);
            if why.is_some() && app_quit {
                SOURCE_GONE.with_borrow_mut(|g| g.insert(session));
            }
            let panel = SESSIONS.with_borrow_mut(|s| s.remove(&session));
            if let (Some(panel), Some(why)) = (&panel, why) {
                let kind = if panel.has_media() { "video" } else { kind };
                log(&format!("session {session} ({kind}) ended: {why}"));
            }
            drop(panel);
        });
    });
    let panel = overlay::open_panel(what, config.width, config.height, on_close)?;
    panel.set_opacity(config.opacity);
    panel.set_fade(config.fade);
    let window = panel.source.clone();
    panel.set_context_menu(Box::new(move || {
        SESSIONS
            .with_borrow(|s| s.get(&session).map(|p| session_menu(session, p)))
            .unwrap_or_default()
    }));
    SESSIONS.with_borrow_mut(|s| s.insert(session, panel));
    Ok(SessionInfo {
        id: session,
        window,
        bubble: false,
        video: false,
        click_through: false,
    })
}

/// Main thread, every 2 s: writes `sessions.json` when the floating windows changed (F19).
fn save_sessions() {
    // Video windows need Picture in Picture started again: not restored.
    let open: Vec<(u32, restore::Saved)> = SESSIONS.with_borrow(|s| {
        s.iter()
            .filter(|(_, p)| !p.has_media())
            .map(|(&id, p)| {
                let w = restore::Saved {
                    app: p.source.app_name.clone(),
                    bundle_id: p.source.bundle_id.clone(),
                    title: p.source.title.clone(),
                    frame: p.frame(),
                    opacity: p.opacity(),
                    click_through: p.is_click_through(),
                    crop: p.crop(),
                    bubble: p.is_bubble(),
                    fade: p.is_fade(),
                    region: p.region(),
                    display: p.display.clone(),
                };
                (id, w)
            })
            .collect()
    });
    let list = SAVED.with_borrow_mut(|saved| {
        let gone = SOURCE_GONE.with_borrow(|g| g.clone());
        PENDING.with_borrow(|pending| restore::merge(saved, open, &gone, pending))
    });
    let saved = STORE.with_borrow_mut(|s| s.as_mut().map_or(Ok(()), |s| s.save(list)));
    if let Err(e) = saved {
        log(&format!("cannot save {}: {e}", restore::path().display()));
    }
}

/// Reopens the saved windows. After login, apps start late: looks every 5 s for 2 minutes.
fn restore_pending() {
    const LOOKS: u32 = 24;
    let mut failed = false;
    for look in 1..=LOOKS {
        if on_main(|| !RESTORING.get() || PENDING.with_borrow(|p| p.is_empty())) {
            break;
        }
        match macos::list_windows(true) {
            // An app is only surely without windows if every look worked.
            Ok(windows) => on_main(move || restore_found(&windows, look == LOOKS && !failed)),
            Err(e) => {
                if !failed {
                    log(&format!("restore: cannot list windows: {e}"));
                }
                failed = true;
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    on_main(|| {
        RESTORING.set(false);
        match PENDING.with_borrow(|p| p.len()) {
            0 => {}
            n => log(&format!(
                "restore: {n} saved windows not reopened, kept for the next start"
            )),
        }
    });
}

/// Main thread: reopens the pending windows found in `windows`. With `give_up`, forgets those
/// whose app has no windows; ones that are unclear or failed to open stay pending.
fn restore_found(windows: &[WindowInfo], give_up: bool) {
    if !RESTORING.get() {
        return; // the user closed all windows meanwhile
    }
    let displays = macos::displays().unwrap_or_else(|e| {
        log(&format!("restore: {e}"));
        vec![]
    });
    let mut taken: Vec<(WindowId, Option<Rect>)> =
        SESSIONS.with_borrow(|s| s.values().map(|p| (p.source.id, p.crop())).collect());
    let mut pending = PENDING.take();
    // Exact titles first, so a guess for one entry can't take the window of another.
    pending.sort_by_key(|saved| !restore::has_title(saved, windows));
    let mut left = vec![];
    for saved in pending {
        let what = match saved.region {
            Some(r) => restore::find_region(r, saved.display.as_ref(), &displays)
                .map(overlay::Source::Region),
            None => restore::find(&saved, windows, &taken).map(overlay::Source::Window),
        };
        let id = match &what {
            Ok(overlay::Source::Window(id)) => Some(*id),
            _ => None,
        };
        match what.map(|what| reopen(what, &saved)) {
            Ok(Ok(())) => {
                log(&format!("restored {}", saved.app));
                taken.extend(id.map(|id| (id, saved.crop)));
            }
            Err(restore::NotFound::Missing) if give_up => {
                log(&format!("not restored, no window: {}", saved.app));
            }
            _ => left.push(saved),
        }
    }
    PENDING.set(left);
}

/// Main thread: floats `what` as `saved` was.
fn reopen(what: overlay::Source, saved: &restore::Saved) -> Result<(), Error> {
    let config = crate::config::load()?;
    let info = open(what, &config.window)?;
    if saved.region.is_some() && saved.display.is_none() {
        log("restored a region saved by an older version: its display is assumed");
        // Not recorded, so the assumption doesn't become permanent.
        SESSIONS.with_borrow_mut(|s| s.get_mut(&info.id).expect("just opened").display = None);
    }
    // The window is open: a setting that no longer fits is logged, not retried (that would float
    // the window again).
    SESSIONS.with_borrow(|s| {
        let p = &s[&info.id];
        if saved.crop.is_some()
            && let Err(e) = p.set_crop(saved.crop)
        {
            log(&format!(
                "restore {}: crop: {}",
                saved.app,
                without_titles(&e)
            ));
        }
        p.set_frame(saved.frame); // after the crop, which reshapes the window
        p.set_opacity(saved.opacity);
        p.set_click_through(saved.click_through);
        p.set_fade(saved.fade);
        if saved.bubble
            && let Err(e) = p.set_bubble(true)
        {
            log(&format!(
                "restore {}: bubble: {}",
                saved.app,
                without_titles(&e)
            ));
        }
    });
    Ok(())
}

/// The video a `--video` session shows.
struct VideoSource {
    /// The browser window holding the video's tab.
    browser: WindowInfo,
    tab: video::TabId,
    /// Set on the page, to notice when another tab is in front (crop mode).
    mark: String,
    /// The video in the browser window, in crop mode.
    crop: Rect,
    /// The browser's Picture in Picture window showing the video, in PiP mode.
    pip: Option<WindowId>,
}

/// Off the main thread: finds the video in browser window `id` and, with `pip`, opens it in
/// Picture in Picture. Before the floating window opens, so a page without a video opens nothing.
fn video_source(id: WindowId, pip: bool) -> Result<VideoSource, Error> {
    let browser = macos::window_info(id)?;
    // Unique per open, so a tab floated before doesn't count as this one.
    let mark = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
        .to_string();
    let mut bridge = video::Bridge::default();
    let state = video::state(&mut bridge, &browser, None, &mark, true, "")?
        .expect("claiming never answers away");
    let pip = match pip {
        true => Some(video::start_pip(
            &mut bridge,
            &browser,
            state.tab.clone(),
            &mark,
        )?),
        false => None,
    };
    Ok(VideoSource {
        crop: state.crop(browser.bounds),
        tab: state.tab,
        browser,
        mark,
        pip,
    })
}

/// Session thread of `open --video`: runs media bar clicks, and once a second updates the bar
/// and, in crop mode, moves the crop after the video. Ends when the session closes, leaving
/// Picture in Picture.
fn follow_video(session: u32, v: VideoSource, rx: mpsc::Receiver<MediaButton>) {
    let mut bridge = video::Bridge::default();
    follow(session, &v, &rx, &mut bridge);
    if v.pip.is_some() {
        let _ = bridge.run_js(&v.browser, Some(v.tab.clone()), video::LEAVE_PIP);
    }
}

fn follow(
    session: u32,
    v: &VideoSource,
    rx: &mpsc::Receiver<MediaButton>,
    bridge: &mut video::Bridge,
) {
    let mark = &v.mark;
    let (mut w, mut crop) = (v.browser.clone(), v.crop);
    // PiP shows the video whatever tab is in front: talk to its tab. A crop shows the active
    // tab: ask that one, and notice when it isn't the video's.
    let tab = v.pip.map(|_| v.tab.clone());
    let mut last_error = String::new(); // logged once, not every second
    loop {
        let button = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(b) => Some(b),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        // Not only `Disconnected`: AppKit may keep a closed window (and so `rx`'s sender) alive.
        if !on_main(move || SESSIONS.with_borrow(|s| s.contains_key(&session))) {
            return;
        }
        // The browser window is found by its bounds, so follow it when it moves.
        match macos::window_bounds(w.id) {
            Ok(Some(bounds)) => w.bounds = bounds,
            Ok(None) => return,
            Err(_) => continue,
        }
        let action = button.map_or("", video::action);
        let mut state = video::state(bridge, &w, tab.clone(), mark, false, action);
        if let Ok(Some(s)) = &state
            && s.blocked
        {
            // Unmuted play needs a user interaction first: a background key press counts.
            // shortcut: types "x" if a text field in the page has focus; pick a safer key if
            // that ever bites.
            if input::poke(&w, input::Poke::KeyX).is_ok() {
                let play = video::action(MediaButton::PlayPause);
                state = video::state(bridge, &w, tab.clone(), mark, false, play);
            }
        }
        // Scrolled away, browser busy: keep the last crop and try again.
        let state = match state {
            Ok(s) => s,
            Err(e) => {
                let e = without_titles(&e);
                if e != last_error {
                    log(&format!("session {session}: {e}"));
                    last_error = e;
                }
                continue;
            }
        };
        let Some(state) = state else {
            // The crop would show whatever tab is in front now.
            DispatchQueue::main().exec_async(move || {
                SESSIONS.with_borrow(|s| s.get(&session).map(|p| p.set_notice(Some(AWAY))));
            });
            continue;
        };
        let moved = state.crop(w.bounds);
        let new_crop = (tab.is_none() && moved != crop).then_some(moved);
        crop = moved;
        let clock = state.clock();
        DispatchQueue::main().exec_async(move || {
            SESSIONS.with_borrow(|s| {
                if let Some(panel) = s.get(&session) {
                    if let Some(r) = new_crop {
                        let _ = panel.set_crop(Some(r));
                    }
                    panel.set_media_state(state.paused, state.muted, &clock);
                    panel.set_notice(None);
                }
            })
        });
    }
}

const AWAY: &str = "Video tab is in the background.\nBring it to the front to see it here.";

/// Finds a window on the current desktop first, then on other desktops: started from a
/// fullscreen terminal, the window you want is usually on another Space.
fn find(selector: &Selector, first: bool) -> Result<WindowId, Error> {
    match pinpane_core::select(&macos::list_windows(false)?, selector, first) {
        Err(Error::WindowNotFound(_)) => {
            pinpane_core::select(&macos::list_windows(true)?, selector, first).map(|w| w.id)
        }
        other => other.map(|w| w.id),
    }
}

/// Runs `work` on the main thread and waits for its result.
fn on_main<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let mut out = None;
    DispatchQueue::main().exec_sync(|| out = Some(work()));
    out.expect("exec_sync runs the closure before returning")
}

/// The socket's folder is private already; this also refuses other users' processes (plan §18).
fn same_user(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    unsafe {
        libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::getuid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_has_no_titles() {
        let check = |e: Error, expected: &str| assert_eq!(without_titles(&e), expected);
        check(
            Error::AmbiguousWindow(vec!["1  Mail  Secret".into(), "2  Mail  Secret".into()]),
            "2 windows match",
        );
        check(
            Error::WindowNotFound("title \"Secret\"".into()),
            "no window found",
        );
        check(
            Error::Platform("in another tab (\"The \"Secret\" plan\"): bring it".into()),
            "platform error: in another tab (\"…\"): bring it",
        );
        check(
            Error::Platform("one \" quote".into()),
            "platform error: one \"…\" quote",
        );
        check(
            Error::Platform("plain (-3805)".into()),
            "platform error: plain (-3805)",
        );
        // What serde quotes from a bad request.
        let e = parse(r#"{"version":1,"command":"close","id":"Secret"}"#).unwrap_err();
        assert!(!without_titles(&e).contains("Secret"));
        let open =
            parse(r#"{"version":1,"command":"open","target":{"title":"Secret"},"first":false}"#);
        assert_eq!(open.unwrap().name(), "open");
    }

    #[test]
    fn permits_are_limited_and_come_back() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let mut all: Vec<Permit> = (0..MAX_CONNECTIONS)
            .map(|_| Permit::take(&COUNT).unwrap())
            .collect();
        assert!(Permit::take(&COUNT).is_none());
        assert!(Permit::take(&COUNT).is_none()); // a refusal uses none up
        // A thread that never started, and one that panicked.
        let permit = all.pop();
        drop(move || drop(permit));
        let permit = all.pop();
        let panicked = std::thread::spawn(move || {
            let _permit = permit;
            panic!("expected by this test");
        });
        assert!(panicked.join().is_err());
        assert_eq!(COUNT.load(Ordering::Relaxed), MAX_CONNECTIONS - 2);
        drop(all);
        assert_eq!(COUNT.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_request_has_one_deadline() {
        let read = |limit, client: fn(UnixStream)| {
            let (ours, theirs) = UnixStream::pair().unwrap();
            let client = std::thread::spawn(move || client(theirs));
            let start = Instant::now();
            let line = read_request(&ours, Duration::from_millis(limit));
            drop(ours);
            client.join().unwrap();
            (line, start.elapsed())
        };
        let (line, _) = read(5000, |mut s| {
            s.write_all(b"he").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            s.write_all(b"llo\n").unwrap();
        });
        assert_eq!(line.as_deref(), Some("hello\n"));
        // Silent, then a byte at a time: each byte must not restart the clock.
        let (line, _) = read(100, |mut s| {
            let _ = s.read(&mut [0]); // until the other end closes
        });
        assert_eq!(line, None);
        let (line, took) = read(100, |mut s| {
            while s.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(line, None);
        assert!(took < Duration::from_secs(3), "{took:?}");
        // Without an end.
        let (line, _) = read(5000, |mut s| while s.write_all(&[b'x'; 4096]).is_ok() {});
        assert_eq!(line, None);
    }

    /// Through a real socket. Only `ping`, which needs no main thread.
    #[test]
    fn serves_after_bad_clients() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        const PING: &str = "{\"version\":1,\"command\":\"ping\"}\n";
        let path = std::env::temp_dir().join(format!("pinpane-test-{}.sock", std::process::id()));
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || listen(&listener, &COUNT));
        let ask = |request: &str| {
            let mut s = UnixStream::connect(&path).unwrap();
            let _ = s.write_all(request.as_bytes()); // may be closed already
            let mut reply = String::new();
            let _ = s.read_to_string(&mut reply);
            reply
        };
        let wait_for = |n| {
            let start = Instant::now();
            while COUNT.load(Ordering::Relaxed) != n {
                assert!(start.elapsed() < Duration::from_secs(4), "not {n}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        assert!(ask(PING).contains("\"Ok\""));
        assert!(ask("nonsense\n").contains("bad request"));
        for request in [PING, &PING[..9], ""] {
            let mut s = UnixStream::connect(&path).unwrap();
            let _ = s.write_all(request.as_bytes()); // and gone before the reply
        }
        assert!(ask(PING).contains("\"Ok\"")); // served in order: the others were accepted
        // Idle clients take every place; more are closed at once.
        wait_for(0);
        let idle: Vec<UnixStream> = (0..MAX_CONNECTIONS)
            .map(|_| UnixStream::connect(&path).unwrap())
            .collect();
        wait_for(MAX_CONNECTIONS);
        assert_eq!(ask(PING), "");
        drop(idle);
        wait_for(0);
        assert!(ask(PING).contains("\"Ok\""));
        let _ = fs::remove_file(&path);
    }
}
