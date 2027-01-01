use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::core::{Error, Result, w};

const TRIES: u32 = 10;
const BETWEEN_TRIES: Duration = Duration::from_millis(20);
const BETWEEN_LOOKS: Duration = Duration::from_millis(4);
const FREE_FOR: Duration = Duration::from_millis(40);
const NO: [u8; 4] = [0; 4];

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

/// Tells one thing in the clipboard from the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardVersion(u32);

impl ClipboardVersion {
    pub fn current() -> Self {
        // SAFETY: GetClipboardSequenceNumber has no preconditions.
        Self(unsafe { GetClipboardSequenceNumber() })
    }

    /// The one of what the clipboard has, if it is what was wanted and nobody changed it meanwhile.
    pub fn of(holds_it: impl FnOnce() -> bool) -> Option<Self> {
        let version = Self::current();
        (holds_it() && version == Self::current()).then_some(version)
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
    text_as(u32::from(CF_UNICODETEXT.0))
}

/// The id Windows gives to an item of its history when it is that item what is in the clipboard.
pub fn history_item_in_clipboard() -> Option<String> {
    // SAFETY: the name is a static string.
    let id = unsafe { RegisterClipboardFormatW(w!("ClipboardHistoryItemId")) };
    let _opened = OpenedClipboard::open_patiently().ok()?;
    text_as(id)
}

/// This thread must have the clipboard open.
fn text_as(format: u32) -> Option<String> {
    // SAFETY: the clipboard is open; the handle stays its own and is only read.
    let data = unsafe { GetClipboardData(format) }.ok()?;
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

/// The same thing in every form a program may want.
#[derive(Clone, Copy, Default)]
pub struct ClipboardContent<'a> {
    pub text: Option<&'a str>,
    /// With the header that Windows gives it.
    pub html: Option<&'a str>,
    pub rtf: Option<&'a str>,
    pub picture: Option<ClipboardPicture<'a>>,
}

#[derive(Clone, Copy)]
pub struct ClipboardPicture<'a> {
    pub png: &'a [u8],
    pub width: u32,
    pub height: u32,
    /// Straight BGRA, from the first line to the last one.
    pub pixels: &'a [u8],
}

pub fn write_plain_text(text: &str, until: Instant) -> Result<Option<ClipboardVersion>> {
    let content = ClipboardContent {
        text: Some(text),
        ..ClipboardContent::default()
    };
    write_to_clipboard(&content, until)
}

/// Leaves it for the next paste. It does not go to the clipboard history nor to other devices.
/// Nothing when it was too late to write, or when another program changed the clipboard right after.
pub fn write_to_clipboard(
    content: &ClipboardContent<'_>,
    until: Instant,
) -> Result<Option<ClipboardVersion>> {
    let forms = forms_of(content);
    // SAFETY: the name is a static string.
    let history = unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) };
    // SAFETY: the name is a static string.
    let other_devices = unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) };
    // SAFETY: the name is a static string.
    let ours = unsafe { RegisterClipboardFormatW(w!("RefinedWindowsCopy")) };
    let opened = OpenedClipboard::open_patiently()?;
    if Instant::now() >= until {
        return Ok(None);
    }
    // SAFETY: this thread has the clipboard open.
    unsafe { EmptyClipboard() }?;
    put(history, &NO)?;
    put(other_devices, &NO)?;
    put(ours, &NO)?;
    forms
        .iter()
        .try_for_each(|(format, data)| put(*format, data))?;
    // Windows adds its own forms of the same when it closes, and each one counts.
    drop(opened);
    Ok(ClipboardVersion::of(|| {
        // SAFETY: the call takes no pointers, and the clipboard does not have to be open.
        unsafe { IsClipboardFormatAvailable(ours) }.is_ok()
    }))
}

/// Programs take the first one they understand, so the most complete ones go first.
fn forms_of(content: &ClipboardContent<'_>) -> Vec<(u32, Vec<u8>)> {
    let ended = |text: &str| text.bytes().chain([0]).collect();
    let mut forms = Vec::new();
    if let Some(html) = content.html {
        // SAFETY: the name is a static string.
        let format = unsafe { RegisterClipboardFormatW(w!("HTML Format")) };
        forms.push((format, ended(html)));
    }
    if let Some(rtf) = content.rtf {
        // SAFETY: the name is a static string.
        let format = unsafe { RegisterClipboardFormatW(w!("Rich Text Format")) };
        forms.push((format, ended(rtf)));
    }
    if let Some(text) = content.text {
        let units = text.encode_utf16().chain([0]);
        let data = units.flat_map(u16::to_ne_bytes).collect();
        forms.push((u32::from(CF_UNICODETEXT.0), data));
    }
    if let Some(picture) = &content.picture {
        // SAFETY: the name is a static string.
        let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        forms.push((format, picture.png.to_vec()));
        forms.push((u32::from(CF_DIBV5.0), device_independent(picture)));
    }
    forms
}

/// A `BITMAPV5HEADER` and the lines of the picture, from the last one to the first.
fn device_independent(picture: &ClipboardPicture<'_>) -> Vec<u8> {
    const HEADER_SIZE: u32 = 124;
    const ONE_PLANE_OF_32_BITS: u32 = 1 | (32 << 16);
    const WITH_MASKS: u32 = 3;
    const MASKS: [u32; 4] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];
    const SRGB: u32 = 0x7352_4742;
    const FOR_PICTURES: u32 = 4;
    let size = u32::try_from(picture.pixels.len()).unwrap_or_default();
    let start = [
        HEADER_SIZE,
        picture.width,
        picture.height,
        ONE_PLANE_OF_32_BITS,
        WITH_MASKS,
        size,
        0,
        0,
        0,
        0,
    ];
    let ends_and_gamma = [0; 12];
    let end = [FOR_PICTURES, 0, 0, 0];
    let header = start
        .into_iter()
        .chain(MASKS)
        .chain([SRGB])
        .chain(ends_and_gamma)
        .chain(end);
    let mut data: Vec<u8> = header.flat_map(u32::to_le_bytes).collect();
    let line = usize::try_from(picture.width).unwrap_or_default().max(1) * 4;
    data.reserve(picture.pixels.len());
    for line in picture.pixels.chunks(line).rev() {
        data.extend_from_slice(line);
    }
    data
}

/// Runs something that asks Windows to change the clipboard, which it does a little later. Nothing
/// when it did not come to hold what was wanted. It does not ask when it is too late.
pub fn changes_clipboard(
    ask: impl FnOnce() -> Result<()>,
    holds_it: impl Fn() -> bool,
    until: Instant,
) -> Result<Option<ClipboardVersion>> {
    let mut seen = ClipboardVersion::current();
    if Instant::now() >= until {
        return Ok(None);
    }
    ask()?;
    while Instant::now() < until {
        let current = ClipboardVersion::current();
        if current != seen {
            let held = ClipboardVersion::of(&holds_it);
            if held.is_some() {
                return Ok(held);
            }
        }
        seen = current;
        thread::sleep(BETWEEN_LOOKS);
    }
    Ok(None)
}

/// Waits while another program has it, as long as that is worth it. Tells whether it came to be free.
pub fn clipboard_frees_up(is_worth_it: impl Fn() -> bool, until: Instant) -> bool {
    stays(is_free, is_worth_it, Duration::ZERO, until)
}

fn is_free() -> bool {
    OpenedClipboard::open().is_ok()
}

/// Other programs look at each thing that is copied, and until they are done nobody can paste it.
/// It takes them longer with a picture. Tells whether it came to be free with the same in it.
pub fn is_free_to_paste(version: ClipboardVersion, until: Instant) -> bool {
    let is_the_same = || ClipboardVersion::current() == version;
    stays(is_free, is_the_same, FREE_FOR, until)
}

/// Waits until something has been so for a while. Tells whether it came to be, which it cannot
/// once it is not worth waiting.
fn stays(
    is_so: impl Fn() -> bool,
    is_worth_it: impl Fn() -> bool,
    long_enough: Duration,
    until: Instant,
) -> bool {
    let mut since = Instant::now();
    while Instant::now() < until && is_worth_it() {
        if !is_so() {
            since = Instant::now();
        } else if since.elapsed() >= long_enough {
            return true;
        }
        thread::sleep(BETWEEN_LOOKS);
    }
    false
}

/// This thread must have the clipboard open.
fn put(format: u32, data: &[u8]) -> Result<()> {
    // SAFETY: GlobalAlloc only takes a size, in bytes.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) }?;
    let given = fill(memory, data).and_then(|()| {
        // SAFETY: the clipboard is open and `memory` is a movable block, which it owns from now on.
        unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }
    });
    if given.is_err() {
        // SAFETY: the clipboard did not take the block, so it is still ours to free.
        let _freed = unsafe { GlobalFree(Some(memory)) };
    }
    given.map(drop)
}

fn fill(memory: HGLOBAL, data: &[u8]) -> Result<()> {
    // SAFETY: `memory` is a live block that nothing else knows yet; it is unlocked below.
    let start = unsafe { GlobalLock(memory) }.cast::<u8>();
    if start.is_null() {
        return Err(Error::from_thread());
    }
    // SAFETY: the block is locked and was allocated with the size of `data`.
    unsafe { start.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    // SAFETY: pairs with the successful GlobalLock above.
    let _unlocked = unsafe { GlobalUnlock(memory) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn it_waits_until_nobody_has_the_clipboard_for_a_while() {
        let looks = Cell::new(0);
        let busy_at_the_third = || {
            looks.set(looks.get() + 1);
            looks.get() != 3
        };
        let while_long = Duration::from_millis(20);
        let far = Instant::now() + Duration::from_secs(5);
        assert!(stays(busy_at_the_third, || true, while_long, far));
        assert!(looks.get() > 3);
        let soon = Instant::now() + while_long * 2;
        assert!(!stays(|| false, || true, while_long, soon));
        assert!(!stays(|| true, || false, while_long, far));
        assert!(Instant::now() < far);
    }

    #[test]
    fn nothing_is_asked_once_it_is_too_late() {
        let asked = Cell::new(0);
        let ask = || {
            asked.set(asked.get() + 1);
            Ok(())
        };
        let late = changes_clipboard(ask, || true, Instant::now());
        assert!(late.is_ok_and(|version| version.is_none()));
        assert_eq!(asked.get(), 0);
        let soon = Instant::now() + BETWEEN_LOOKS * 3;
        assert!(changes_clipboard(ask, || false, soon).is_ok_and(|version| version.is_none()));
        assert!(Instant::now() >= soon);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_picture_goes_with_its_header_and_its_lines_upside_down() {
        let pixels = [[1, 2, 3, 255], [4, 5, 6, 128]].concat();
        let data = device_independent(&ClipboardPicture {
            png: &[],
            width: 1,
            height: 2,
            pixels: &pixels,
        });
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|byte| data[at + byte]));
        assert_eq!([number(0), number(4), number(8)], [124, 1, 2]);
        assert_eq!([data[12], data[14]], [1, 32]);
        assert_eq!([number(16), number(20)], [3, 8]);
        assert_eq!(number(52), 0xFF00_0000);
        assert_eq!(data[124..], [4, 5, 6, 128, 1, 2, 3, 255]);
    }

    #[test]
    fn the_most_complete_form_goes_first_and_every_text_ends() {
        let forms = forms_of(&ClipboardContent {
            text: Some("a"),
            html: Some("<b>a</b>"),
            ..ClipboardContent::default()
        });
        assert_eq!(forms.len(), 2);
        assert_eq!(forms[0].1, b"<b>a</b>\0");
        assert_eq!(forms[1], (u32::from(CF_UNICODETEXT.0), vec![97, 0, 0, 0]));
    }
}
