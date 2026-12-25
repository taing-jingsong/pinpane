//! Drag out a rectangle of the screen to float (F26), like ⌘⇧4 for screenshots. Esc cancels.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSCursor, NSEvent, NSFont, NSPanel, NSResponder, NSScreen,
    NSScreenSaverWindowLevel, NSTextField, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};

use crate::Rect;

/// Gets the region (points from the main display's top-left corner), or `None` if cancelled.
pub type OnSelect = Box<dyn FnOnce(Option<Rect>)>;

/// Smaller drags count as a click: cancelled.
const MIN: f64 = 10.0;
const ESCAPE: u16 = 53;

struct Selection {
    start: Cell<Option<NSPoint>>,
    /// The rectangle drawn while dragging.
    marquee: Retained<NSView>,
    on_select: RefCell<Option<OnSelect>>,
}

define_class!(
    /// Covers one screen; mouse down, drag, up selects.
    // SAFETY: NSView allows subclassing; SelectorView only overrides event handling and does not
    // implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PinpaneSelectorView"]
    #[ivars = Selection]
    struct SelectorView;

    impl SelectorView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// Every click is the selector's, also on the hint label in the middle. It fills its
        /// window, so any point asked about is inside.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            (self as *const Self).cast_mut().cast()
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::crosshairCursor());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.ivars().start.set(Some(event.locationInWindow()));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if let Some(r) = self.dragged(event) {
                let marquee = &self.ivars().marquee;
                marquee.setFrame(r);
                marquee.setHidden(false);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let r = self
                .dragged(event)
                .filter(|r| r.size.width >= MIN && r.size.height >= MIN);
            let region = r.and_then(|r| {
                let window = self.window()?;
                Some(to_global(window.convertRectToScreen(r)))
            });
            self.finish(region);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if event.keyCode() == ESCAPE {
                self.finish(None);
            }
        }
    }
);

impl SelectorView {
    /// The rectangle from mouse down to `event`, in window points.
    fn dragged(&self, event: &NSEvent) -> Option<NSRect> {
        let (a, b) = (self.ivars().start.get()?, event.locationInWindow());
        Some(NSRect::new(
            NSPoint::new(a.x.min(b.x), a.y.min(b.y)),
            NSSize::new((a.x - b.x).abs(), (a.y - b.y).abs()),
        ))
    }

    fn finish(&self, region: Option<Rect>) {
        let on_select = self.ivars().on_select.take();
        if let Some(window) = self.window() {
            window.orderOut(None);
        }
        CURRENT.with_borrow_mut(|c| c.take()); // freed after this event (or call)
        if let Some(on_select) = on_select {
            on_select(region);
        }
    }
}

/// AppKit screen points (origin at the main display's bottom left) to the top-left points that
/// `pinpane list` and ScreenCaptureKit use.
fn to_global(r: NSRect) -> Rect {
    let mtm = MainThreadMarker::new().expect("main thread");
    let main_height = NSScreen::screens(mtm)
        .firstObject()
        .map_or(0.0, |s| s.frame().size.height);
    flip(r, main_height)
}

fn flip(r: NSRect, main_height: f64) -> Rect {
    Rect {
        x: r.origin.x,
        y: main_height - (r.origin.y + r.size.height),
        width: r.size.width,
        height: r.size.height,
    }
}

thread_local! {
    /// The overlay on screen (its view), kept alive until it finishes.
    static CURRENT: RefCell<Option<Retained<SelectorView>>> = const { RefCell::new(None) };
}

define_class!(
    /// A borderless panel can't become key by default; this one must, to receive Esc.
    // SAFETY: NSPanel allows subclassing; KeyPanel only overrides `canBecomeKeyWindow`.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PinpaneSelectorPanel"]
    struct KeyPanel;

    impl KeyPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

/// Dims the screen under the pointer and lets the user drag out a rectangle. `on_select` runs on
/// the main thread when they release the mouse or press Esc. One at a time: a new call cancels
/// the overlay on screen.
pub fn select(mtm: MainThreadMarker, on_select: OnSelect) {
    cancel();
    let pointer = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let Some(screen) = screens
        .iter()
        .find(|s| {
            let f = s.frame();
            (f.origin.x..f.origin.x + f.size.width).contains(&pointer.x)
                && (f.origin.y..f.origin.y + f.size.height).contains(&pointer.y)
        })
        .or_else(|| screens.firstObject())
    else {
        on_select(None);
        return;
    };
    let frame = screen.frame();
    // Non-activating, like the floating windows: it then shows over a fullscreen app's desktop
    // too, and takes keys without bringing Pinpane forward.
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let panel: Retained<KeyPanel> = unsafe {
        msg_send![KeyPanel::alloc(mtm), initWithContentRect: frame,
            styleMask: style, backing: NSBackingStoreType::Buffered,
            defer: false]
    };
    let panel: Retained<NSPanel> = Retained::into_super(panel);
    unsafe { panel.setReleasedWhenClosed(false) }; // Rust owns it
    panel.setLevel(NSScreenSaverWindowLevel);
    panel.setOpaque(false);
    // Tinted, so it shows on dark and light screens alike.
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(0.1, 0.4, 1.0, 0.18);
    panel.setBackgroundColor(Some(&tint));
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );

    let marquee = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
    marquee.setWantsLayer(true);
    if let Some(layer) = marquee.layer() {
        let white = |a: f64| NSColor::colorWithWhite_alpha(1.0, a).CGColor();
        layer.setBorderWidth(1.0);
        layer.setBorderColor(Some(&white(0.9)));
        layer.setBackgroundColor(Some(&white(0.15)));
    }
    marquee.setHidden(true);
    let view = SelectorView::alloc(mtm).set_ivars(Selection {
        start: Cell::new(None),
        marquee: marquee.clone(),
        on_select: RefCell::new(Some(on_select)),
    });
    let size = NSRect::new(NSPoint::new(0.0, 0.0), frame.size);
    let view: Retained<SelectorView> = unsafe { msg_send![super(view), initWithFrame: size] };
    view.addSubview(&marquee);
    // The pointer stays an arrow (macOS shows cursors only for the active app): say what to do.
    let hint = NSTextField::labelWithString(
        &NSString::from_str("  Drag to float a region · Esc to cancel  "),
        mtm,
    );
    hint.setFont(Some(&NSFont::boldSystemFontOfSize(18.0)));
    hint.setTextColor(Some(&NSColor::whiteColor()));
    hint.setDrawsBackground(true);
    hint.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.0, 0.7)));
    hint.sizeToFit();
    let h = hint.frame().size;
    hint.setFrameOrigin(NSPoint::new(
        (frame.size.width - h.width) / 2.0,
        (frame.size.height - h.height) / 2.0,
    ));
    view.addSubview(&hint);
    panel.setContentView(Some(&view));

    panel.makeKeyAndOrderFront(None);
    panel.makeFirstResponder(Some(&view));
    CURRENT.with_borrow_mut(|c| *c = Some(view));
}

/// Takes the overlay away, if one is on screen, reporting `None`. Main thread.
pub fn cancel() {
    if let Some(view) = CURRENT.with_borrow(|c| c.clone()) {
        view.finish(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_to_top_left_points() {
        // A 100×50 rectangle at the very top of a 1169-point main display.
        let r = NSRect::new(NSPoint::new(20.0, 1119.0), NSSize::new(100.0, 50.0));
        let flipped = flip(r, 1169.0);
        assert_eq!((flipped.x, flipped.y), (20.0, 0.0));
        assert_eq!((flipped.width, flipped.height), (100.0, 50.0));
        // A display above the main one has negative y.
        assert_eq!(
            flip(
                NSRect::new(NSPoint::new(0.0, 1200.0), NSSize::new(10.0, 10.0)),
                1169.0
            )
            .y,
            -41.0
        );
    }
}
