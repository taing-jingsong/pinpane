//! Input forwarding experiment (plan §11, spike E5). Not product code yet.

use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventType, CGMouseButton, CGPreflightPostEventAccess,
    CGRequestPostEventAccess, CGScrollEventUnit,
};

use crate::{Error, WindowInfo};

/// macOS virtual key code for the "x" key (kVK_ANSI_X).
const KEY_X: u16 = 7;

#[derive(Debug, Clone, Copy)]
pub enum Poke {
    /// Left click at a point given as fractions (0..1) of the window's width and height.
    Click { fx: f64, fy: f64, tag_window: bool },
    /// Scroll down by this many pixels, with the pointer at the window centre.
    Scroll { pixels: i32 },
    /// Press and release "x".
    KeyX,
}

/// Whether this app may post input events (Accessibility permission). With `request`,
/// shows the system request if not granted yet.
pub fn post_access(request: bool) -> bool {
    CGPreflightPostEventAccess() || (request && CGRequestPostEventAccess())
}

/// Name of the app that currently has keyboard focus.
pub fn frontmost_app() -> String {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// Posts one synthetic event directly to the window's process, without moving the pointer
/// or activating the app.
pub fn poke(window: &WindowInfo, action: Poke) -> Result<(), Error> {
    if !post_access(true) {
        return Err(Error::Platform(
            "Accessibility permission missing. Enable Pinpane in System Settings → Privacy & Security → Accessibility".into(),
        ));
    }
    let b = window.bounds;
    // Global display coordinates, top-left origin: the same space as the window bounds.
    let at = |fx: f64, fy: f64| CGPoint::new(b.x + b.width * fx, b.y + b.height * fy);
    let pid = window.process_id as libc::pid_t;
    let fail = || Error::Platform("could not create input event".into());

    match action {
        Poke::Click { fx, fy, tag_window } => {
            for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
                let event = CGEvent::new_mouse_event(None, kind, at(fx, fy), CGMouseButton::Left)
                    .ok_or_else(fail)?;
                if tag_window {
                    // Tell the app which of its windows the click is for, as WindowServer would
                    // for a real click. Some apps ignore background clicks without it.
                    let wid = window.id.0 as i64;
                    CGEvent::set_integer_value_field(
                        Some(&event),
                        CGEventField::MouseEventWindowUnderMousePointer,
                        wid,
                    );
                    CGEvent::set_integer_value_field(
                        Some(&event),
                        CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
                        wid,
                    );
                }
                CGEvent::post_to_pid(pid, Some(&event));
            }
        }
        Poke::Scroll { pixels } => {
            let event =
                CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, -pixels, 0, 0)
                    .ok_or_else(fail)?;
            CGEvent::set_location(Some(&event), at(0.5, 0.5));
            CGEvent::post_to_pid(pid, Some(&event));
        }
        Poke::KeyX => {
            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(None, KEY_X, down).ok_or_else(fail)?;
                CGEvent::post_to_pid(pid, Some(&event));
            }
        }
    }
    Ok(())
}
