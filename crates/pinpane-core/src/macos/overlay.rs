//! Native floating window (plan §8.3, spikes E3 + E4).

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSBeep, NSColor, NSEvent, NSEventModifierFlags,
    NSEventType, NSFloatingWindowLevel, NSFont, NSImage, NSImageView, NSPanel, NSResponder,
    NSRunningApplication, NSScreen, NSTextField, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowDidMoveNotification, NSWindowSharingType, NSWindowStyleMask,
    NSWindowWillCloseNotification, NSWorkspace,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRect, NSSize, NSString, NSTimer,
};
use objc2_quartz_core::kCAGravityResizeAspect;

use super::{ax, capture};
use crate::{Display, Error, Rect, WindowId, WindowInfo};

/// Runs on the main thread when a floating window ends: `None` when the user closed it, else what
/// ended it, for the log (no window titles). In the second case the window stays open until its
/// [`Panel`] is dropped.
pub type OnClose = Arc<dyn Fn(Option<String>) + Send + Sync>;

/// Runs when a window subclass below is clicked; set once, after the session exists.
type Action = OnceCell<Box<dyn Fn()>>;
type EventAction = OnceCell<Box<dyn Fn(&NSEvent)>>;
type MediaAction = Box<dyn Fn(MediaButton)>;

struct PanelActions {
    minimize: Action,
    double_click: Action,
    command_click: EventAction,
    scroll: EventAction,
    /// Media bar buttons (`Panel::set_media`), and the bar, to hit-test clicks.
    media: OnceCell<(MediaAction, Retained<NSView>)>,
    /// Makes the right-click menu (`Panel::set_context_menu`).
    context_menu: OnceCell<Box<dyn Fn() -> Vec<super::menubar::Entry>>>,
}

/// A button of the media bar, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaButton {
    Back,
    PlayPause,
    Forward,
    Mute,
}
const MEDIA_BUTTONS: [MediaButton; 4] = [
    MediaButton::Back,
    MediaButton::PlayPause,
    MediaButton::Forward,
    MediaButton::Mute,
];
/// Media bar height and button width, in points.
const BAR: f64 = 32.0;
const BUTTON: f64 = 32.0;
/// How long the media bar stays after the pointer leaves.
const BAR_LINGER: Duration = Duration::from_secs(2);

/// SF Symbol image, or `None` on a system without it.
fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(name)),
    )
}

define_class!(
    /// The floating window. Its minimize button turns it into a bubble instead of a Dock tile, and
    /// a double-click on its picture jumps to the source window. A ⌘-click presses the button
    /// under it in the source.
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
            let actions = self.ivars();
            // Media bar buttons come first: a click there must not drag, jump or press.
            if event.r#type() == NSEventType::LeftMouseDown
                && let Some((action, bar)) = actions.media.get()
                && !bar.isHidden()
            {
                let p = event.locationInWindow();
                if p.y < BAR && p.x < BUTTON * MEDIA_BUTTONS.len() as f64 {
                    action(MEDIA_BUTTONS[(p.x / BUTTON) as usize]);
                    return;
                }
            }
            let control_click = event.r#type() == NSEventType::LeftMouseDown
                && event.modifierFlags().contains(NSEventModifierFlags::Control);
            if (event.r#type() == NSEventType::RightMouseDown || control_click)
                && on_picture()
                && let (Some(build), Some(view)) = (actions.context_menu.get(), self.contentView())
            {
                super::menubar::pop_up(build(), event, &view);
                return;
            }
            match event.r#type() {
                NSEventType::LeftMouseDown
                    if event.modifierFlags().contains(NSEventModifierFlags::Command)
                        && on_picture() =>
                {
                    if let Some(action) = actions.command_click.get() {
                        action(event);
                    }
                    return; // not passed on: the window must not start a drag
                }
                NSEventType::LeftMouseDown if event.clickCount() == 2 && on_picture() => {
                    if let Some(action) = actions.double_click.get() {
                        action();
                    }
                }
                NSEventType::ScrollWheel if on_picture() => {
                    if let Some(action) = actions.scroll.get() {
                        action(event);
                    }
                }
                _ => {}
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

/// Points per line, for mouse wheels that report lines instead of points.
const LINE: f64 = 10.0;
/// Scroll events closer together than this belong to one gesture, which reuses its target.
const GESTURE: Duration = Duration::from_millis(300);

/// Work for a panel's Accessibility thread, which scrolls and presses in the source: an app on another
/// desktop answers slowly (macOS throttles it), and waiting would freeze the floating window.
enum AxMsg {
    /// A new gesture at (u, v), fractions of the picture from its top-left corner.
    Start {
        u: f64,
        v: f64,
        crop: Option<Rect>,
        view_width: f64,
    },
    /// Points of picture to scroll, as a scroll wheel's delta.
    Delta(f64),
    /// Press the button at (u, v) of the picture.
    Press { u: f64, v: f64, crop: Option<Rect> },
    /// Get the source window's handle; if no frames arrive, see whether the window closed.
    Check { quiet: bool },
}

/// The source window now, the point at (u, v) of the picture as fractions of the window's size,
/// and the part of the window the picture shows.
fn source_point(
    source: &WindowInfo,
    u: f64,
    v: f64,
    crop: Option<Rect>,
) -> Result<(WindowInfo, f64, f64, Rect), Error> {
    let w = super::refreshed(source)?;
    let b = w.bounds;
    let c = crop.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: b.width,
        height: b.height,
    });
    let (fx, fy) = (
        (c.x + u * c.width) / b.width,
        (c.y + v * c.height) / b.height,
    );
    Ok((w, fx, fy, c))
}

/// Finds the scroll area under (u, v) of the picture, with source points per picture point.
fn scroll_target(
    source: &WindowInfo,
    u: f64,
    v: f64,
    crop: Option<Rect>,
    view_width: f64,
) -> Option<(ax::ScrollTarget, f64)> {
    let (w, fx, fy, c) = source_point(source, u, v, crop).ok()?;
    let target = ax::ScrollTarget::at(&w, fx, fy).ok()?;
    Some((target, c.width / view_width))
}

/// Starts the thread for Accessibility calls, which block while the app hangs; it ends when the
/// sender is dropped. Keeps `closed` up to date.
fn ax_thread(source: WindowInfo, closed: Arc<AtomicBool>) -> mpsc::Sender<AxMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut target: Option<(ax::ScrollTarget, f64)> = None;
        let mut handle: Option<ax::WindowHandle> = None;
        let apply = |target: &mut Option<(ax::ScrollTarget, f64)>, dy: f64| {
            if let Some((t, scale)) = target
                && dy != 0.0
            {
                let _ = t.scroll(dy * *scale);
            }
        };
        while let Ok(first) = rx.recv() {
            // Everything that piled up while the app was slow becomes one call.
            let mut dy = 0.0;
            let mut check = None;
            for msg in std::iter::once(first).chain(rx.try_iter()) {
                match msg {
                    AxMsg::Start {
                        u,
                        v,
                        crop,
                        view_width,
                    } => {
                        apply(&mut target, std::mem::take(&mut dy));
                        target = scroll_target(&source, u, v, crop, view_width);
                    }
                    AxMsg::Delta(d) => dy += d,
                    AxMsg::Check { quiet } => check = Some(quiet),
                    AxMsg::Press { u, v, crop } => {
                        let pressed = source_point(&source, u, v, crop)
                            .and_then(|(w, fx, fy, _)| ax::press(&w, fx, fy));
                        if pressed.is_err() {
                            // A closure, not `NSBeep` itself: an extern "C-unwind" fn is not FnOnce.
                            #[allow(clippy::redundant_closure)]
                            DispatchQueue::main().exec_async(|| NSBeep());
                        }
                    }
                }
            }
            apply(&mut target, dy);
            if let Some(quiet) = check {
                if handle.is_none() {
                    handle = super::refreshed(&source)
                        .ok()
                        .and_then(|w| ax::WindowHandle::find(&w));
                }
                let gone = quiet && handle.as_ref().is_some_and(|h| h.closed());
                closed.store(gone, Ordering::Relaxed);
            }
        }
    });
    tx
}

/// Whether the screen is locked, or its display off.
fn screen_locked() -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == "com.apple.loginwindow")
}

/// Bubble size, in points.
const BUBBLE: f64 = 56.0;

/// What the window callbacks need; they hold it weakly, so dropping the [`Panel`] frees it.
struct Inner {
    panel: Retained<FloatingPanel>,
    bubble: Retained<NSPanel>,
    capture: capture::Capture,
    bubbled: Cell<bool>,
    on_close: OnClose,
    crop: Cell<Option<Rect>>,
    /// The source window's size the whole-window capture was set up for, in points.
    size: Cell<(f64, f64)>,
    /// When the last scroll event came, to tell gestures apart.
    last_scroll: Cell<Option<Instant>>,
    ax_worker: mpsc::Sender<AxMsg>,
    /// Set by the Accessibility thread.
    source_closed: Arc<AtomicBool>,
    source: WindowInfo,
    /// Capture callbacks counted at the last watchdog check.
    callbacks: Cell<u64>,
    /// Watchdog checks in a row that found the source gone.
    gone: Cell<u8>,
    media: OnceCell<MediaBar>,
    /// Text covering the picture (`Panel::set_notice`), made on first use.
    notice: OnceCell<(Retained<NSView>, Retained<NSTextField>)>,
    /// The opacity the user chose; the window shows less while faded (F25).
    opacity: Cell<f64>,
    /// Fades the window while the pointer is over it (`Panel::set_fade`).
    fade: RefCell<Option<Retained<NSTimer>>>,
    /// Shows a screen region, not a window: no source window to check or follow.
    region: bool,
}

/// Opacity of a window faded on hover (F25).
const FADED: f64 = 0.15;

impl Inner {
    fn pointer_inside(&self) -> bool {
        let (p, f) = (NSEvent::mouseLocation(), self.panel.frame());
        self.panel.isVisible()
            && (f.origin.x..f.origin.x + f.size.width).contains(&p.x)
            && (f.origin.y..f.origin.y + f.size.height).contains(&p.y)
    }
}

/// Play/pause, seek and mute over a video, shown while the pointer is over the window.
struct MediaBar {
    play: Retained<NSImageView>,
    mute: Retained<NSImageView>,
    time: Retained<NSTextField>,
    /// Shows and hides the bar.
    hover: Retained<NSTimer>,
}

impl Inner {
    /// See `Panel::set_crop`.
    fn set_crop(&self, crop: Option<Rect>) -> Result<(), Error> {
        if self.region {
            return Err(Error::Platform(
                "a screen region can't be cropped: float a smaller region instead".into(),
            ));
        }
        let (w, h) = self.capture.set_crop(crop)?;
        self.crop.set(crop);
        if crop.is_none() {
            self.size.set((w, h));
        }
        let panel = &self.panel;
        let now = panel.contentRectForFrameRect(panel.frame()).size;
        let side = now.width.max(now.height);
        let (fw, fh) = crate::geometry::fit(w, h, side, side);
        panel.setContentAspectRatio(NSSize::new(w, h));
        panel.setContentSize(NSSize::new(fw, fh));
        Ok(())
    }

    /// Whole-window capture: when the source changes size (resized, fullscreen), capture it at
    /// its new size and take its shape (spike E2).
    fn follow_size(&self) {
        if self.region || self.bubbled.get() || self.crop.get().is_some() {
            return;
        }
        let Ok(Some(b)) = super::window_bounds(self.source.id) else {
            return;
        };
        let (w, h) = self.size.get();
        if (b.width - w).abs() > 1.0 || (b.height - h).abs() > 1.0 {
            let _ = self.set_crop(None); // retried next second if it fails
        }
    }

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
        } else if let Err(err) = self.capture.resume() {
            // The source window is gone (ScreenCaptureKit only says "start failed"): end the
            // session, as a capture that stops by itself does.
            (self.on_close)(Some(format!("bubble could not resume: {err}")));
            return Err(Error::WindowClosed);
        } else {
            self.bubble.orderOut(None);
            // The panel kept its frame, so it comes back where it was, at the same size.
            self.panel.orderFrontRegardless();
        }
        self.bubbled.set(on);
        Ok(())
    }

    /// Whether the source window closed while its app runs, and how that shows: ScreenCaptureKit
    /// doesn't say so. Checked once a second.
    fn source_gone(&self) -> Option<&'static str> {
        if self.region {
            return None;
        }
        // A live window delivers ~30 callbacks a second even when idle or on another desktop;
        // closed and minimized windows deliver none, and a bubble's capture is paused.
        let calls = self.capture.stats.callbacks.load(Ordering::Relaxed);
        let quiet = calls == self.callbacks.replace(calls) || self.bubbled.get();
        // Locked or display off: no frames, and macOS calls every app's windows invalid (spike E14).
        if quiet && screen_locked() {
            self.source_closed.store(false, Ordering::Relaxed);
            return None;
        }
        // Never drew (a background tab): the handle could be the front tab's.
        if self.capture.stats.frames.load(Ordering::Relaxed) > 0 {
            let _ = self.ax_worker.send(AxMsg::Check { quiet });
        }
        if !quiet {
            return None;
        }
        if self.source_closed.load(Ordering::Relaxed) {
            return Some("its app closed the window");
        }
        matches!(super::window_bounds(self.source.id), Ok(None))
            .then_some("macOS no longer lists the window")
    }

    /// Scrolls the source's scroll area under the pointer (F12, native apps only).
    fn scroll(&self, event: &NSEvent) {
        let Some(view) = self.panel.contentView() else {
            return;
        };
        let size = view.frame().size;
        let mut dy = event.scrollingDeltaY();
        if !event.hasPreciseScrollingDeltas() {
            dy *= LINE;
        }
        let now = Instant::now();
        // Looking up the scroll area costs many Accessibility calls: once per gesture.
        if !matches!(self.last_scroll.replace(Some(now)), Some(last) if now - last < GESTURE) {
            let p = event.locationInWindow();
            let _ = self.ax_worker.send(AxMsg::Start {
                // AppKit's y axis points up.
                u: p.x / size.width,
                v: 1.0 - p.y / size.height,
                crop: self.crop.get(),
                view_width: size.width,
            });
        }
        let _ = self.ax_worker.send(AxMsg::Delta(dy));
    }

    /// Presses the source's button under a ⌘-click (F12, native apps only); beeps if none.
    fn press(&self, event: &NSEvent) {
        let Some(view) = self.panel.contentView() else {
            return;
        };
        let (size, p) = (view.frame().size, event.locationInWindow());
        let _ = self.ax_worker.send(AxMsg::Press {
            u: p.x / size.width,
            v: 1.0 - p.y / size.height,
            crop: self.crop.get(),
        });
    }

    /// For the window callbacks, which have no one to report an error to.
    fn toggle(weak: &Weak<Inner>, on: bool) {
        if let Some(inner) = weak.upgrade()
            && let Err(err) = inner.set_bubble(on)
            && !matches!(err, Error::WindowClosed)
        {
            (inner.on_close)(Some(format!("bubble failed: {err}")));
        }
    }
}

/// A floating window showing a live view of a source window. Closes when dropped.
pub struct Panel {
    /// The window shown, as it was when the panel opened.
    pub source: WindowInfo,
    /// For a region (F26): the display it is on, as it was when the panel opened. The capture stays
    /// with that display if it moves.
    pub display: Option<Display>,
    inner: Rc<Inner>,
    observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
    /// Checks that the source window still exists.
    watchdog: Retained<NSTimer>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.watchdog.invalidate();
        if let Some(bar) = self.inner.media.get() {
            bar.hover.invalidate();
        }
        self.set_fade(false);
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
        self.inner.opacity.set(opacity);
        self.inner.panel.setAlphaValue(opacity);
    }

    /// With `true`, the window turns almost transparent while the pointer is over it, to show
    /// what's behind (F25). Not on video windows: their media bar needs the pointer.
    pub fn set_fade(&self, on: bool) {
        if let Some(timer) = self.inner.fade.take() {
            timer.invalidate();
            self.inner.panel.setAlphaValue(self.inner.opacity.get());
        }
        if !on || self.has_media() {
            return;
        }
        let weak = Rc::downgrade(&self.inner);
        let check = RcBlock::new(move |_: NonNull<NSTimer>| {
            let Some(inner) = weak.upgrade() else { return };
            let opacity = inner.opacity.get();
            let alpha = if inner.pointer_inside() {
                FADED.min(opacity)
            } else {
                opacity
            };
            if inner.panel.alphaValue() != alpha {
                inner.panel.setAlphaValue(alpha);
            }
        });
        // Polled like the media bar: a panel that never becomes key gets no tracking events.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.15, true, &check) };
        self.inner.fade.replace(Some(timer));
    }

    pub fn is_fade(&self) -> bool {
        self.inner.fade.borrow().is_some()
    }

    /// Shows only `crop` of the source window (points from its top-left corner), or all of it
    /// with `None`. The window takes the new shape and keeps its longer side.
    pub fn set_crop(&self, crop: Option<Rect>) -> Result<(), Error> {
        self.inner.set_crop(crop)
    }

    /// Right-click (or ⌃-click) on the picture shows the menu `build` makes then (F20).
    pub fn set_context_menu(&self, build: Box<dyn Fn() -> Vec<super::menubar::Entry>>) {
        let _ = self.inner.panel.ivars().context_menu.set(build);
    }

    /// Adds a media bar along the bottom, shown while the pointer is over the window.
    /// `on_button` runs on the main thread when a button is clicked. Once per panel.
    pub fn set_media(&self, on_button: Box<dyn Fn(MediaButton)>) -> Result<(), Error> {
        self.set_fade(false); // the bar needs the pointer: a config default doesn't apply
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| Error::Platform("set_media must run on the main thread".into()))?;
        let panel = &self.inner.panel;
        let view = panel
            .contentView()
            .ok_or_else(|| Error::Platform("panel has no content view".into()))?;
        let width = view.frame().size.width;
        let bar = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, BAR)),
        );
        bar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        bar.setWantsLayer(true);
        if let Some(layer) = bar.layer() {
            layer.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.0, 0.55).CGColor()));
        }
        let mut icons = vec![];
        for (i, name) in [
            "gobackward.10",
            "play.fill",
            "goforward.10",
            "speaker.wave.2.fill",
        ]
        .into_iter()
        .enumerate()
        {
            let icon = NSImageView::new(mtm);
            icon.setImage(symbol(name).as_deref());
            icon.setContentTintColor(Some(&NSColor::whiteColor()));
            icon.setFrame(NSRect::new(
                NSPoint::new(i as f64 * BUTTON + 6.0, 6.0),
                NSSize::new(BUTTON - 12.0, BAR - 12.0),
            ));
            bar.addSubview(&icon);
            icons.push(icon);
        }
        let left = BUTTON * MEDIA_BUTTONS.len() as f64 + 4.0;
        let time = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        time.setTextColor(Some(&NSColor::whiteColor()));
        time.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        time.setFrame(NSRect::new(
            NSPoint::new(left, 8.0),
            NSSize::new((width - left - 6.0).max(0.0), 16.0),
        ));
        time.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        bar.addSubview(&time);
        bar.setHidden(true);
        view.addSubview(&bar);

        // shortcut: polls the pointer 7 times a second instead of a tracking area (simple and
        // works for a panel that is never key); switch if it ever shows up in CPU use.
        let (weak, shown) = (Rc::downgrade(&self.inner), Cell::new(None::<Instant>));
        let watch = bar.clone();
        let check = RcBlock::new(move |_: NonNull<NSTimer>| {
            let Some(inner) = weak.upgrade() else { return };
            if inner.pointer_inside() {
                shown.set(Some(Instant::now()));
            }
            watch.setHidden(!shown.get().is_some_and(|t| t.elapsed() < BAR_LINGER));
        });
        let hover =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.15, true, &check) };
        let Ok([_, play, _, mute]) = <[_; 4]>::try_from(icons) else {
            unreachable!("one icon per button")
        };
        let _ = panel.ivars().media.set((on_button, bar));
        let bar = MediaBar {
            play,
            mute,
            time,
            hover,
        };
        if let Err(bar) = self.inner.media.set(bar) {
            bar.hover.invalidate();
            return Err(Error::Platform("the media bar is already set".into()));
        }
        Ok(())
    }

    /// Acts as if `button` of the media bar was clicked. `false` without a bar.
    pub fn press_media(&self, button: MediaButton) -> bool {
        let action = self.inner.panel.ivars().media.get();
        action.inspect(|(action, _)| action(button)).is_some()
    }

    /// Covers the picture with `text` on a dark background, or uncovers it with `None`.
    pub fn set_notice(&self, text: Option<&str>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(view) = self.inner.panel.contentView() else {
            return;
        };
        let (cover, label) = self.inner.notice.get_or_init(|| {
            let cover = NSView::initWithFrame(NSView::alloc(mtm), view.bounds());
            cover.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            cover.setWantsLayer(true);
            if let Some(layer) = cover.layer() {
                layer.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.1, 0.92).CGColor()));
            }
            let label = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
            label.setTextColor(Some(&NSColor::whiteColor()));
            label.setAlignment(objc2_app_kit::NSTextAlignment::Center);
            let b = cover.bounds();
            label.setFrame(NSRect::new(
                NSPoint::new(12.0, b.size.height / 2.0 - 24.0),
                NSSize::new((b.size.width - 24.0).max(0.0), 48.0),
            ));
            label.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewMinYMargin
                    | NSAutoresizingMaskOptions::ViewMaxYMargin,
            );
            cover.addSubview(&label);
            view.addSubview(&cover);
            (cover, label)
        });
        if let Some(text) = text {
            label.setStringValue(&NSString::from_str(text));
        }
        cover.setHidden(text.is_none());
    }

    /// Updates the media bar's icons and time text; does nothing without a bar.
    pub fn set_media_state(&self, paused: bool, muted: bool, time: &str) {
        if let Some(bar) = self.inner.media.get() {
            bar.play
                .setImage(symbol(if paused { "play.fill" } else { "pause.fill" }).as_deref());
            let speaker = if muted {
                "speaker.slash.fill"
            } else {
                "speaker.wave.2.fill"
            };
            bar.mute.setImage(symbol(speaker).as_deref());
            bar.time.setStringValue(&NSString::from_str(time));
        }
    }

    pub fn opacity(&self) -> f64 {
        self.inner.opacity.get()
    }

    pub fn crop(&self) -> Option<Rect> {
        self.inner.crop.get()
    }

    /// The screen region shown, for a region window (F26).
    pub fn region(&self) -> Option<Rect> {
        self.inner.region.then_some(self.source.bounds)
    }

    /// The window's frame in screen points (AppKit's: origin at the bottom left).
    pub fn frame(&self) -> Rect {
        let f = self.inner.panel.frame();
        Rect {
            x: f.origin.x,
            y: f.origin.y,
            width: f.size.width,
            height: f.size.height,
        }
    }

    /// Moves and sizes the window (session restore, F19).
    /// Skipped when `r` is on no screen (a display since unplugged): the window stays reachable.
    pub fn set_frame(&self, r: Rect) {
        let mtm = MainThreadMarker::from(&*self.inner.panel);
        let on_screen = NSScreen::screens(mtm).iter().any(|s| {
            let f = s.frame();
            r.x < f.origin.x + f.size.width
                && r.x + r.width > f.origin.x
                && r.y < f.origin.y + f.size.height
                && r.y + r.height > f.origin.y
        });
        if on_screen {
            let frame = NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.width, r.height));
            self.inner.panel.setFrame_display(frame, true);
        }
    }

    pub fn is_click_through(&self) -> bool {
        self.inner.panel.ignoresMouseEvents()
    }

    /// Opened with a media bar (`set_media`).
    pub fn has_media(&self) -> bool {
        self.inner.media.get().is_some()
    }

    /// With `true`, clicks pass through to the windows behind (F09).
    pub fn set_click_through(&self, on: bool) {
        self.inner.panel.setIgnoresMouseEvents(on);
    }
}

/// What a floating window shows.
pub enum Source<'a> {
    Window(WindowId),
    /// Chosen in the system picker: shown without Screen Recording permission.
    Picked(&'a super::picker::Picked),
    /// A rectangle of the screen (F26), in points from the main display's top-left corner.
    Region(Rect),
}

/// Stands in for the source window of a region: ID 0, no app.
fn region_info(r: Rect) -> WindowInfo {
    WindowInfo {
        id: WindowId(0),
        title: format!("{:.0}×{:.0} at {:.0},{:.0}", r.width, r.height, r.x, r.y),
        app_name: "Screen region".into(),
        bundle_id: None,
        process_id: 0,
        bounds: r,
    }
}

/// Opens a floating window showing `what`, sized to fit in `max_width`×`max_height` points.
/// Must run on the main thread of an app whose event loop runs (or will run).
pub fn open_panel(
    what: Source,
    max_width: f64,
    max_height: f64,
    on_close: OnClose,
) -> Result<Panel, Error> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| Error::Platform("open_panel must run on the main thread".into()))?;
    let source = match &what {
        Source::Window(id) => super::window_info(*id)?,
        Source::Picked(p) => p.info.clone(),
        Source::Region(r) => region_info(*r),
    };
    let region = matches!(what, Source::Region(_));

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
        command_click: OnceCell::new(),
        scroll: OnceCell::new(),
        media: OnceCell::new(),
        context_menu: OnceCell::new(),
    });
    let panel: Retained<FloatingPanel> = unsafe {
        msg_send![super(panel), initWithContentRect: NSRect::new(NSPoint::new(0.0, 0.0), size),
            styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
    };
    unsafe { panel.setReleasedWhenClosed(false) }; // Rust owns it
    // Without Screen Recording permission macOS hides titles.
    panel.setTitle(&NSString::from_str(&match source.title.as_str() {
        "" => source.app_name.clone(),
        title => format!("{} — {title}", source.app_name),
    }));
    panel.setLevel(NSFloatingWindowLevel);
    panel.setFloatingPanel(true);
    panel.setHidesOnDeactivate(false);
    panel.setMovableByWindowBackground(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    // Keep Pinpane out of screenshots and screen sharing, including its own capture (F23).
    panel.setSharingType(sharing());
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
        let why = format!("stream stopped: {} {}", err.domain(), err.code());
        DispatchQueue::main().exec_async(move || stopped(Some(why)));
    });
    let (capture, display) = match what {
        Source::Window(id) => (capture::start(id, 30, Some(layer), Some(on_stop))?, None),
        Source::Picked(p) => (
            capture::start_picked(p, 30, Some(layer), Some(on_stop))?,
            None,
        ),
        Source::Region(r) => capture::start_region(r, 30, Some(layer), Some(on_stop))?,
    };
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
    let source_closed = Arc::new(AtomicBool::new(false));
    let inner = Rc::new(Inner {
        panel,
        bubble,
        capture,
        bubbled: Cell::new(false),
        on_close,
        crop: Cell::new(None),
        size: Cell::new((source.bounds.width, source.bounds.height)),
        last_scroll: Cell::new(None),
        ax_worker: ax_thread(source.clone(), source_closed.clone()),
        source_closed,
        source: source.clone(),
        callbacks: Cell::new(0),
        gone: Cell::new(0),
        media: OnceCell::new(),
        notice: OnceCell::new(),
        opacity: Cell::new(1.0),
        fade: RefCell::default(),
        region,
    });
    let weak = Rc::downgrade(&inner);
    let check = RcBlock::new(move |timer: NonNull<NSTimer>| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        // Twice in a row: closing a live window is worse than a second's delay.
        let why = inner.source_gone();
        let gone = why.map_or(0, |_| inner.gone.get() + 1);
        inner.gone.set(gone);
        if gone == 0 {
            inner.follow_size();
        }
        if let Some(why) = why
            && gone >= 2
        {
            unsafe { timer.as_ref() }.invalidate();
            (inner.on_close)(Some(format!("watchdog: {why}")));
        }
    });
    let watchdog =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &check) };
    let weak = Rc::downgrade(&inner);
    let _ = inner
        .panel
        .ivars()
        .minimize
        .set(Box::new(move || Inner::toggle(&weak, true)));
    let weak = Rc::downgrade(&inner);
    let _ = inner
        .panel
        .ivars()
        .scroll
        .set(Box::new(move |event: &NSEvent| {
            if let Some(inner) = weak.upgrade() {
                inner.scroll(event);
            }
        }));
    let weak = Rc::downgrade(&inner);
    let _ = inner
        .panel
        .ivars()
        .command_click
        .set(Box::new(move |event: &NSEvent| {
            if let Some(inner) = weak.upgrade() {
                inner.press(event);
            }
        }));
    let raised = source.clone();
    let _ = inner.panel.ivars().double_click.set(Box::new(move || {
        // Look the window up again: it may have moved since the panel opened.
        // shortcut: blocks the main thread until the app answers (AX timeout ~6 s if it hangs);
        // move to a background queue if a hung source app ever freezes Pinpane.
        if super::refreshed(&raised)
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
        display,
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
    bubble.setSharingType(sharing());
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

/// Hidden from screenshots, except in debug builds started with `PINPANE_SCREENSHOTS=1`
/// (for README images; never in release builds).
fn sharing() -> NSWindowSharingType {
    if cfg!(debug_assertions) && std::env::var_os("PINPANE_SCREENSHOTS").is_some() {
        NSWindowSharingType::ReadOnly
    } else {
        NSWindowSharingType::None
    }
}
