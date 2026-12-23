//! Native floating window (plan §8.3, spikes E3 + E4).

use std::cell::{Cell, OnceCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBeep, NSColor, NSEvent, NSEventType, NSFloatingWindowLevel, NSImage,
    NSPanel, NSResponder, NSRunningApplication, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowDidMoveNotification, NSWindowSharingType, NSWindowStyleMask,
    NSWindowWillCloseNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRect, NSSize, NSString, NSTimer,
};
use objc2_quartz_core::kCAGravityResizeAspect;

use super::capture;
use crate::{Error, Rect, WindowId, WindowInfo};

/// Runs on the main thread when a floating window ends: `None` when the user closed it,
/// `Some(err)` when capture stopped (e.g. `Error::WindowClosed`). In the second case the window
/// stays open until its [`Panel`] is dropped.
pub type OnClose = Arc<dyn Fn(Option<Error>) + Send + Sync>;

/// Runs when a window subclass below is clicked; set once, after the session exists.
type Action = OnceCell<Box<dyn Fn()>>;

struct PanelActions {
    minimize: Action,
    double_click: Action,
}

define_class!(
    /// The floating window. Its minimize button turns it into a bubble instead of a Dock tile, and
    /// a double-click on its picture jumps to the source window.
    // SAFETY: NSPanel allows subclassing; FloatingPanel only overrides `miniaturize:` and
    // `sendEvent:` (passing every event on), and does not implement Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PinpaneFloatingPanel"]
    #[ivars = PanelActions]
    struct FloatingPanel;

    impl FloatingPanel {
        #[unsafe(method(miniaturize:))]
        fn miniaturize(&self, _sender: Option<&AnyObject>) {
            if let Some(action) = self.ivars().minimize.get() {
                action();
            }
        }

        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            // Here, not in a view: the content view also drags the window (movable by background).
            // Only on the picture: a double-click on the title bar keeps its system meaning.
            let on_picture = || {
                self.contentView()
                    .is_some_and(|v| event.locationInWindow().y < v.frame().size.height)
            };
            if event.r#type() == NSEventType::LeftMouseDown
                && event.clickCount() == 2
                && on_picture()
                && let Some(action) = self.ivars().double_click.get()
            {
                action();
            }
            unsafe { msg_send![super(self), sendEvent: event] }
        }
    }
);

struct BubbleState {
    on_click: Action,
    /// Mouse and window positions when the button went down, in screen points.
    mouse_start: Cell<NSPoint>,
    window_start: Cell<NSPoint>,
    dragged: Cell<bool>,
}

define_class!(
    /// The bubble's content: click to restore, drag to move. Docks to a screen side when dropped.
    // SAFETY: NSView allows subclassing; BubbleView only overrides mouse handling and does not
    // implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PinpaneBubbleView"]
    #[ivars = BubbleState]
    struct BubbleView;

    impl BubbleView {
        /// Pinpane never takes focus, so the first click must count.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            let state = self.ivars();
            state.mouse_start.set(NSEvent::mouseLocation());
            if let Some(window) = self.window() {
                state.window_start.set(window.frame().origin);
            }
            state.dragged.set(false);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {
            let state = self.ivars();
            let (now, start) = (NSEvent::mouseLocation(), state.mouse_start.get());
            let (dx, dy) = (now.x - start.x, now.y - start.y);
            // A few points of wobble is still a click.
            if dx.abs() + dy.abs() > 3.0 {
                state.dragged.set(true);
            }
            if let (true, Some(window)) = (state.dragged.get(), self.window()) {
                let origin = state.window_start.get();
                window.setFrameOrigin(NSPoint::new(origin.x + dx, origin.y + dy));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            let state = self.ivars();
            if state.dragged.get() {
                if let Some(window) = self.window() {
                    dock(&window);
                }
            } else if let Some(action) = state.on_click.get() {
                action();
            }
        }
    }
);

/// Bubble size, in points.
const BUBBLE: f64 = 56.0;

/// What the window callbacks need; they hold it weakly, so dropping the [`Panel`] frees it.
struct Inner {
    panel: Retained<FloatingPanel>,
    bubble: Retained<NSPanel>,
    capture: capture::Capture,
    bubbled: Cell<bool>,
    on_close: OnClose,
}

impl Inner {
    fn set_bubble(&self, on: bool) -> Result<(), Error> {
        if on == self.bubbled.get() {
            return Ok(());
        }
        if on {
            // Nothing to show while it's a bubble: stop capturing (plan §15).
            self.capture.pause()?;
            // Start near the floating window's top-right corner, then dock to that side.
            let f = self.panel.frame();
            self.bubble.setFrameOrigin(NSPoint::new(
                f.origin.x + f.size.width - BUBBLE,
                f.origin.y + f.size.height - BUBBLE,
            ));
            self.panel.orderOut(None);
            self.bubble.orderFrontRegardless();
            dock(&self.bubble);
        } else if self.capture.resume().is_err() {
            // The source window is gone (ScreenCaptureKit only says "start failed"): end the
            // session, as a capture that stops by itself does.
            (self.on_close)(Some(Error::WindowClosed));
            return Err(Error::WindowClosed);
        } else {
            self.bubble.orderOut(None);
            // The panel kept its frame, so it comes back where it was, at the same size.
            self.panel.orderFrontRegardless();
        }
        self.bubbled.set(on);
        Ok(())
    }

    /// For the window callbacks, which have no one to report an error to.
    fn toggle(weak: &Weak<Inner>, on: bool) {
        if let Some(inner) = weak.upgrade()
            && let Err(err) = inner.set_bubble(on)
            && !matches!(err, Error::WindowClosed)
        {
            (inner.on_close)(Some(err));
        }
    }
}

/// A floating window showing a live view of a source window. Closes when dropped.
pub struct Panel {
    /// The window shown, as it was when the panel opened.
    pub source: WindowInfo,
    inner: Rc<Inner>,
    observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
    /// Checks that the source window still exists.
    watchdog: Retained<NSTimer>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.watchdog.invalidate();
        // Remove the observers first, so closing here is not reported as a user close.
        for observer in &self.observers {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref()) };
        }
        self.inner.panel.close();
        self.inner.bubble.close();
    }
}

impl Panel {
    /// Shrinks the floating window to a bubble showing the app's icon, or restores it (F14).
    /// Capture pauses while it's a bubble.
    pub fn set_bubble(&self, on: bool) -> Result<(), Error> {
        self.inner.set_bubble(on)
    }

    pub fn is_bubble(&self) -> bool {
        self.inner.bubbled.get()
    }

    /// 0.0 is invisible, 1.0 opaque.
    pub fn set_opacity(&self, opacity: f64) {
        self.inner.panel.setAlphaValue(opacity);
    }

    /// Shows only `crop` of the source window (points from its top-left corner), or all of it
    /// with `None`. The window takes the new shape and keeps its longer side.
    pub fn set_crop(&self, crop: Option<Rect>) -> Result<(), Error> {
        let (w, h) = self.inner.capture.set_crop(crop)?;
        let panel = &self.inner.panel;
        let now = panel.contentRectForFrameRect(panel.frame()).size;
        let side = now.width.max(now.height);
        let (fw, fh) = crate::geometry::fit(w, h, side, side);
        panel.setContentAspectRatio(NSSize::new(w, h));
        panel.setContentSize(NSSize::new(fw, fh));
        Ok(())
    }

    /// With `true`, clicks pass through to the windows behind (F09).
    pub fn set_click_through(&self, on: bool) {
        self.inner.panel.setIgnoresMouseEvents(on);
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
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::NonactivatingPanel;
    let panel = FloatingPanel::alloc(mtm).set_ivars(PanelActions {
        minimize: OnceCell::new(),
        double_click: OnceCell::new(),
    });
    let panel: Retained<FloatingPanel> = unsafe {
        msg_send![super(panel), initWithContentRect: NSRect::new(NSPoint::new(0.0, 0.0), size),
            styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
    };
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
    let (bubble, bubble_view) = make_bubble(mtm, source.process_id as i32);

    let center = NSNotificationCenter::defaultCenter();
    let closed = {
        let on_close = on_close.clone();
        RcBlock::new(move |_| on_close(None))
    };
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
    // ScreenCaptureKit keeps capturing a closed window while its app runs, and capture is paused
    // in a bubble: check for the window once a second instead.
    let gone = {
        let on_close = on_close.clone();
        RcBlock::new(move |timer: NonNull<NSTimer>| {
            if !super::window_exists(id) {
                unsafe { timer.as_ref() }.invalidate();
                on_close(Some(Error::WindowClosed));
            }
        })
    };
    let watchdog =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &gone) };
    let inner = Rc::new(Inner {
        panel,
        bubble,
        capture,
        bubbled: Cell::new(false),
        on_close,
    });
    let weak = Rc::downgrade(&inner);
    let _ = inner
        .panel
        .ivars()
        .minimize
        .set(Box::new(move || Inner::toggle(&weak, true)));
    let _ = inner.panel.ivars().double_click.set(Box::new(move || {
        // Look the window up again: it may have moved since the panel opened.
        // shortcut: blocks the main thread until the app answers (AX timeout ~6 s if it hangs);
        // move to a background queue if a hung source app ever freezes Pinpane.
        if super::window_info(id)
            .and_then(|w| super::ax::raise(&w))
            .is_err()
        {
            NSBeep();
        }
    }));
    let weak = Rc::downgrade(&inner);
    let _ = bubble_view
        .ivars()
        .on_click
        .set(Box::new(move || Inner::toggle(&weak, false)));
    Ok(Panel {
        source,
        inner,
        observers,
        watchdog,
    })
}

/// A hidden round window showing the icon of the app with `pid` (a generic icon if it has none).
fn make_bubble(mtm: MainThreadMarker, pid: i32) -> (Retained<NSPanel>, Retained<BubbleView>) {
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(BUBBLE, BUBBLE));
    let bubble = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    unsafe { bubble.setReleasedWhenClosed(false) }; // Rust owns it
    bubble.setLevel(NSFloatingWindowLevel);
    bubble.setFloatingPanel(true);
    bubble.setHidesOnDeactivate(false);
    bubble.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    bubble.setSharingType(NSWindowSharingType::None);
    bubble.setOpaque(false);
    bubble.setBackgroundColor(Some(&NSColor::clearColor()));
    bubble.setHasShadow(true);

    let view = BubbleView::alloc(mtm).set_ivars(BubbleState {
        on_click: OnceCell::new(),
        mouse_start: Cell::new(NSPoint::new(0.0, 0.0)),
        window_start: Cell::new(NSPoint::new(0.0, 0.0)),
        dragged: Cell::new(false),
    });
    let view: Retained<BubbleView> = unsafe { msg_send![super(view), initWithFrame: rect] };
    view.setWantsLayer(true);
    let icon = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.icon())
        .or_else(|| NSImage::imageNamed(&NSString::from_str("NSApplicationIcon")));
    if let (Some(layer), Some(icon)) = (view.layer(), icon) {
        layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
        let contents: &AnyObject = &icon;
        unsafe { layer.setContents(Some(contents)) };
    }
    bubble.setContentView(Some(&view));
    (bubble, view)
}

/// Moves `window` flush to the nearer side of its screen's usable area.
fn dock(window: &NSWindow) {
    let Some(area) = usable_area(window) else {
        return;
    };
    let f = window.frame();
    let (x, y) =
        crate::geometry::dock_to_side(f.origin.x, f.origin.y, f.size.width, f.size.height, &area);
    window.setFrameOrigin(NSPoint::new(x, y));
}

/// The window's screen without the menu bar and Dock.
fn usable_area(window: &NSWindow) -> Option<Rect> {
    let v = window.screen()?.visibleFrame();
    Some(Rect {
        x: v.origin.x,
        y: v.origin.y,
        width: v.size.width,
        height: v.size.height,
    })
}

/// Points from a screen edge within which a dropped window moves flush to it (F15).
const SNAP_DISTANCE: f64 = 20.0;

/// Moves `window` flush to the nearby edges of its screen's usable area (no menu bar or Dock).
fn snap_to_edges(window: &NSWindow) {
    let Some(area) = usable_area(window) else {
        return;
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
