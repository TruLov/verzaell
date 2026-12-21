//! OS specifics: global key listener, synthetic copy/paste, who holds the microphone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as os;
#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
use win as os;

/// `(code, down) -> swallow`. Called on the OS input thread: must return fast.
pub type KeyHandler = Arc<dyn Fn(&'static str, bool) -> bool + Send + Sync>;

/// A process with an open microphone stream.
#[derive(Debug, Clone)]
pub struct MicHolder {
    pub pid: u32,
    /// Bundle id (macOS) or executable path (Windows). Lowercase.
    pub ident: String,
}

/// Set while we synthesize keystrokes so the listener ignores them.
static INJECTING: AtomicBool = AtomicBool::new(false);

pub fn injecting() -> bool {
    INJECTING.load(Ordering::Relaxed)
}

fn inject(f: impl FnOnce()) {
    INJECTING.store(true, Ordering::Relaxed);
    f();
    // Synthetic events reach the listener asynchronously.
    std::thread::sleep(std::time::Duration::from_millis(30));
    INJECTING.store(false, Ordering::Relaxed);
}

pub fn start_key_listener(handler: KeyHandler) {
    os::start_key_listener(handler);
}

pub fn send_paste() {
    inject(os::send_paste);
}

pub fn send_copy() {
    inject(os::send_copy);
}

pub fn mic_holders() -> Vec<MicHolder> {
    os::mic_holders()
}

/// macOS Accessibility grant (needed for the key listener and for pasting). Always true on Windows.
pub fn accessibility_granted(prompt: bool) -> bool {
    os::accessibility_granted(prompt)
}
