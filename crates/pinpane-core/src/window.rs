//! Platform-independent window metadata (plan §6).

use std::fmt;

/// Opaque platform window ID (CGWindowID on macOS, HWND on Windows).
/// IDs can be reused after a window closes: check `process_id` too before acting on one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

/// Rectangle in logical units: points on macOS, DIPs on Windows. Never pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub app_name: String,
    pub process_id: u32,
    pub bounds: Rect,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Screen Recording permission is missing for the responsible process (plan §8.5).
    PermissionDenied,
    Platform(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::PermissionDenied => write!(
                f,
                "Screen Recording permission denied. Grant it in System Settings → Privacy & Security → Screen & System Audio Recording"
            ),
            Error::Platform(msg) => write!(f, "platform error: {msg}"),
        }
    }
}

impl std::error::Error for Error {}
