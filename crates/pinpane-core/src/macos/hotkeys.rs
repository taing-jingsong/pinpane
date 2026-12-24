//! Global hotkeys (plan F07, F24) through Carbon's RegisterEventHotKey: public, still the only
//! API that both works without Accessibility permission and keeps the key from other apps.

use std::ffi::c_void;
use std::sync::OnceLock;

use objc2::MainThreadMarker;

/// Carbon modifier flags.
pub const CMD: u32 = 1 << 8;
pub const OPTION: u32 = 1 << 11;
pub const CONTROL: u32 = 1 << 12;
/// Virtual key codes (kVK_ANSI_*), which follow key position, not the keyboard layout.
pub const KEY_F: u32 = 0x03;
pub const KEY_X: u32 = 0x07;
pub const KEY_SPACE: u32 = 0x31;
pub const KEY_LEFT: u32 = 0x7B;
pub const KEY_RIGHT: u32 = 0x7C;

pub struct Hotkey {
    pub key: u32,
    pub modifiers: u32,
    /// Shown to the user, e.g. "⌃⌥⌘X".
    pub label: &'static str,
    /// Runs on the main thread.
    pub action: fn(),
}

type OSStatus = i32;
type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type Handler = extern "C" fn(*mut c_void, EventRef, *mut c_void) -> OSStatus;

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const EVENT_HOT_KEY_PRESSED: u32 = 5;
const PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const SIGNATURE: u32 = u32::from_be_bytes(*b"PinP");

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: Handler,
        num_types: u32,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        key: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
}

static ACTIONS: OnceLock<Vec<fn()>> = OnceLock::new();

/// Registers `hotkeys` for the life of the process. Call once, from the main thread of a running
/// NSApplication. Returns one line per hotkey, e.g. "⌃⌥⌘X ok" or "⌃⌥⌘X taken by another app".
pub fn register(_mtm: MainThreadMarker, hotkeys: &[Hotkey]) -> Vec<String> {
    if ACTIONS
        .set(hotkeys.iter().map(|h| h.action).collect())
        .is_err()
    {
        return vec!["hotkeys were already registered".into()];
    }
    let target = unsafe { GetApplicationEventTarget() };
    let spec = EventTypeSpec {
        class: EVENT_CLASS_KEYBOARD,
        kind: EVENT_HOT_KEY_PRESSED,
    };
    let status = unsafe {
        InstallEventHandler(
            target,
            on_hotkey,
            1,
            &spec,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return vec![format!(
            "hotkeys unavailable (InstallEventHandler error {status})"
        )];
    }
    hotkeys
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let id = EventHotKeyID {
                signature: SIGNATURE,
                id: i as u32,
            };
            let mut hotkey_ref = std::ptr::null_mut();
            match unsafe { RegisterEventHotKey(h.key, h.modifiers, id, target, 0, &mut hotkey_ref) }
            {
                0 => format!("{} ok", h.label),
                -9878 => format!("{} taken by another app", h.label), // eventHotKeyExistsErr
                err => format!("{} failed (error {err})", h.label),
            }
        })
        .collect()
}

extern "C" fn on_hotkey(_call: *mut c_void, event: EventRef, _data: *mut c_void) -> OSStatus {
    let mut id = EventHotKeyID::default();
    let status = unsafe {
        GetEventParameter(
            event,
            PARAM_DIRECT_OBJECT,
            TYPE_HOT_KEY_ID,
            std::ptr::null_mut(),
            size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status == 0 && id.signature == SIGNATURE {
        // A panic here aborts the process: Rust never unwinds out of an extern "C" function.
        if let Some(action) = ACTIONS.get().and_then(|a| a.get(id.id as usize)) {
            action();
        }
    }
    0
}
