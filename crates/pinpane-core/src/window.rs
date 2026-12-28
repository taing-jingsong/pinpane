//! Platform-independent window metadata (plan §6).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Opaque platform window ID (CGWindowID on macOS, HWND on Windows).
/// IDs can be reused after a window closes: check `process_id` too before acting on one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowId(pub u64);

/// Rectangle in logical units: points on macOS, DIPs on Windows. Never pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub app_name: String,
    /// The app's bundle ID (macOS), if it has one.
    #[serde(default)]
    pub bundle_id: Option<String>,
    pub process_id: u32,
    pub bounds: Rect,
}

/// A display, recognizable after a restart or a rearrangement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub uuid: String,
    /// In points from the main display's top-left corner.
    pub bounds: Rect,
}

/// Serializable so the background process can send it to the CLI unchanged (plan §13).
#[derive(Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Error {
    /// Screen Recording permission is missing for the responsible process (plan §8.5).
    PermissionDenied,
    /// No window matches; the string describes what was looked for.
    WindowNotFound(String),
    /// The source window closed, or its app quit, while it was being captured.
    WindowClosed,
    /// Several windows match; one line per match.
    AmbiguousWindow(Vec<String>),
    /// No floating window has this session ID.
    SessionNotFound(u32),
    /// The CLI cannot reach or start the background process; the string says why.
    DaemonUnreachable(String),
    Platform(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::PermissionDenied => write!(
                f,
                "Screen Recording permission denied. Grant it in System Settings → Privacy & Security → Screen & System Audio Recording"
            ),
            Error::WindowClosed => write!(f, "the source window closed"),
            Error::WindowNotFound(what) => write!(
                f,
                "no window found for {what}. Run `pinpane list` to see windows"
            ),
            Error::AmbiguousWindow(matches) => write!(
                f,
                "{} windows match; use --window-id, or --first to take the first:\n  {}",
                matches.len(),
                matches.join("\n  ")
            ),
            Error::SessionNotFound(id) => {
                write!(f, "no session {id}. Run `pinpane sessions` to see them")
            }
            Error::DaemonUnreachable(why) => {
                write!(f, "cannot reach Pinpane's background process: {why}")
            }
            Error::Platform(msg) => write!(f, "platform error: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

/// How the user picks a source window on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// App name, case-insensitive exact match ("safari" matches "Safari").
    App(String),
    /// Case-insensitive substring of the window title.
    Title(String),
}

/// Picks the one window matching `selector`. With several matches it fails, unless `first`
/// is set, in which case it takes the first in list order.
pub fn select<'a>(
    windows: &'a [WindowInfo],
    selector: &Selector,
    first: bool,
) -> Result<&'a WindowInfo, Error> {
    let matches: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| match selector {
            Selector::App(name) => w.app_name.eq_ignore_ascii_case(name),
            Selector::Title(text) => w.title.to_lowercase().contains(&text.to_lowercase()),
        })
        .collect();
    match matches.as_slice() {
        [] => Err(Error::WindowNotFound(match selector {
            Selector::App(name) => format!("app \"{name}\""),
            Selector::Title(text) => format!("title containing \"{text}\""),
        })),
        [one] => Ok(one),
        [first_match, ..] if first => Ok(first_match),
        many => Err(Error::AmbiguousWindow(
            many.iter()
                .map(|w| format!("{}  {}  {}", w.id.0, w.app_name, w.title))
                .collect(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u64, app: &str, title: &str) -> WindowInfo {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        WindowInfo {
            id: WindowId(id),
            title: title.into(),
            app_name: app.into(),
            bundle_id: None,
            process_id: 1,
            bounds,
        }
    }

    #[test]
    fn select_by_app_and_title() {
        let ws = [
            win(1, "Safari", "Docs"),
            win(2, "Code", "main.rs — pinpane"),
            win(3, "Code", "README.md"),
        ];
        assert_eq!(
            select(&ws, &Selector::App("safari".into()), false)
                .unwrap()
                .id,
            WindowId(1)
        );
        assert_eq!(
            select(&ws, &Selector::Title("MAIN.RS".into()), false)
                .unwrap()
                .id,
            WindowId(2)
        );
        assert!(
            matches!(select(&ws, &Selector::App("code".into()), false), Err(Error::AmbiguousWindow(m)) if m.len() == 2)
        );
        assert_eq!(
            select(&ws, &Selector::App("code".into()), true).unwrap().id,
            WindowId(2)
        );
        assert!(matches!(
            select(&ws, &Selector::App("Mail".into()), true),
            Err(Error::WindowNotFound(_))
        ));
    }
}
