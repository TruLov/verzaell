//! Text insertion: clipboard + synthetic paste, then the clipboard is put back.

use crate::platform;
use anyhow::Result;
use arboard::Clipboard;
use std::time::Duration;

/// Pastes `text` into the focused app. `restore` is what the clipboard should hold afterwards.
pub fn paste(text: &str, restore: Option<String>) -> Result<()> {
    Clipboard::new()?.set_text(text)?;
    std::thread::sleep(Duration::from_millis(60));
    platform::send_paste();
    let pasted = text.to_string();
    std::thread::spawn(move || {
        // Slow apps read the clipboard well after the keystroke.
        std::thread::sleep(Duration::from_millis(700));
        let Ok(mut cb) = Clipboard::new() else { return };
        // Leave it alone if the user copied something else meanwhile.
        if cb.get_text().ok().as_deref() == Some(pasted.as_str()) {
            let _ = match restore {
                Some(prev) => cb.set_text(prev),
                None => cb.clear(),
            };
        }
    });
    Ok(())
}

pub fn clipboard_text() -> Option<String> {
    Clipboard::new().ok()?.get_text().ok()
}

/// Copies the current selection and returns it. Empty string when nothing is selected.
pub fn copy_selection() -> Result<String> {
    let mut cb = Clipboard::new()?;
    cb.clear()?;
    platform::send_copy();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        if let Ok(text) = cb.get_text() {
            if !text.is_empty() {
                return Ok(text);
            }
        }
    }
    Ok(String::new())
}
