use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

pub(crate) fn text(window: HWND) -> Option<String> {
    // SAFETY: `window` is a window of this thread; the clipboard is closed below.
    unsafe { OpenClipboard(Some(window)) }.ok()?;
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
