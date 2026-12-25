//! The system window picker (F22, `SCContentSharingPicker`, macOS 14; the picked window's ID
//! needs macOS 15.2): the user clicks the window to float.

use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, Message, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSError, NSObject, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCContentSharingPicker, SCContentSharingPickerMode,
    SCContentSharingPickerObserver, SCShareableContentStyle, SCStream,
};

use crate::{Error, WindowInfo};

/// A window the user picked, with the picker's capture filter: capturing through it needs no
/// Screen Recording permission (spike E7).
pub struct Picked {
    pub info: WindowInfo,
    pub(crate) filter: Retained<SCContentFilter>,
}
// SAFETY: SCContentFilter is an immutable description of what to capture; ScreenCaptureKit
// hands it across its own queues.
unsafe impl Send for Picked {}

/// What the picker reports: the window, `Ok(None)` when the user cancelled, or why it failed.
pub type OnPick = Box<dyn FnOnce(Result<Option<Picked>, Error>) + Send>;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and PickObserver does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "PinpanePickObserver"]
    #[ivars = Mutex<Option<OnPick>>]
    struct PickObserver;

    unsafe impl NSObjectProtocol for PickObserver {}

    unsafe impl SCContentSharingPickerObserver for PickObserver {
        #[unsafe(method(contentSharingPicker:didCancelForStream:))]
        fn did_cancel(&self, _picker: &SCContentSharingPicker, _stream: Option<&SCStream>) {
            self.finish(Ok(None));
        }

        #[unsafe(method(contentSharingPicker:didUpdateWithFilter:forStream:))]
        fn did_pick(
            &self,
            _picker: &SCContentSharingPicker,
            filter: &SCContentFilter,
            _stream: Option<&SCStream>,
        ) {
            // `includedWindows` is macOS 15.2+: ask before calling it.
            let has: bool = unsafe { msg_send![filter, respondsToSelector: sel!(includedWindows)] };
            let picked = match has {
                true => unsafe { filter.includedWindows() }
                    .firstObject()
                    .and_then(|w| super::to_info(&w, std::process::id()))
                    .map(|info| {
                        Some(Picked {
                            info,
                            filter: filter.retain(),
                        })
                    })
                    .ok_or_else(|| Error::Platform("the picker returned no window".into())),
                false => Err(Error::Platform(
                    "picking a window needs macOS 15.2 or later; use `pinpane open <words>`"
                        .into(),
                )),
            };
            self.finish(picked);
        }

        #[unsafe(method(contentSharingPickerStartDidFailWithError:))]
        fn did_fail(&self, error: &NSError) {
            self.finish(Err(Error::Platform(format!(
                "the window picker did not start: {}",
                error.localizedDescription()
            ))));
        }
    }
);

impl PickObserver {
    /// Reports once, and puts the picker away.
    fn finish(&self, result: Result<Option<Picked>, Error>) {
        let on_pick = self.ivars().lock().ok().and_then(|mut f| f.take());
        let picker = unsafe { SCContentSharingPicker::sharedPicker() };
        unsafe {
            picker.removeObserver(ProtocolObject::from_ref(self));
            picker.setActive(false);
        }
        if let Some(on_pick) = on_pick {
            on_pick(result);
        }
    }
}

/// The observer of the last picker; the picker holds it weakly. Replaced by the next `pick`, not
/// cleared by `finish` (that would free the observer inside its own method).
static CURRENT: Mutex<Option<Retained<PickObserver>>> = Mutex::new(None);

/// Puts away the picker on screen, if any, reporting a cancel.
pub fn cancel() {
    if let Some(old) = CURRENT.lock().ok().and_then(|mut c| c.take()) {
        old.finish(Ok(None));
    }
}

/// Shows the system window picker. `on_pick` runs once, on a system queue, when the user picks a
/// window or cancels. A picker already on screen is cancelled.
pub fn pick(on_pick: OnPick, own_bundle_id: &str) {
    cancel();
    let observer = PickObserver::alloc().set_ivars(Mutex::new(Some(on_pick)));
    let observer: Retained<PickObserver> = unsafe { msg_send![super(observer), init] };
    unsafe {
        let picker = SCContentSharingPicker::sharedPicker();
        let config = picker.defaultConfiguration();
        config.setAllowedPickerModes(SCContentSharingPickerMode::SingleWindow);
        config.setExcludedBundleIDs(&NSArray::from_retained_slice(&[NSString::from_str(
            own_bundle_id,
        )]));
        picker.setDefaultConfiguration(&config);
        picker.addObserver(ProtocolObject::from_ref(&*observer));
        picker.setActive(true);
        picker.presentPickerUsingContentStyle(SCShareableContentStyle::Window);
    }
    if let Ok(mut c) = CURRENT.lock() {
        *c = Some(observer);
    }
}
