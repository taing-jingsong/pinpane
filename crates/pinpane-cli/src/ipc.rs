//! Protocol and client for the background process (plan §13).
//!
//! One connection per request: the CLI writes one JSON line, the daemon answers one JSON line and
//! closes. Debug by hand with `echo '{"version":1,"command":"ping"}' | nc -U <socket>`.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use pinpane_core::macos::overlay::MediaButton;
use pinpane_core::{Error, Rect, WindowInfo};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 1;
/// Longest accepted request or reply line, in bytes.
pub const MAX_LINE: u64 = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Replies `{"pid": <daemon pid>}`.
    Ping,
    /// Replies, then quits the daemon.
    Stop,
    /// Replies `[WindowInfo]`.
    List { all: bool },
    /// Replies `SessionInfo`.
    Open {
        target: Target,
        first: bool,
        /// Maximum initial size; `None` takes the config file's (`config.rs`).
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        height: Option<f64>,
        /// Float the video in a Chromium browser window (`video.rs`): through Picture in
        /// Picture, or with `no_pip` by cropping the browser window.
        #[serde(default)]
        video: bool,
        #[serde(default)]
        no_pip: bool,
    },
    /// Replies `[SessionInfo]`.
    Sessions,
    /// Changes how a session's window looks or behaves; `None` keeps a setting.
    /// Replies `{}`.
    Set {
        id: u32,
        opacity: Option<f64>,
        click_through: Option<bool>,
        #[serde(default)]
        crop: Option<Crop>,
        #[serde(default)]
        bubble: Option<bool>,
        /// Fade while the pointer is over the window (F25).
        #[serde(default)]
        fade: Option<bool>,
    },
    /// Presses a media bar button of a `--video` session. Replies `{}` before the page acts.
    Media { id: u32, button: MediaButton },
    /// Closes one session, or all with `None`. Replies `{"closed": <count>}`.
    Close { id: Option<u32> },
    /// Replies `DoctorReport`.
    Doctor,
}

impl Command {
    /// For the log: without the arguments, which can hold window titles.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Ping => "ping",
            Command::Stop => "stop",
            Command::List { .. } => "list",
            Command::Open { .. } => "open",
            Command::Sessions => "sessions",
            Command::Set { .. } => "set",
            Command::Media { .. } => "media",
            Command::Close { .. } => "close",
            Command::Doctor => "doctor",
        }
    }
}

/// Part of the source window to show.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Crop {
    /// The whole window.
    Off,
    /// Points from the window's top-left corner.
    Area(Rect),
}

/// Which window to open.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Id(u64),
    App(String),
    Title(String),
    /// Ask the user with the system window picker.
    Pick,
    /// A rectangle of the screen (F26), or `None` to let the user drag one out.
    Region(Option<Rect>),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: u32,
    pub window: WindowInfo,
    /// Shrunk to a bubble.
    #[serde(default)]
    pub bubble: bool,
    /// Opened with `--video`: has media controls.
    #[serde(default)]
    pub video: bool,
    #[serde(default)]
    pub click_through: bool,
}

/// Checks that only the app itself can make: permissions belong to the process asking.
#[derive(Debug, Serialize, Deserialize)]
pub struct DoctorReport {
    pub pid: u32,
    pub bundle: Option<PathBuf>,
    pub screen_recording: bool,
    pub accessibility: bool,
    /// One line per hotkey, e.g. "⌃⌥⌘X close all floating windows: ok".
    pub hotkeys: Vec<String>,
    /// Debug builds only.
    pub responsible_process: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub version: u32,
    pub result: Result<Value, Error>,
}

/// Per-user temporary folder (`/var/folders/…/T/`), read from the system instead of `$TMPDIR`
/// so the CLI and the app agree even if their environments differ. Only this user can open it.
pub fn dir() -> PathBuf {
    let mut buf = [0u8; libc::PATH_MAX as usize];
    let n = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n == 0 || n > buf.len() {
        return std::env::temp_dir();
    }
    PathBuf::from(OsStr::from_bytes(&buf[..n - 1])) // n counts the trailing NUL
}

pub fn socket_path() -> PathBuf {
    dir().join("pinpane.sock")
}

/// Path of the enclosing Pinpane.app, if this binary is inside one.
pub fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = exe.parent()?.parent()?.parent()?; // <bundle>/Contents/MacOS/pinpane
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// Sends `command`, starting the daemon if needed, and decodes the reply.
pub fn call<T: DeserializeOwned>(command: Command) -> Result<T, Error> {
    serde_json::from_value(request(command, true)?).map_err(|e| {
        Error::DaemonUnreachable(format!("unexpected reply ({e}); try `pinpane stop`"))
    })
}

/// Sends `command` to the daemon and returns its reply. With `autostart`, starts the daemon
/// first when none answers.
pub fn request(command: Command, autostart: bool) -> Result<Value, Error> {
    let unreachable = |e: std::io::Error| Error::DaemonUnreachable(e.to_string());
    // Generous: opening a window waits for ScreenCaptureKit, which has its own 10 s timeout;
    // with the picker it waits for the user (the daemon gives up after 2 minutes).
    let wait = match &command {
        Command::Open {
            target: Target::Pick | Target::Region(None),
            ..
        } => 130,
        _ => 30,
    };
    let mut stream = connect(autostart)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(wait)))
        .map_err(unreachable)?;
    let mut line = serde_json::to_string(&Request {
        version: VERSION,
        command,
    })
    .expect("plain data serializes");
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(unreachable)?;

    let mut reply = String::new();
    BufReader::new((&stream).take(MAX_LINE))
        .read_line(&mut reply)
        .map_err(unreachable)?;
    let reply: Response = serde_json::from_str(&reply).map_err(|e| {
        Error::DaemonUnreachable(format!("unreadable reply ({e}); try `pinpane stop`"))
    })?;
    if reply.version != VERSION {
        return Err(Error::DaemonUnreachable(format!(
            "it speaks protocol version {}, this CLI {VERSION}; run `pinpane stop` to restart it",
            reply.version
        )));
    }
    reply.result
}

fn connect(autostart: bool) -> Result<UnixStream, Error> {
    let path = socket_path();
    match UnixStream::connect(&path) {
        Ok(stream) => return Ok(stream),
        Err(e) if !autostart => return Err(Error::DaemonUnreachable(e.to_string())),
        Err(_) => start_daemon()?,
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        match UnixStream::connect(&path) {
            Ok(stream) => return Ok(stream),
            Err(e) if Instant::now() > deadline => {
                return Err(Error::DaemonUnreachable(format!(
                    "it did not start within 5 s ({e}). Log: {}",
                    crate::daemon::log_path().display()
                )));
            }
            Err(_) => {}
        }
    }
}

/// Starts `Pinpane.app daemon` through LaunchServices, so its permissions are Pinpane's own.
fn start_daemon() -> Result<(), Error> {
    let bundle = bundle_path().ok_or_else(|| {
        Error::DaemonUnreachable(
            "this binary is not inside Pinpane.app, so it cannot start it. \
             Run target/macos/Pinpane.app/Contents/MacOS/pinpane instead"
                .into(),
        )
    })?;
    // -n: a new instance, even if `pinpane open` already runs one. -g: stay in the background.
    let mut open = std::process::Command::new("/usr/bin/open");
    open.args(["-n", "-g"]);
    // `open` doesn't pass our environment on; carry the debug screenshot switch over.
    if cfg!(debug_assertions) && std::env::var_os("PINPANE_SCREENSHOTS").is_some() {
        open.args(["--env", "PINPANE_SCREENSHOTS=1"]);
    }
    let status = open
        .arg(&bundle)
        .args(["--args", "daemon"])
        .status()
        .map_err(|e| Error::DaemonUnreachable(format!("cannot run /usr/bin/open: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::DaemonUnreachable(format!(
            "/usr/bin/open failed ({status})"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format() {
        let req: Request = serde_json::from_str(r#"{"version":1,"command":"ping"}"#).unwrap();
        assert_eq!((req.version, req.command), (1, Command::Ping));
        let req: Request = serde_json::from_str(
            r#"{"version":1,"command":"open","target":{"app":"Safari"},"first":false,"width":400,"height":300}"#,
        )
        .unwrap();
        assert_eq!(
            req.command,
            Command::Open {
                target: Target::App("Safari".into()),
                first: false,
                width: Some(400.0),
                height: Some(300.0),
                video: false,
                no_pip: false
            }
        );

        let req: Request = serde_json::from_str(
            r#"{"version":1,"command":"set","id":2,"opacity":0.5,"click_through":null,"crop":{"area":{"x":0,"y":10,"width":200,"height":100}}}"#,
        )
        .unwrap();
        assert_eq!(
            req.command,
            Command::Set {
                id: 2,
                opacity: Some(0.5),
                click_through: None,
                crop: Some(Crop::Area(Rect {
                    x: 0.0,
                    y: 10.0,
                    width: 200.0,
                    height: 100.0
                })),
                bubble: None,
                fade: None
            }
        );

        let pick = serde_json::to_string(&Target::Pick).unwrap();
        assert_eq!(pick, r#""pick""#);

        let req: Request =
            serde_json::from_str(r#"{"version":1,"command":"media","id":3,"button":"play_pause"}"#)
                .unwrap();
        assert_eq!(
            req.command,
            Command::Media {
                id: 3,
                button: MediaButton::PlayPause
            }
        );

        let reply = Response {
            version: VERSION,
            result: Err(Error::WindowNotFound("app X".into())),
        };
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            json,
            r#"{"version":1,"result":{"Err":{"WindowNotFound":"app X"}}}"#
        );
        let back: Response = serde_json::from_str(&json).unwrap();
        assert!(matches!(back.result, Err(Error::WindowNotFound(w)) if w == "app X"));
    }
}
