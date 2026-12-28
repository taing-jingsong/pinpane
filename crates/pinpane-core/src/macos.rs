//! macOS backend: window discovery through ScreenCaptureKit (plan §8.1).

use std::sync::mpsc;
use std::time::Duration;

pub mod ax;
pub mod capture;
pub mod hotkeys;
pub mod input;
pub mod menubar;
pub mod overlay;
pub mod picker;
pub mod selector;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{SCShareableContent, SCWindow};

use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFNumberType, CFRetained, CFString, CFUUID, CGRect,
};
use objc2_core_graphics::{
    CGDisplayBounds, CGError, CGGetActiveDisplayList, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowBounds,
    kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};

use crate::{Display, Error, Rect, WindowId, WindowInfo};

/// SCStreamErrorUserDeclined: no Screen Recording permission.
const SC_ERROR_USER_DECLINED: isize = -3801;
/// SCStreamErrorNoCaptureSource: the window being captured is gone.
const SC_ERROR_NO_CAPTURE_SOURCE: isize = -3815;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGMainDisplayID() -> u32;
}

#[link(name = "ColorSync", kind = "framework")]
unsafe extern "C" {
    /// Null for an unknown display; the caller owns the result.
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *mut CFUUID;
}

/// The displays in use. One without a UUID is left out. Needs no permission.
pub fn displays() -> Result<Vec<Display>, Error> {
    let mut ids = [0u32; 32];
    let mut count = 0;
    let status = unsafe { CGGetActiveDisplayList(32, ids.as_mut_ptr(), &mut count) };
    if status != CGError::Success {
        return Err(Error::Platform(format!(
            "cannot list displays ({})",
            status.0
        )));
    }
    Ok(ids[..count as usize]
        .iter()
        .filter_map(|&id| display(id))
        .collect())
}

pub(crate) fn display(id: u32) -> Option<Display> {
    let uuid = std::ptr::NonNull::new(unsafe { CGDisplayCreateUUIDFromDisplayID(id) })?;
    let uuid = unsafe { CFRetained::from_raw(uuid) };
    Some(Display {
        uuid: CFUUID::new_string(None, Some(&uuid))?.to_string(),
        bounds: to_rect(CGDisplayBounds(id)),
    })
}

fn to_rect(r: CGRect) -> Rect {
    Rect {
        x: r.origin.x,
        y: r.origin.y,
        width: r.size.width,
        height: r.size.height,
    }
}

/// Whether macOS has granted Screen Recording to this process's responsible app. Never prompts.
pub fn screen_capture_allowed() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Lists normal application windows, excluding our own process. Without `all`, only windows on
/// the current desktop (Space); with it, also windows on other Spaces and hidden ones.
pub fn list_windows(all: bool) -> Result<Vec<WindowInfo>, Error> {
    let own_pid = std::process::id();
    let content = shareable_content(!all)?;
    Ok(unsafe { content.windows() }
        .iter()
        .filter_map(|w| to_info(&w, own_pid))
        // Drop toolbars, strips and helper windows; off-screen ones must also have a title.
        .filter(|w| {
            w.bounds.width >= 100.0 && w.bounds.height >= 100.0 && (!all || !w.title.is_empty())
        })
        .collect())
}

/// The frontmost app's frontmost window on the current desktop: what the user is looking at.
/// A number from a CoreGraphics window description.
fn number(dict: &CFDictionary, key: &CFString) -> Option<i64> {
    let value = unsafe { dict.value((key as *const CFString).cast()) };
    let value = unsafe { value.cast::<CFNumber>().as_ref() }?;
    let mut out = 0i64;
    unsafe { value.value(CFNumberType::SInt64Type, (&raw mut out).cast()) }.then_some(out)
}

/// The window's bounds if the window server still lists it, on any desktop. A closed window
/// stays listed for up to ~30 s, looking like a minimized one (spike E8 follow-up).
pub fn window_bounds(id: WindowId) -> Result<Option<Rect>, Error> {
    // Not OptionIncludingWindow: it leaves out windows on other desktops.
    let all = CGWindowListCopyWindowInfo(CGWindowListOption::OptionAll, kCGNullWindowID)
        .ok_or_else(|| Error::Platform("cannot read the window list".into()))?;
    let found = (0..all.count())
        .filter_map(|i| unsafe { all.value_at_index(i).cast::<CFDictionary>().as_ref() })
        .find(|d| number(d, unsafe { kCGWindowNumber }) == Some(id.0 as i64));
    Ok(found.map(|d| {
        let bounds = unsafe { d.value((kCGWindowBounds as *const CFString).cast()) };
        let mut r = CGRect::default();
        unsafe {
            CGRectMakeWithDictionaryRepresentation(bounds.cast::<CFDictionary>().as_ref(), &mut r)
        };
        to_rect(r)
    }))
}

pub fn front_window() -> Result<WindowInfo, Error> {
    let pid = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
        .ok_or_else(|| Error::WindowNotFound("the frontmost app".into()))?;
    let windows = list_windows(false)?;
    // CoreGraphics lists on-screen windows front to back; ScreenCaptureKit's order is arbitrary.
    let ordered = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )
    .ok_or_else(|| Error::Platform("cannot read the window list".into()))?;
    (0..ordered.count())
        .filter_map(|i| unsafe { ordered.value_at_index(i).cast::<CFDictionary>().as_ref() })
        .filter(|d| number(d, unsafe { kCGWindowOwnerPID }) == Some(pid.into()))
        .filter(|d| number(d, unsafe { kCGWindowLayer }) == Some(0)) // normal windows only
        .filter_map(|d| number(d, unsafe { kCGWindowNumber }))
        .find_map(|id| windows.iter().find(|w| w.id.0 as i64 == id).cloned())
        .ok_or_else(|| Error::WindowNotFound("a window of the frontmost app".into()))
}

/// Metadata for one window by ID, including windows on other Spaces.
pub fn window_info(id: WindowId) -> Result<WindowInfo, Error> {
    let window = find_window(id)?;
    to_info(&window, std::process::id()).ok_or_else(|| not_found(id))
}

/// `source` where it is now. Unlike `window_info`, needs no Screen Recording permission: the
/// window server gives bounds to anyone (spike E7, picked windows).
pub(crate) fn refreshed(source: &WindowInfo) -> Result<WindowInfo, Error> {
    let bounds = window_bounds(source.id)?.ok_or_else(|| not_found(source.id))?;
    Ok(WindowInfo {
        bounds,
        ..source.clone()
    })
}

/// Finds a capturable window by ID, including windows on other Spaces.
pub(crate) fn find_window(id: WindowId) -> Result<Retained<SCWindow>, Error> {
    let content = shareable_content(false)?;
    unsafe { content.windows() }
        .iter()
        .find(|w| u64::from(unsafe { w.windowID() }) == id.0)
        .ok_or_else(|| not_found(id))
}

fn not_found(id: WindowId) -> Error {
    Error::WindowNotFound(format!("window ID {}", id.0))
}

/// Snapshot of capturable windows. Blocks until ScreenCaptureKit answers (max 10 s).
pub(crate) fn shareable_content(
    on_screen_only: bool,
) -> Result<Retained<SCShareableContent>, Error> {
    // shortcut: SCShareableContent is an immutable snapshot (Sendable in Swift), so moving it
    // across threads is safe; objc2 just doesn't mark it Send. Revisit if objc2 adds the impl.
    struct SendContent(Retained<SCShareableContent>);
    unsafe impl Send for SendContent {}

    let (tx, rx) = mpsc::channel();
    let handler = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        let result = match unsafe { Retained::retain(content) } {
            Some(content) => Ok(SendContent(content)),
            None => Err(to_error(unsafe { err.as_ref() })),
        };
        let _ = tx.send(result);
    });

    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, on_screen_only, &handler,
        );
    }

    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| Error::Platform("timed out waiting for ScreenCaptureKit".into()))?
        .map(|c| c.0)
}

/// Maps a ScreenCaptureKit NSError to our error type.
pub(crate) fn to_error(err: Option<&NSError>) -> Error {
    match err {
        Some(err) if err.code() == SC_ERROR_USER_DECLINED => Error::PermissionDenied,
        Some(err) if err.code() == SC_ERROR_NO_CAPTURE_SOURCE => Error::WindowClosed,
        Some(err) => Error::Platform(format!(
            "{} ({} {})",
            err.localizedDescription(),
            err.domain(),
            err.code()
        )),
        None => Error::Platform("ScreenCaptureKit returned neither a result nor an error".into()),
    }
}

pub(crate) fn to_info(w: &SCWindow, own_pid: u32) -> Option<WindowInfo> {
    unsafe {
        let app = w.owningApplication()?;
        let pid = u32::try_from(app.processID()).ok()?;
        let frame = w.frame();
        // Layer 0 = normal app windows, 3 = floating ones such as a browser's Picture in
        // Picture (spike E13; untitled ones are toolbars and strips); others are menus, the
        // Dock, overlays, etc.
        let titled = w.title().is_some_and(|t| t.length() > 0);
        if pid == own_pid
            || !(w.windowLayer() == 0 || w.windowLayer() == 3 && titled)
            || frame.size.width < 1.0
            || frame.size.height < 1.0
        {
            return None;
        }
        Some(WindowInfo {
            id: WindowId(w.windowID().into()),
            title: w.title().map(|t| t.to_string()).unwrap_or_default(),
            app_name: app.applicationName().to_string(),
            bundle_id: Some(app.bundleIdentifier().to_string()).filter(|b| !b.is_empty()),
            process_id: pid,
            bounds: to_rect(frame),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn displays_have_stable_identities() {
        let displays = super::displays().unwrap();
        assert_eq!(displays, super::displays().unwrap());
        for d in &displays {
            assert_eq!(d.uuid.len(), 36);
            assert!(d.bounds.width > 0.0 && d.bounds.height > 0.0);
        }
    }
}
