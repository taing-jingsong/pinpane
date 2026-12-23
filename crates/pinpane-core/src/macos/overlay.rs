//! Native floating window (plan §8.3, spikes E3 + E4).

use std::sync::Arc;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSFloatingWindowLevel,
    NSPanel, NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask,
    NSWindowWillCloseNotification,
};
use objc2_foundation::{NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::kCAGravityResizeAspect;

use super::capture;
use crate::{Error, WindowId};

/// Runs on the main thread when a floating window ends: `None` when the user closed it,
/// `Some(err)` when capture stopped (e.g. `Error::WindowClosed`). In the second case the window
/// stays open until its [`Panel`] is dropped.
pub type OnClose = Arc<dyn Fn(Option<Error>) + Send + Sync>;

/// A floating window showing a live view of a source window. Closes when dropped.
pub struct Panel {
    panel: Retained<NSPanel>,
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    _capture: capture::Capture,
}

impl Drop for Panel {
    fn drop(&mut self) {
        // Remove the observer first, so closing here is not reported as a user close.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(self.observer.as_ref()) };
        self.panel.close();
    }
}

/// Floats a live view of `id`, sized to fit in `max_width`×`max_height` points, until the floating
/// window or the source window closes. Must run on the main thread; it runs the app's event loop
/// and does not return normally.
pub fn float(id: WindowId, max_width: f64, max_height: f64) -> Result<(), Error> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("float must run on the main thread".into()))?;
    let app = NSApplication::sharedApplication(mtm);
    // Accessory: no Dock icon or menu bar, and Pinpane never becomes the active app by itself.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    // Quit when the floating window closes, or when capture stops (instead of a frozen frame).
    let quit: OnClose = Arc::new(|err| {
        match err {
            None => {}
            Some(Error::WindowClosed) => eprintln!("The source window closed; closing Pinpane."),
            Some(err) => eprintln!("error: capture stopped: {err}"),
        }
        let mtm = MainThreadMarker::new().expect("OnClose runs on the main thread");
        NSApplication::sharedApplication(mtm).terminate(None);
    });
    let _panel = open_panel(id, max_width, max_height, quit)?;
    app.run();
    Ok(())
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

    let closed = RcBlock::new(move |_| on_close(None));
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowWillCloseNotification),
            Some(&panel),
            None,
            &closed,
        )
    };
    Ok(Panel {
        panel,
        observer,
        _capture: capture,
    })
}
