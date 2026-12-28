//! Live window capture with ScreenCaptureKit (plan §8.2, spike E1).
//! Frames are counted and, if a layer is given, shown on it (spike E3).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetIOSurface, CVPixelBufferGetWidth};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_io_surface::IOSurfaceRef;
use objc2_quartz_core::CALayer;
use objc2_screen_capture_kit::{
    SCContentFilter, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
    SCStreamOutputType,
};

use super::{find_window, to_error};
use crate::{Error, Rect, WindowId};

/// Counters updated from the capture queue and read from any thread.
#[derive(Default, Debug)]
pub struct CaptureStats {
    /// Frames that carried new pixels.
    pub frames: AtomicU64,
    /// All callbacks, including "nothing changed" frames without pixels.
    pub callbacks: AtomicU64,
    /// Size of the last frame, in pixels, packed as `width << 32 | height`.
    pub last_size: AtomicU64,
}

impl CaptureStats {
    pub fn last_size(&self) -> (u32, u32) {
        let v = self.last_size.load(Ordering::Relaxed);
        ((v >> 32) as u32, v as u32)
    }
}

/// Shows frames on a layer. Latest-frame strategy (plan §10): one slot, and at most one pending
/// main-thread update, so a slow main thread drops stale frames instead of queueing them.
struct Display {
    layer: MainThreadBound<Retained<CALayer>>,
    latest: Mutex<Option<Surface>>,
    scheduled: AtomicBool,
}

/// shortcut: IOSurface handles are thread-safe (Apple docs), but objc2 does not mark them Send.
struct Surface(CFRetained<IOSurfaceRef>);
unsafe impl Send for Surface {}

impl Display {
    /// Capture queue: store the frame and wake the main thread unless a wake-up is already pending.
    fn push(self: &Arc<Self>, surface: CFRetained<IOSurfaceRef>) {
        *self.latest.lock().unwrap() = Some(Surface(surface));
        if !self.scheduled.swap(true, Ordering::AcqRel) {
            let this = self.clone();
            DispatchQueue::main().exec_async(move || this.present());
        }
    }

    /// Main thread: show the newest frame. Zero-copy: the layer reads the IOSurface directly.
    fn present(&self) {
        self.scheduled.store(false, Ordering::Release);
        let Some(Surface(surface)) = self.latest.lock().unwrap().take() else {
            return;
        };
        let mtm = MainThreadMarker::new().expect("dispatched to the main queue");
        // IOSurfaceRef is toll-free bridged to the IOSurface Objective-C class.
        let contents: &AnyObject = unsafe { &*(&*surface as *const IOSurfaceRef).cast() };
        unsafe { self.layer.get(mtm).setContents(Some(contents)) };
    }
}

struct Ivars {
    stats: Arc<CaptureStats>,
    display: Option<Arc<Display>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and FrameCounter does not implement Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct FrameCounter;

    unsafe impl NSObjectProtocol for FrameCounter {}

    unsafe impl SCStreamOutput for FrameCounter {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(
            &self,
            _stream: &SCStream,
            sample: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            let Ivars { stats, display } = self.ivars();
            stats.callbacks.fetch_add(1, Ordering::Relaxed);
            // Idle frames ("window unchanged") have no image buffer.
            if let Some(pixels) = unsafe { sample.image_buffer() } {
                let (w, h) = (
                    CVPixelBufferGetWidth(&pixels),
                    CVPixelBufferGetHeight(&pixels),
                );
                stats
                    .last_size
                    .store((w as u64) << 32 | h as u64, Ordering::Relaxed);
                stats.frames.fetch_add(1, Ordering::Relaxed);
                if let (Some(display), Some(surface)) =
                    (display, CVPixelBufferGetIOSurface(Some(&pixels)))
                {
                    display.push(surface);
                }
            }
        }
    }
);

impl FrameCounter {
    fn new(stats: Arc<CaptureStats>, display: Option<Arc<Display>>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { stats, display });
        unsafe { msg_send![super(this), init] }
    }
}

/// Called on a ScreenCaptureKit queue when the stream stops by itself, e.g. the source closed.
pub type OnStop = Box<dyn Fn(Error) + Send + Sync>;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and StopObserver does not implement Drop.
    #[unsafe(super(NSObject))]
    #[ivars = OnStop]
    struct StopObserver;

    unsafe impl NSObjectProtocol for StopObserver {}

    unsafe impl SCStreamDelegate for StopObserver {
        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop(&self, _stream: &SCStream, error: &NSError) {
            (self.ivars())(to_error(Some(error)));
        }
    }
);

impl StopObserver {
    fn new(on_stop: OnStop) -> Retained<Self> {
        let this = Self::alloc().set_ivars(on_stop);
        unsafe { msg_send![super(this), init] }
    }
}

/// A running capture. Stops when dropped.
pub struct Capture {
    stream: Retained<SCStream>,
    // Kept alive: the stream holds its output and delegate weakly.
    _output: Retained<FrameCounter>,
    _delegate: Option<Retained<StopObserver>>,
    pub stats: Arc<CaptureStats>,
    config: Retained<SCStreamConfiguration>,
    window: WindowId,
    /// The window's size when capture started, in points.
    size: CGSize,
    /// Pixels per point.
    scale: f64,
}

impl Capture {
    /// Stops delivering frames until [`Capture::resume`].
    pub fn pause(&self) -> Result<(), Error> {
        wait_for(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&done)) })
    }

    /// Fails if the source window is gone.
    pub fn resume(&self) -> Result<(), Error> {
        wait_for(|done| unsafe { self.stream.startCaptureWithCompletionHandler(Some(&done)) })
    }

    /// Captures only `crop` (points from the window's top-left corner), or the whole window with
    /// `None`. Returns the captured size, in points.
    pub fn set_crop(&self, crop: Option<Rect>) -> Result<(f64, f64), Error> {
        // The window may have been resized since capture started.
        let (width, height) = match super::window_bounds(self.window) {
            Ok(Some(b)) => (b.width, b.height),
            _ => (self.size.width, self.size.height),
        };
        let r = crop.unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        });
        // Written so NaN fails too.
        let inside = r.x >= 0.0
            && r.y >= 0.0
            && r.width >= 10.0
            && r.height >= 10.0
            && r.x + r.width <= width
            && r.y + r.height <= height;
        if !inside {
            return Err(Error::Platform(format!(
                "the crop must be at least 10x10 and lie inside the window, which is {width}x{height} points"
            )));
        }
        unsafe {
            self.config.setSourceRect(CGRect::new(
                CGPoint::new(r.x, r.y),
                CGSize::new(r.width, r.height),
            ));
            self.config.setWidth((r.width * self.scale) as usize);
            self.config.setHeight((r.height * self.scale) as usize);
        }
        wait_for(|done| unsafe {
            self.stream
                .updateConfiguration_completionHandler(&self.config, Some(&done))
        })?;
        Ok((r.width, r.height))
    }
}

/// Starts capturing one window at up to `fps` frames per second, at its native pixel size.
/// With a `layer`, each frame is shown on it; call from the main thread in that case.
/// `on_stop` runs if the stream ends without being dropped, e.g. because the source window closed.
pub fn start(
    window: WindowId,
    fps: u32,
    layer: Option<Retained<CALayer>>,
    on_stop: Option<OnStop>,
) -> Result<Capture, Error> {
    // ScreenCaptureKit asserts (CGS_REQUIRE_INIT) unless the WindowServer connection exists.
    // NSApplication creates it in the app; in `debug` commands any CoreGraphics display call does.
    unsafe { super::CGMainDisplayID() };
    let found = find_window(window)?;
    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &found)
    };
    start_filter(window, &filter, fps, layer, on_stop)
}

/// Like `start`, for a window picked in the system picker: through the picker's filter, so
/// without the window lookup that needs Screen Recording permission (spike E7).
pub fn start_picked(
    picked: &super::picker::Picked,
    fps: u32,
    layer: Option<Retained<CALayer>>,
    on_stop: Option<OnStop>,
) -> Result<Capture, Error> {
    start_filter(picked.info.id, &picked.filter, fps, layer, on_stop)
}

/// Starts capturing `region` of the screen (F26): points from the main display's top-left corner,
/// inside one display, which is returned too (if macOS can identify it). Pinpane's own windows
/// never show (they are excluded from capture).
pub fn start_region(
    region: Rect,
    fps: u32,
    layer: Option<Retained<CALayer>>,
    on_stop: Option<OnStop>,
) -> Result<(Capture, Option<crate::Display>), Error> {
    // Written so NaN fails too.
    if !(region.width >= 10.0 && region.height >= 10.0) {
        return Err(Error::Platform(
            "a region must be at least 10×10 points".into(),
        ));
    }
    unsafe { super::CGMainDisplayID() };
    // On-screen only: the full list (with off-screen windows) comes back without displays.
    let content = super::shareable_content(true)?;
    let inside = |f: CGRect| {
        region.x >= f.origin.x
            && region.y >= f.origin.y
            && region.x + region.width <= f.origin.x + f.size.width
            && region.y + region.height <= f.origin.y + f.size.height
    };
    let displays = unsafe { content.displays() };
    let display = displays
        .iter()
        .find(|d| inside(unsafe { d.frame() }))
        .ok_or_else(|| {
            let list: Vec<String> = displays
                .iter()
                .map(|d| {
                    let f = unsafe { d.frame() };
                    format!(
                        "{:.0},{:.0},{:.0},{:.0}",
                        f.origin.x, f.origin.y, f.size.width, f.size.height
                    )
                })
                .collect();
            Error::Platform(format!(
                "the region must lie inside one display (X,Y,W,H): {}",
                list.join("; ")
            ))
        })?;
    let origin = unsafe { display.frame() }.origin;
    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::new(),
        )
    };
    let capture = start_filter(WindowId(0), &filter, fps, layer, on_stop)?;
    capture.set_crop(Some(Rect {
        x: region.x - origin.x,
        y: region.y - origin.y,
        ..region
    }))?;
    Ok((capture, super::display(unsafe { display.displayID() })))
}

fn start_filter(
    id: WindowId,
    filter: &SCContentFilter,
    fps: u32,
    layer: Option<Retained<CALayer>>,
    on_stop: Option<OnStop>,
) -> Result<Capture, Error> {
    let display = layer.map(|layer| {
        let mtm = MainThreadMarker::new()
            .expect("capture::start with a layer must run on the main thread");
        Arc::new(Display {
            layer: MainThreadBound::new(layer, mtm),
            latest: Mutex::new(None),
            scheduled: AtomicBool::new(false),
        })
    });
    unsafe {
        let scale = f64::from(filter.pointPixelScale());
        let rect = filter.contentRect();

        let config = SCStreamConfiguration::new();
        config.setWidth((rect.size.width * scale) as usize);
        config.setHeight((rect.size.height * scale) as usize);
        config.setMinimumFrameInterval(CMTime::new(1, fps.max(1) as i32));
        config.setShowsCursor(false);
        // Latest-frame strategy (plan §10): a short queue, so stale frames are dropped, not buffered.
        config.setQueueDepth(3);

        let delegate = on_stop.map(StopObserver::new);
        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            filter,
            &config,
            delegate.as_deref().map(ProtocolObject::from_ref),
        );
        let stats = Arc::new(CaptureStats::default());
        let output = FrameCounter::new(stats.clone(), display);
        let queue = DispatchQueue::new("dev.pinpane.capture", None);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*output),
                SCStreamOutputType::Screen,
                Some(&queue),
            )
            .map_err(|e| to_error(Some(&e)))?;

        wait_for(|done| stream.startCaptureWithCompletionHandler(Some(&done)))?;
        Ok(Capture {
            stream,
            _output: output,
            _delegate: delegate,
            stats,
            config,
            window: id,
            size: rect.size,
            scale,
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ =
            wait_for(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&done)) });
    }
}

/// Calls an async ScreenCaptureKit method and blocks until its completion handler runs.
fn wait_for(call: impl FnOnce(RcBlock<dyn Fn(*mut NSError)>)) -> Result<(), Error> {
    let (tx, rx) = mpsc::channel();
    call(RcBlock::new(move |err: *mut NSError| {
        // NSError is not Send: convert to our error type on this queue.
        let _ = tx.send(unsafe { err.as_ref() }.map(|e| to_error(Some(e))));
    }));
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(None) => Ok(()),
        Ok(Some(err)) => Err(err),
        Err(_) => Err(Error::Platform(
            "timed out waiting for ScreenCaptureKit".into(),
        )),
    }
}
