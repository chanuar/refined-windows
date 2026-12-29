use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::{Error, Result, w};

const TRIES: u32 = 10;
const BETWEEN_TRIES: Duration = Duration::from_millis(20);
const LONGEST_CHANGE: Duration = Duration::from_millis(100);
const BETWEEN_LOOKS: Duration = Duration::from_millis(4);
const NO: [u16; 2] = [0, 0];

/// The clipboard while this thread has it. Only one program can at a time.
struct OpenedClipboard;

impl OpenedClipboard {
    fn open() -> Result<Self> {
        // SAFETY: no window is given, so the clipboard belongs to this thread; `drop` closes it.
        unsafe { OpenClipboard(None) }.map(|()| Self)
    }

    fn open_patiently() -> Result<Self> {
        let mut opened = Self::open();
        for _ in 1..TRIES {
            if opened.is_ok() {
                break;
            }
            thread::sleep(BETWEEN_TRIES);
            opened = Self::open();
        }
        opened
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard in `open`.
        let _closed = unsafe { CloseClipboard() };
    }
}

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

pub fn clipboard_text() -> Option<String> {
    let _opened = OpenedClipboard::open().ok()?;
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

/// Leaves only the text, for the next paste. It does not go to the clipboard history nor to other
/// devices.
pub fn write_plain_text(text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the name is a static string.
    let history = unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) };
    // SAFETY: the name is a static string.
    let other_devices = unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) };
    let _opened = OpenedClipboard::open_patiently()?;
    // SAFETY: this thread has the clipboard open.
    unsafe { EmptyClipboard() }?;
    put(history, &NO)?;
    put(other_devices, &NO)?;
    put(u32::from(CF_UNICODETEXT.0), &text)
}

/// Runs something that asks Windows to change the clipboard, which it does a little later. Tells
/// whether it changed.
pub fn changes_clipboard<T>(ask: impl FnOnce() -> T) -> (T, bool) {
    let before = version();
    let asked = ask();
    let started = Instant::now();
    while version() == before {
        if started.elapsed() > LONGEST_CHANGE {
            return (asked, false);
        }
        thread::sleep(BETWEEN_LOOKS);
    }
    (asked, OpenedClipboard::open_patiently().is_ok())
}

fn version() -> u32 {
    // SAFETY: GetClipboardSequenceNumber has no preconditions.
    unsafe { GetClipboardSequenceNumber() }
}

/// This thread must have the clipboard open.
fn put(format: u32, units: &[u16]) -> Result<()> {
    // SAFETY: GlobalAlloc only takes a size, in bytes.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of_val(units)) }?;
    let given = fill(memory, units).and_then(|()| {
        // SAFETY: the clipboard is open and `memory` is a movable block, which it owns from now on.
        unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }
    });
    if given.is_err() {
        // SAFETY: the clipboard did not take the block, so it is still ours to free.
        let _freed = unsafe { GlobalFree(Some(memory)) };
    }
    given.map(drop)
}

fn fill(memory: HGLOBAL, units: &[u16]) -> Result<()> {
    // SAFETY: `memory` is a live block that nothing else knows yet; it is unlocked below.
    let start = unsafe { GlobalLock(memory) }.cast::<u16>();
    if start.is_null() {
        return Err(Error::from_thread());
    }
    // SAFETY: the block is locked and was allocated with the size of `units`.
    unsafe { start.copy_from_nonoverlapping(units.as_ptr(), units.len()) };
    // SAFETY: pairs with the successful GlobalLock above.
    let _unlocked = unsafe { GlobalUnlock(memory) };
    Ok(())
}
