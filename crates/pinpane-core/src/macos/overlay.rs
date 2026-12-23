//! Native floating window (plan §8.3, spikes E3 + E4).

use std::ptr::NonNull;
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSFloatingWindowLevel, NSPanel, NSWindow, NSWindowCollectionBehavior,
    NSWindowDidMoveNotification, NSWindowSharingType, NSWindowStyleMask,
    NSWindowWillCloseNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::kCAGravityResizeAspect;

use super::capture;
use crate::{Error, Rect, WindowId, WindowInfo};

/// Runs on the main thread when a floating window ends: `None` when the user closed it,
/// `Some(err)` when capture stopped (e.g. `Error::WindowClosed`). In the second case the window
/// stays open until its [`Panel`] is dropped.
pub type OnClose = Arc<dyn Fn(Option<Error>) + Send + Sync>;

/// A floating window showing a live view of a source window. Closes when dropped.
pub struct Panel {
    /// The window shown, as it was when the panel opened.
    pub source: WindowInfo,
    panel: Retained<NSPanel>,
    observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
    capture: capture::Capture,
}

impl Drop for Panel {
    fn drop(&mut self) {
        // Remove the observers first, so closing here is not reported as a user close.
        for observer in &self.observers {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref()) };
        }
        self.panel.close();
    }
}

impl Panel {
    /// 0.0 is invisible, 1.0 opaque.
    pub fn set_opacity(&self, opacity: f64) {
        self.panel.setAlphaValue(opacity);
    }

    /// Shows only `crop` of the source window (points from its top-left corner), or all of it
    /// with `None`. The window takes the new shape and keeps its longer side.
    pub fn set_crop(&self, crop: Option<Rect>) -> Result<(), Error> {
        let (w, h) = self.capture.set_crop(crop)?;
        let now = self.panel.contentRectForFrameRect(self.panel.frame()).size;
        let side = now.width.max(now.height);
        let (fw, fh) = crate::geometry::fit(w, h, side, side);
        self.panel.setContentAspectRatio(NSSize::new(w, h));
        self.panel.setContentSize(NSSize::new(fw, fh));
        Ok(())
    }

    /// With `true`, clicks pass through to the windows behind (F09).
    pub fn set_click_through(&self, on: bool) {
        self.panel.setIgnoresMouseEvents(on);
    }
}

/// Opens a floating window showing `id`, sized to fit in `max_width`×`max_height` points.
/// Must run on the main thread of an app whose event loop runs (or will run).
pub fn open_panel(
    id: WindowId,
    max_width: f64,
    max_height: f64,
    on_close: OnClose,
) -> Result<Panel, Error> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("open_panel must run on the main thread".into()))?;
    let source = super::window_info(id)?;

    let (w, h) = (source.bounds.width, source.bounds.height);
    let (fw, fh) = crate::geometry::fit(w, h, max_width, max_height);
    let size = NSSize::new(fw, fh);
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::NonactivatingPanel;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), size),
        style,
        NSBackingStoreType::Buffered,
        false,
    );
    unsafe { panel.setReleasedWhenClosed(false) }; // Rust owns it
    panel.setTitle(&NSString::from_str(&format!(
        "{} — {}",
        source.app_name, source.title
    )));
    panel.setLevel(NSFloatingWindowLevel);
    panel.setFloatingPanel(true);
    panel.setHidesOnDeactivate(false);
    panel.setMovableByWindowBackground(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    // Keep Pinpane out of screenshots and screen sharing, including its own capture (F23).
    panel.setSharingType(NSWindowSharingType::None);
    panel.setContentAspectRatio(NSSize::new(w, h));
    panel.center();

    let view = panel
        .contentView()
        .ok_or_else(|| Error::Platform("panel has no content view".into()))?;
    view.setWantsLayer(true);
    let layer = view
        .layer()
        .ok_or_else(|| Error::Platform("content view has no layer".into()))?;
    layer.setContentsGravity(unsafe { kCAGravityResizeAspect });

    // The stream stops on a ScreenCaptureKit queue: report it on the main thread.
    let stopped = on_close.clone();
    let on_stop: capture::OnStop = Box::new(move |err| {
        let stopped = stopped.clone();
        DispatchQueue::main().exec_async(move || stopped(Some(err)));
    });
    let capture = capture::start(id, 30, Some(layer), Some(on_stop))?;
    panel.orderFrontRegardless();

    let center = NSNotificationCenter::defaultCenter();
    let closed = RcBlock::new(move |_| on_close(None));
    let moved = RcBlock::new(|n: NonNull<NSNotification>| {
        if let Some(window) = unsafe { n.as_ref() }
            .object()
            .and_then(|o| o.downcast::<NSWindow>().ok())
        {
            snap_to_edges(&window);
        }
    });
    let observers = unsafe {
        [
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowWillCloseNotification),
                Some(&panel),
                None,
                &closed,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidMoveNotification),
                Some(&panel),
                None,
                &moved,
            ),
        ]
    };
    Ok(Panel {
        source,
        panel,
        observers,
        capture,
    })
}

/// Points from a screen edge within which a dropped window moves flush to it (F15).
const SNAP_DISTANCE: f64 = 20.0;

/// Moves `window` flush to the nearby edges of its screen's usable area (no menu bar or Dock).
fn snap_to_edges(window: &NSWindow) {
    let Some(screen) = window.screen() else {
        return;
    };
    let v = screen.visibleFrame();
    let area = Rect {
        x: v.origin.x,
        y: v.origin.y,
        width: v.size.width,
        height: v.size.height,
    };
    let f = window.frame();
    let (x, y) = crate::geometry::snap(
        f.origin.x,
        f.origin.y,
        f.size.width,
        f.size.height,
        &area,
        SNAP_DISTANCE,
    );
    // Moving posts another move notification: only move when it changes something.
    if (x, y) != (f.origin.x, f.origin.y) {
        window.setFrameOrigin(NSPoint::new(x, y));
    }
}
