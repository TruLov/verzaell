use super::{KeyHandler, MicHolder};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

pub fn accessibility_granted(prompt: bool) -> bool {
    let key = CFString::new("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::from(prompt))]);
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef() as *const c_void) }
}

/// Mach port of the live tap, so the callback can re-enable it.
static TAP_PORT: AtomicUsize = AtomicUsize::new(0);

pub fn start_key_listener(handler: KeyHandler) {
    std::thread::spawn(move || {
        // Tap creation fails until Accessibility is granted. No restart needed once it is.
        while !accessibility_granted(false) {
            std::thread::sleep(Duration::from_secs(2));
        }
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::FlagsChanged,
            ],
            move |_proxy, kind, event| on_event(&handler, kind, event),
        );
        let Ok(tap) = tap else {
            log::error!("could not create the keyboard event tap");
            return;
        };
        TAP_PORT.store(
            tap.mach_port().as_concrete_TypeRef() as usize,
            Ordering::Relaxed,
        );
        let source = tap
            .mach_port()
            .create_runloop_source(0)
            .expect("runloop source");
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        tap.enable();
        CFRunLoop::run_current();
    });
}

fn on_event(handler: &KeyHandler, kind: CGEventType, event: &CGEvent) -> CallbackResult {
    match kind {
        // macOS disables a tap whose callback was slow, or during secure input.
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            unsafe { CGEventTapEnable(TAP_PORT.load(Ordering::Relaxed) as *mut c_void, true) };
            return CallbackResult::Keep;
        }
        _ => {}
    }
    if super::injecting() {
        return CallbackResult::Keep;
    }
    let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
    let Some(code) = code_name(keycode) else {
        return CallbackResult::Keep;
    };
    let down = match kind {
        CGEventType::KeyDown => true,
        CGEventType::KeyUp => false,
        CGEventType::FlagsChanged => match modifier_mask(keycode) {
            Some(mask) => event.get_flags().bits() & mask != 0,
            None => return CallbackResult::Keep,
        },
        _ => return CallbackResult::Keep,
    };
    if handler(code, down) {
        CallbackResult::Drop
    } else {
        CallbackResult::Keep
    }
}

/// Device-dependent flag bit of each modifier key (IOLLEvent.h NX_DEVICE*KEYMASK).
fn modifier_mask(keycode: u16) -> Option<u64> {
    Some(match keycode {
        59 => 0x0001,    // left control
        56 => 0x0002,    // left shift
        60 => 0x0004,    // right shift
        55 => 0x0008,    // left command
        54 => 0x0010,    // right command
        58 => 0x0020,    // left option
        61 => 0x0040,    // right option
        62 => 0x2000,    // right control
        63 => 0x80_0000, // fn / globe
        _ => return None,
    })
}

/// macOS virtual keycode -> W3C `KeyboardEvent.code`.
fn code_name(keycode: u16) -> Option<&'static str> {
    Some(match keycode {
        0 => "KeyA",
        1 => "KeyS",
        2 => "KeyD",
        3 => "KeyF",
        4 => "KeyH",
        5 => "KeyG",
        6 => "KeyZ",
        7 => "KeyX",
        8 => "KeyC",
        9 => "KeyV",
        11 => "KeyB",
        12 => "KeyQ",
        13 => "KeyW",
        14 => "KeyE",
        15 => "KeyR",
        16 => "KeyY",
        17 => "KeyT",
        31 => "KeyO",
        32 => "KeyU",
        34 => "KeyI",
        35 => "KeyP",
        37 => "KeyL",
        38 => "KeyJ",
        40 => "KeyK",
        45 => "KeyN",
        46 => "KeyM",
        18 => "Digit1",
        19 => "Digit2",
        20 => "Digit3",
        21 => "Digit4",
        23 => "Digit5",
        22 => "Digit6",
        26 => "Digit7",
        28 => "Digit8",
        25 => "Digit9",
        29 => "Digit0",
        24 => "Equal",
        27 => "Minus",
        30 => "BracketRight",
        33 => "BracketLeft",
        39 => "Quote",
        41 => "Semicolon",
        42 => "Backslash",
        43 => "Comma",
        44 => "Slash",
        47 => "Period",
        50 => "Backquote",
        36 => "Enter",
        48 => "Tab",
        49 => "Space",
        51 => "Backspace",
        53 => "Escape",
        57 => "CapsLock",
        54 => "MetaRight",
        55 => "MetaLeft",
        56 => "ShiftLeft",
        60 => "ShiftRight",
        58 => "AltLeft",
        61 => "AltRight",
        59 => "ControlLeft",
        62 => "ControlRight",
        63 => "Fn",
        122 => "F1",
        120 => "F2",
        99 => "F3",
        118 => "F4",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        100 => "F8",
        101 => "F9",
        109 => "F10",
        103 => "F11",
        111 => "F12",
        105 => "F13",
        107 => "F14",
        113 => "F15",
        106 => "F16",
        64 => "F17",
        79 => "F18",
        80 => "F19",
        90 => "F20",
        123 => "ArrowLeft",
        124 => "ArrowRight",
        125 => "ArrowDown",
        126 => "ArrowUp",
        115 => "Home",
        119 => "End",
        116 => "PageUp",
        121 => "PageDown",
        117 => "Delete",
        _ => return None,
    })
}

const KEY_C: u16 = 8;
const KEY_V: u16 = 9;

/// Posts Cmd+<key> with only the Command flag set, so a still-held hotkey modifier does not leak in.
fn command_key(keycode: u16) {
    for down in [true, false] {
        let Ok(source) = CGEventSource::new(CGEventSourceStateID::CombinedSessionState) else {
            return;
        };
        let Ok(event) = CGEvent::new_keyboard_event(source, keycode, down) else {
            return;
        };
        event.set_flags(CGEventFlags::CGEventFlagCommand);
        event.post(CGEventTapLocation::HID);
        std::thread::sleep(Duration::from_millis(8));
    }
}

pub fn send_paste() {
    command_key(KEY_V);
}

pub fn send_copy() {
    command_key(KEY_C);
}

// --- Microphone holders (CoreAudio process objects, macOS 14.2+) ---

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const SYSTEM_OBJECT: u32 = 1;
const PROCESS_OBJECT_LIST: u32 = fourcc(b"prs#");
const PROCESS_PID: u32 = fourcc(b"ppid");
const PROCESS_BUNDLE_ID: u32 = fourcc(b"pbid");
const PROCESS_IS_RUNNING_INPUT: u32 = fourcc(b"piri");

fn address(selector: u32) -> Address {
    Address {
        selector,
        scope: fourcc(b"glob"),
        element: 0,
    }
}

fn get<T: Default>(object: u32, selector: u32) -> Option<T> {
    let mut value = T::default();
    let mut size = std::mem::size_of::<T>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &address(selector),
            0,
            std::ptr::null(),
            &mut size,
            &mut value as *mut T as *mut c_void,
        )
    };
    (status == 0).then_some(value)
}

pub fn mic_holders() -> Vec<MicHolder> {
    let addr = address(PROCESS_OBJECT_LIST);
    let mut size = 0u32;
    if unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size)
    } != 0
    {
        return vec![];
    }
    let mut objects = vec![0u32; size as usize / 4];
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            objects.as_mut_ptr() as *mut c_void,
        )
    };
    if status != 0 {
        return vec![];
    }
    objects.truncate(size as usize / 4);
    objects
        .into_iter()
        .filter(|&o| get::<u32>(o, PROCESS_IS_RUNNING_INPUT) == Some(1))
        .filter_map(|o| {
            let pid = get::<i32>(o, PROCESS_PID)? as u32;
            let bundle = get::<usize>(o, PROCESS_BUNDLE_ID).filter(|p| *p != 0)?;
            // Get rule on a property read: we own the returned CFString.
            let ident =
                unsafe { CFString::wrap_under_create_rule(bundle as CFStringRef) }.to_string();
            Some(MicHolder {
                pid,
                ident: ident.to_lowercase(),
            })
        })
        .collect()
}
