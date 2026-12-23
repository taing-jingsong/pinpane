//! macOS backend: window discovery through ScreenCaptureKit (plan §8.1).

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{SCShareableContent, SCWindow};

use crate::{Error, Rect, WindowId, WindowInfo};

/// SCStreamErrorUserDeclined: no Screen Recording permission.
const SC_ERROR_USER_DECLINED: isize = -3801;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

/// Whether macOS has granted Screen Recording to this process's responsible app. Never prompts.
pub fn screen_capture_allowed() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Lists normal, on-screen application windows, excluding our own process.
pub fn list_windows() -> Result<Vec<WindowInfo>, Error> {
    let (tx, rx) = mpsc::channel();
    let own_pid = std::process::id();

    // Runs on a ScreenCaptureKit queue; convert to plain Rust data there so nothing ObjC crosses threads.
    let handler = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        let result = match (unsafe { content.as_ref() }, unsafe { err.as_ref() }) {
            (Some(content), _) => Ok(unsafe { content.windows() }
                .iter()
                .filter_map(|w| to_info(&w, own_pid))
                .collect()),
            (None, Some(err)) if err.code() == SC_ERROR_USER_DECLINED => {
                Err(Error::PermissionDenied)
            }
            (None, Some(err)) => Err(Error::Platform(format!(
                "{} ({} {})",
                err.localizedDescription(),
                err.domain(),
                err.code()
            ))),
            (None, None) => Err(Error::Platform("no content and no error".into())),
        };
        let _ = tx.send(result);
    });

    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &handler,
        );
    }

    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| Error::Platform("timed out waiting for ScreenCaptureKit".into()))?
}

fn to_info(w: &SCWindow, own_pid: u32) -> Option<WindowInfo> {
    unsafe {
        let app = w.owningApplication()?;
        let pid = u32::try_from(app.processID()).ok()?;
        let frame = w.frame();
        // Layer 0 = normal app windows; others are menus, the Dock, overlays, etc.
        if pid == own_pid
            || w.windowLayer() != 0
            || frame.size.width < 1.0
            || frame.size.height < 1.0
        {
            return None;
        }
        Some(WindowInfo {
            id: WindowId(w.windowID().into()),
            title: w.title().map(|t| t.to_string()).unwrap_or_default(),
            app_name: app.applicationName().to_string(),
            process_id: pid,
            bounds: Rect {
                x: frame.origin.x,
                y: frame.origin.y,
                width: frame.size.width,
                height: frame.size.height,
            },
        })
    }
}
