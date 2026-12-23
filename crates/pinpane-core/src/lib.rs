pub mod window;

#[cfg(target_os = "macos")]
pub mod macos;

pub use window::{Error, Rect, WindowId, WindowInfo};
