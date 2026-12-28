//! Acting on the source window through public Accessibility APIs, which apps honour in the
//! background while they ignore posted mouse events (spikes E5, E8). [`raise`] is product code
//! (jump to source, F12 Strategy D); [`run`] is the spike E8 experiment behind `pinpane debug ax`.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_core_foundation::{
    CFArray, CFBoolean, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize,
};

use crate::{Error, Rect, WindowInfo};

type AXError = i32;
/// `kAXValueCGPointType`, `kAXValueCGSizeType`.
const POINT: u32 = 1;
const SIZE: u32 = 2;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> *mut CFType;
    fn AXUIElementCopyAttributeValue(
        el: &CFType,
        attr: &CFString,
        out: *mut *mut CFType,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(el: &CFType, attr: &CFString, value: &CFType) -> AXError;
    fn AXUIElementPerformAction(el: &CFType, action: &CFString) -> AXError;
    fn AXUIElementCopyActionNames(el: &CFType, out: *mut *mut CFType) -> AXError;
    fn AXValueGetValue(value: &CFType, kind: u32, out: *mut c_void) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub enum Ax {
    /// Raise the window and make its app frontmost ("jump to source", Strategy D).
    Raise,
    /// Describe the element at a point given as fractions (0..1) of the window's size.
    Hit { fx: f64, fy: f64 },
    /// Run `AXPress` on the element at that point, or its nearest ancestor that supports it.
    Press { fx: f64, fy: f64 },
    /// Move the vertical scroll bar of the scroll area at that point down by a quarter.
    Scroll { fx: f64, fy: f64 },
}

/// Takes ownership of a +1 pointer from a Copy/Create function.
fn owned(ptr: *mut CFType) -> Option<CFRetained<CFType>> {
    NonNull::new(ptr).map(|p| unsafe { CFRetained::from_raw(p) })
}

fn attr(el: &CFType, name: &str) -> Option<CFRetained<CFType>> {
    let mut out = std::ptr::null_mut();
    let err = unsafe { AXUIElementCopyAttributeValue(el, &CFString::from_str(name), &mut out) };
    if err == 0 { owned(out) } else { None }
}

fn text(el: &CFType, name: &str) -> String {
    attr(el, name)
        .and_then(|v| v.downcast_ref::<CFString>().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn actions(el: &CFType) -> Vec<String> {
    let mut out = std::ptr::null_mut();
    if unsafe { AXUIElementCopyActionNames(el, &mut out) } != 0 {
        return vec![];
    }
    owned(out)
        .and_then(|v| v.downcast::<CFArray>().ok())
        .map(|a| {
            let a = unsafe { a.cast_unchecked::<CFString>() };
            a.iter().map(|s| s.to_string()).collect()
        })
        .unwrap_or_default()
}

fn describe(el: &CFType) -> String {
    let mut value = text(el, "AXValue");
    value.truncate(40);
    format!(
        "{} {} title={:?} desc={:?} value={:?} actions={:?}",
        text(el, "AXRole"),
        text(el, "AXSubrole"),
        text(el, "AXTitle"),
        text(el, "AXDescription"),
        value,
        actions(el)
    )
}

fn app(window: &WindowInfo) -> Result<CFRetained<CFType>, Error> {
    // Asks for the permission the first time, as `poke` does.
    if !super::input::post_access(true) {
        return Err(Error::Platform(
            "Accessibility permission missing. Enable Pinpane in System Settings → Privacy & Security → Accessibility".into(),
        ));
    }
    owned(unsafe { AXUIElementCreateApplication(window.process_id as i32) })
        .ok_or_else(|| Error::Platform("could not create the app's accessibility element".into()))
}

fn web_tree(app: &CFType) {
    // Browsers build their page's tree only for assistive apps that ask: WebKit on
    // AXEnhancedUserInterface, Chromium and Electron on AXManualAccessibility. Errors are fine:
    // most apps have neither.
    for name in ["AXEnhancedUserInterface", "AXManualAccessibility"] {
        unsafe {
            AXUIElementSetAttributeValue(app, &CFString::from_str(name), CFBoolean::new(true))
        };
    }
}

fn element_at(
    app: &CFType,
    window: &WindowInfo,
    fx: f64,
    fy: f64,
) -> Result<CFRetained<CFType>, Error> {
    let b = window.bounds;
    // Global coordinates, top-left origin: the same space as the window bounds.
    let (x, y) = (b.x + b.width * fx, b.y + b.height * fy);
    // Not AXUIElementCopyElementAtPosition: it hit-tests what is on screen, and the source is
    // usually covered or on another desktop (it returned Safari's menu bar). Walk the tree.
    let root = find_window(app, window).ok_or_else(|| no_match(app))?;
    let mut best = root.clone();
    let mut todo = vec![root];
    let mut visited = 0;
    while let Some(el) = todo.pop() {
        visited += 1;
        if visited > 20_000 {
            break; // shortcut: huge trees (long web pages) are cut off; fine for a spike
        }
        let Some(children) = attr(&el, "AXChildren").and_then(|c| c.downcast::<CFArray>().ok())
        else {
            continue;
        };
        let children = unsafe { children.cast_unchecked::<CFType>() };
        for child in children.iter() {
            if frame(&child).is_some_and(|(p, s)| {
                x >= p.x && y >= p.y && x < p.x + s.width && y < p.y + s.height
            }) {
                best = child.clone();
                todo.push(child);
            }
        }
    }
    Ok(best)
}

/// Error listing the windows the app does report, to see why none matched.
fn no_match(app: &CFType) -> Error {
    let windows = attr(app, "AXWindows")
        .and_then(|w| w.downcast::<CFArray>().ok())
        .map(|w| {
            let w = unsafe { w.cast_unchecked::<CFType>() };
            w.iter()
                .map(|w| format!("{:?} {:?}", text(&w, "AXTitle"), frame(&w)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Error::Platform(format!(
        "no accessibility window matches the window's frame; the app reports {windows:?}"
    ))
}

/// An element's position and size, in global top-left coordinates.
fn frame(el: &CFType) -> Option<(CGPoint, CGSize)> {
    let mut p = CGPoint::new(0.0, 0.0);
    let mut s = CGSize::new(0.0, 0.0);
    let ok = attr(el, "AXPosition")
        .is_some_and(|v| unsafe { AXValueGetValue(&v, POINT, (&raw mut p).cast()) })
        && attr(el, "AXSize")
            .is_some_and(|v| unsafe { AXValueGetValue(&v, SIZE, (&raw mut s).cast()) });
    ok.then_some((p, s))
}

/// The element and its ancestors, nearest first, at most `depth` of them.
fn lineage(el: CFRetained<CFType>, depth: usize) -> Vec<CFRetained<CFType>> {
    std::iter::successors(Some(el), |e| attr(e, "AXParent"))
        .take(depth)
        .collect()
}

/// The app's accessibility window whose frame matches the window's bounds.
fn find_window(app: &CFType, window: &WindowInfo) -> Option<CFRetained<CFType>> {
    // The first request to a background app often fails while it wakes up (spike E8): retry.
    (0..3).find_map(|attempt| {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        find_window_once(app, window)
    })
}

fn find_window_once(app: &CFType, window: &WindowInfo) -> Option<CFRetained<CFType>> {
    let windows = attr(app, "AXWindows")?.downcast::<CFArray>().ok()?;
    let windows = unsafe { windows.cast_unchecked::<CFType>() };
    windows.iter().find(|w| fits(w, window.bounds))
}

fn fits(w: &CFType, b: Rect) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 2.0;
    frame(w).is_some_and(|(p, s)| {
        near(p.x, b.x) && near(p.y, b.y) && near(s.width, b.width) && near(s.height, b.height)
    })
}

fn check(err: AXError, what: &str) -> Result<(), Error> {
    match err {
        0 => Ok(()),
        _ => Err(Error::Platform(format!("{what} failed (AXError {err})"))),
    }
}

/// kAXErrorInvalidUIElement: the window is gone. A hung app gives another error.
const INVALID: AXError = -25202;

/// The app's own handle to one window. It outlives moving, minimizing and becoming a background
/// tab, but not closing: the window server can't tell those apart (spike E14).
pub struct WindowHandle(CFRetained<CFType>);

impl WindowHandle {
    /// `None` without Accessibility permission (never asks), or if no single window fits. Blocks
    /// while the app hangs, so never call it on the main thread. `window` must have been drawn: a
    /// background tab has the same frame as the tab in front of it.
    pub fn find(window: &WindowInfo) -> Option<Self> {
        if !super::input::post_access(false) {
            return None;
        }
        let app = owned(unsafe { AXUIElementCreateApplication(window.process_id as i32) })?;
        let windows = attr(&app, "AXWindows")?.downcast::<CFArray>().ok()?;
        let windows = unsafe { windows.cast_unchecked::<CFType>() };
        let fitting: Vec<_> = windows
            .iter()
            .filter(|w| fits(w, window.bounds))
            .map(|w| (text(&w, "AXTitle"), w))
            .collect();
        only(fitting, &window.title).map(Self)
    }

    /// Whether the window closed; wrongly true while the screen is locked. Blocks while the app hangs.
    pub fn closed(&self) -> bool {
        let mut out = std::ptr::null_mut();
        let role = CFString::from_static_str("AXRole");
        let err = unsafe { AXUIElementCopyAttributeValue(&self.0, &role, &mut out) };
        drop(owned(out));
        err == INVALID
    }
}

/// The only candidate, or the only one with this title.
fn only<T>(mut candidates: Vec<(String, T)>, title: &str) -> Option<T> {
    if candidates.len() > 1 {
        candidates.retain(|(t, _)| t == title);
    }
    let found = candidates.pop()?;
    candidates.is_empty().then_some(found.1)
}

/// Brings `window` to the front and makes its app active, switching desktops if needed (F12).
/// Blocks until the app answers; returns a description of the raised window.
pub fn raise(window: &WindowInfo) -> Result<String, Error> {
    let app = app(window)?;
    let w = find_window(&app, window).ok_or_else(|| no_match(&app))?;
    check(
        unsafe { AXUIElementPerformAction(&w, &CFString::from_str("AXRaise")) },
        "AXRaise",
    )?;
    // Not NSRunningApplication.activate: Pinpane never becomes active itself, and macOS may refuse
    // activation requests from inactive apps. AXFrontmost worked (spike E8).
    check(
        unsafe {
            AXUIElementSetAttributeValue(
                &app,
                &CFString::from_str("AXFrontmost"),
                CFBoolean::new(true),
            )
        },
        "AXFrontmost",
    )?;
    Ok(format!("raised {}", describe(&w)))
}

/// Runs `AXPress` on the element at a point given as fractions (0..1) of the window's size, or on
/// its nearest ancestor that supports it (F12). Native apps only, as for scrolling.
pub fn press(window: &WindowInfo, fx: f64, fy: f64) -> Result<String, Error> {
    let app = app(window)?;
    let el = lineage(element_at(&app, window, fx, fy)?, 8)
        .into_iter()
        .find(|e| actions(e).iter().any(|a| a == "AXPress"))
        .ok_or_else(|| Error::Platform("nothing pressable at that point".into()))?;
    check(
        unsafe { AXUIElementPerformAction(&el, &CFString::from_str("AXPress")) },
        "AXPress",
    )?;
    Ok(format!("pressed {}", describe(&el)))
}

/// The vertical scroll bar of the scroll area under a point of a window, to scroll it from the
/// floating window (F12). Native apps only: web pages expose no scroll areas in the background.
pub struct ScrollTarget {
    bar: CFRetained<CFType>,
    /// Scroll bar value, 0 (top) to 1 (bottom), as last set.
    value: f64,
    /// Scroll bar value per point of content.
    per_point: f64,
}

impl ScrollTarget {
    /// Finds the scroll area at a point given as fractions (0..1) of the window's size.
    pub fn at(window: &WindowInfo, fx: f64, fy: f64) -> Result<Self, Error> {
        let app = app(window)?;
        let area = lineage(element_at(&app, window, fx, fy)?, 12)
            .into_iter()
            .find(|e| text(e, "AXRole") == "AXScrollArea")
            .ok_or_else(|| Error::Platform("no scroll area at that point".into()))?;
        let bar = attr(&area, "AXVerticalScrollBar")
            .ok_or_else(|| Error::Platform("the scroll area has no vertical scroll bar".into()))?;
        let value = attr(&bar, "AXValue")
            .and_then(|v| v.downcast_ref::<CFNumber>().and_then(|n| n.as_f64()))
            .ok_or_else(|| Error::Platform("the scroll bar has no numeric value".into()))?;
        // How far the content can move: its height minus the visible height.
        let visible = frame(&area).map(|(_, s)| s.height);
        let content = attr(&area, "AXContents")
            .and_then(|c| c.downcast::<CFArray>().ok())
            .and_then(|c| unsafe { c.cast_unchecked::<CFType>() }.iter().next())
            .and_then(|c| frame(&c))
            .map(|(_, s)| s.height);
        let range = match (visible, content) {
            (Some(v), Some(c)) if c > v => c - v,
            _ => return Err(Error::Platform("nothing to scroll at that point".into())),
        };
        Ok(Self {
            bar,
            value,
            per_point: 1.0 / range,
        })
    }

    /// Moves the content by `dy` points: positive shows what is above, as a scroll wheel's delta.
    pub fn scroll(&mut self, dy: f64) -> Result<(), Error> {
        let to = (self.value - dy * self.per_point).clamp(0.0, 1.0);
        if to == self.value {
            return Ok(());
        }
        check(
            unsafe {
                AXUIElementSetAttributeValue(
                    &self.bar,
                    &CFString::from_str("AXValue"),
                    &CFNumber::new_f64(to),
                )
            },
            "setting the scroll bar",
        )?;
        self.value = to;
        Ok(())
    }
}

/// Runs one experiment and returns what happened.
pub fn run(window: &WindowInfo, action: Ax) -> Result<String, Error> {
    if let Ax::Raise = action {
        return raise(window);
    }
    let app = app(window)?;
    web_tree(&app);
    match action {
        Ax::Raise => unreachable!("handled above"),
        Ax::Hit { fx, fy } => {
            let el = element_at(&app, window, fx, fy)?;
            // Its children too, with frames: shows why the walk stopped there.
            let children = attr(&el, "AXChildren")
                .and_then(|c| c.downcast::<CFArray>().ok())
                .map(|c| {
                    let c = unsafe { c.cast_unchecked::<CFType>() };
                    c.iter()
                        .map(|k| format!("  child: {} frame={:?}", text(&k, "AXRole"), frame(&k)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut lines: Vec<String> = lineage(el, 6)
                .iter()
                .enumerate()
                .map(|(i, e)| format!("{}{}", "  ".repeat(i), describe(e)))
                .collect();
            lines.extend(children);
            Ok(lines.join("\n"))
        }
        Ax::Press { fx, fy } => press(window, fx, fy),
        Ax::Scroll { fx, fy } => {
            let mut target = ScrollTarget::at(window, fx, fy)?;
            let before = target.value;
            target.scroll(-200.0)?;
            let after = attr(&target.bar, "AXValue")
                .and_then(|v| v.downcast_ref::<CFNumber>().and_then(|n| n.as_f64()));
            Ok(format!(
                "scroll bar {before:.3} → asked {:.3} (200 points down), now {after:.3?}",
                target.value
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::only;

    #[test]
    fn a_handle_is_never_a_guess() {
        let w = |titles: &[&str]| -> Vec<(String, usize)> {
            titles.iter().map(|t| t.to_string()).zip(0..).collect()
        };
        assert_eq!(only(w(&[]), "a"), None);
        // Alone in its place: titles change, so a different one is fine.
        assert_eq!(only(w(&["b"]), "a"), Some(0));
        // Two maximized windows.
        assert_eq!(only(w(&["b", "a"]), "a"), Some(1));
        assert_eq!(only(w(&["a", "a"]), "a"), None);
        assert_eq!(only(w(&["b", "c"]), "a"), None);
    }
}
