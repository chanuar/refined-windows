use std::sync::mpsc::{self, Receiver};
use std::thread;

use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// The program that copied may write the text only now, and nothing says how long that takes.
pub(crate) fn read_text(on_read: impl FnOnce() + Send + 'static) -> Option<Receiver<String>> {
    let (sender, text) = mpsc::channel();
    thread::Builder::new()
        .name("clipboard".to_owned())
        .spawn(move || {
            if let Some(text) = clipboard_text()
                && sender.send(text).is_ok()
            {
                on_read();
            }
        })
        .ok()?;
    Some(text)
}

fn clipboard_text() -> Option<String> {
    // SAFETY: no window is given, so the clipboard belongs to this thread; it is closed below.
    unsafe { OpenClipboard(None) }.ok()?;
    let text = open_clipboard_text();
    // SAFETY: this thread opened the clipboard above.
    let _closed = unsafe { CloseClipboard() };
    text
}

fn open_clipboard_text() -> Option<String> {
    // SAFETY: the clipboard is open; the handle stays its own and is only read.
    let data = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT.0)) }.ok()?;
    let memory = HGLOBAL(data.0);
    // SAFETY: `memory` is the live global block of the clipboard.
    let size = unsafe { GlobalSize(memory) };
    // SAFETY: `memory` is the live global block of the clipboard; it is unlocked below.
    let start = unsafe { GlobalLock(memory) }.cast::<u16>();
    if start.is_null() {
        return None;
    }
    // SAFETY: the block is locked and holds `size` bytes of UTF-16 text.
    let units = unsafe { std::slice::from_raw_parts(start, size / size_of::<u16>()) };
    let length = units.iter().position(|&unit| unit == 0);
    let text = String::from_utf16_lossy(&units[..length.unwrap_or(units.len())]);
    // SAFETY: pairs with the successful GlobalLock above.
    let _unlocked = unsafe { GlobalUnlock(memory) };
    Some(text)
}
