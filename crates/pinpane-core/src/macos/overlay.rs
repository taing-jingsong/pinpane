//! Native floating window (plan §8.3, spikes E3 + E4).

use block2::RcBlock;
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

/// Initial width of the floating window, in points.
const INITIAL_WIDTH: f64 = 480.0;

/// Floats a live view of `id` until the floating window is closed. Must run on the main thread;
/// it runs the app's event loop and does not return normally.
pub fn float(id: WindowId) -> Result<(), Error> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("float must run on the main thread".into()))?;
    let source = super::list_windows()?
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| Error::Platform(format!("window {} not found or not on screen", id.0)))?;

    let app = NSApplication::sharedApplication(mtm);
    // Accessory: no Dock icon or menu bar, and Pinpane never becomes the active app by itself.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let (w, h) = (source.bounds.width, source.bounds.height);
    let size = NSSize::new(INITIAL_WIDTH, INITIAL_WIDTH * h / w);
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

    let _capture = capture::start(id, 30, Some(layer))?;
    panel.orderFrontRegardless();

    // Quit when the floating window closes.
    let quit = RcBlock::new(move |_| NSApplication::sharedApplication(mtm).terminate(None));
    let _observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowWillCloseNotification),
            Some(&panel),
            None,
            &quit,
        )
    };

    app.run();
    Ok(())
}
