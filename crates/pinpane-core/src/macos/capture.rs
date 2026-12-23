//! Live window capture with ScreenCaptureKit (plan §8.2, spike E1).
//! This spike only counts frames; displaying them is spike E3.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCStream, SCStreamConfiguration, SCStreamOutput, SCStreamOutputType,
};

use super::{find_window, to_error};
use crate::{Error, WindowId};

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

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and FrameCounter does not implement Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Arc<CaptureStats>]
    struct FrameCounter;

    unsafe impl NSObjectProtocol for FrameCounter {}

    unsafe impl SCStreamOutput for FrameCounter {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            let stats = self.ivars();
            stats.callbacks.fetch_add(1, Ordering::Relaxed);
            // Idle frames ("window unchanged") have no image buffer.
            if let Some(pixels) = unsafe { sample.image_buffer() } {
                let (w, h) = (CVPixelBufferGetWidth(&pixels), CVPixelBufferGetHeight(&pixels));
                stats.last_size.store((w as u64) << 32 | h as u64, Ordering::Relaxed);
                stats.frames.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
);

impl FrameCounter {
    fn new(stats: Arc<CaptureStats>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(stats);
        unsafe { msg_send![super(this), init] }
    }
}

/// A running capture. Stops when dropped.
pub struct Capture {
    stream: Retained<SCStream>,
    // Kept alive: the stream holds its output weakly.
    _output: Retained<FrameCounter>,
    pub stats: Arc<CaptureStats>,
}

/// Starts capturing one window at up to `fps` frames per second, at its native pixel size.
pub fn start(window: WindowId, fps: u32) -> Result<Capture, Error> {
    let window = find_window(window)?;
    // SCStream asserts (CGS_REQUIRE_INIT) unless the WindowServer connection exists. NSApplication
    // creates it in a full app; until spike E3 adds one, any CoreGraphics display call does.
    unsafe { super::CGMainDisplayID() };
    unsafe {
        let filter =
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window);
        let scale = f64::from(filter.pointPixelScale());
        let rect = filter.contentRect();

        let config = SCStreamConfiguration::new();
        config.setWidth((rect.size.width * scale) as usize);
        config.setHeight((rect.size.height * scale) as usize);
        config.setMinimumFrameInterval(CMTime::new(1, fps.max(1) as i32));
        config.setShowsCursor(false);
        // Latest-frame strategy (plan §10): a short queue, so stale frames are dropped, not buffered.
        config.setQueueDepth(3);

        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            &filter,
            &config,
            None,
        );
        let stats = Arc::new(CaptureStats::default());
        let output = FrameCounter::new(stats.clone());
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
            stats,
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
