use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, SAFEARRAY,
};
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, CUIAutomation8, IAccessible, IUIAutomation2, IUIAutomationElement,
    IUIAutomationTextPattern, IUIAutomationTextPattern2, IUIAutomationTextRange,
    TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_TextPattern2Id, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GUITHREADINFO, GetGUIThreadInfo, GetWindowRect, GetWindowThreadProcessId,
    OBJID_CARET,
};
use windows::core::{BOOL, Interface, PCWSTR, w};

use refined_windows_core::layout::Rect;

use crate::com_thread::start_com_thread;
use crate::win32::{class_of, rect_from_win32};

/// The window that draws the pages of the programs made with Chromium, such as VS Code or Discord.
const PAGE_CLASS: PCWSTR = w!("Chrome_RenderWidgetHostHWND");
const CHROMIUM: &str = "Chrome_";
const AUTOMATION_TIMEOUT_MS: u32 = 100;

/// Asks `program` where its text cursor is, on a thread of its own because it may not answer. Not
/// every program knows.
pub(crate) fn look_for(
    program: HWND,
    on_answer: impl FnOnce() + Send + 'static,
) -> Option<Receiver<Option<Rect>>> {
    let (sender, answer) = mpsc::channel();
    let program = program.0 as usize;
    start_com_thread("text-caret", COINIT_MULTITHREADED, move || {
        if sender.send(caret_in(HWND(program as *mut _))).is_ok() {
            on_answer();
        }
    })
    .ok()?;
    Some(answer)
}

fn caret_in(program: HWND) -> Option<Rect> {
    let window = window_area(program)?;
    let is_in_window = |caret: &Rect| caret.height() > 0 && window.contains(*caret);
    let info = keyboard_of(program).unwrap_or_default();
    let focused = if info.hwndFocus.is_invalid() {
        program
    } else {
        info.hwndFocus
    };
    system_caret(&info)
        .filter(is_in_window)
        .or_else(|| accessible_caret(focused).filter(is_in_window))
        .or_else(|| {
            let caret = if is_chromium(program) || is_chromium(focused) {
                accessible_caret(page_of(focused)?)
            } else {
                automation_caret()
            };
            caret.filter(is_in_window)
        })
}

fn window_area(window: HWND) -> Option<Rect> {
    let mut area = RECT::default();
    // SAFETY: `area` is a valid out pointer; a stale handle only makes the call fail.
    unsafe { GetWindowRect(window, &raw mut area) }.ok()?;
    Some(rect_from_win32(area))
}

/// A console has none, because Windows says that its window belongs to the program inside.
fn keyboard_of(program: HWND) -> Option<GUITHREADINFO> {
    // SAFETY: no process is asked for; a stale handle answers zero.
    let thread = unsafe { GetWindowThreadProcessId(program, None) };
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).ok()?,
        ..GUITHREADINFO::default()
    };
    // SAFETY: `info` has its size set and outlives the call.
    unsafe { GetGUIThreadInfo(thread, &raw mut info) }.ok()?;
    Some(info)
}

fn system_caret(info: &GUITHREADINFO) -> Option<Rect> {
    if info.hwndCaret.is_invalid() {
        return None;
    }
    let mut corner = POINT {
        x: info.rcCaret.left,
        y: info.rcCaret.top,
    };
    // SAFETY: `corner` is a valid in and out pointer; a stale handle only makes the call fail.
    unsafe { ClientToScreen(info.hwndCaret, &raw mut corner) }
        .ok()
        .ok()?;
    let size = rect_from_win32(info.rcCaret);
    Some(Rect {
        left: corner.x,
        top: corner.y,
        right: corner.x + size.width(),
        bottom: corner.y + size.height(),
    })
}

fn accessible_caret(window: HWND) -> Option<Rect> {
    let mut found = null_mut();
    // SAFETY: `found` is a valid out pointer for the interface asked for.
    unsafe {
        AccessibleObjectFromWindow(
            window,
            OBJID_CARET.0.cast_unsigned(),
            &IAccessible::IID,
            &raw mut found,
        )
    }
    .ok()?;
    if found.is_null() {
        return None;
    }
    // SAFETY: the call above gave us this reference to an `IAccessible`.
    let caret = unsafe { IAccessible::from_raw(found) };
    let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
    // SAFETY: the four numbers are valid out pointers and `caret` is live.
    unsafe {
        caret.accLocation(
            &raw mut left,
            &raw mut top,
            &raw mut width,
            &raw mut height,
            &VARIANT::from(0_i32),
        )
    }
    .ok()?;
    Some(Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

/// Asking these programs with UI Automation would turn on their whole accessibility, which makes
/// them slower.
fn is_chromium(window: HWND) -> bool {
    class_of(window).starts_with(CHROMIUM)
}

fn page_of(window: HWND) -> Option<HWND> {
    // SAFETY: the class name is a static string; a stale handle only makes the call fail.
    unsafe { FindWindowExW(Some(window), None, PAGE_CLASS, PCWSTR::null()) }.ok()
}

fn automation_caret() -> Option<Rect> {
    // SAFETY: COM is initialized on this thread and the class is an in-process server.
    let automation: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: `automation` is live; this only stores a number.
    unsafe { automation.SetConnectionTimeout(AUTOMATION_TIMEOUT_MS) }.ok()?;
    // SAFETY: as above.
    unsafe { automation.SetTransactionTimeout(AUTOMATION_TIMEOUT_MS) }.ok()?;
    // SAFETY: `automation` is live.
    let focused = unsafe { automation.GetFocusedElement() }.ok()?;
    let caret = caret_range(&focused)?;
    // SAFETY: `caret` is live and belongs to this thread.
    unsafe { caret.ExpandToEnclosingUnit(TextUnit_Character) }.ok()?;
    area_of(&caret).or_else(|| after_the_last_character(&caret))
}

fn caret_range(focused: &IUIAutomationElement) -> Option<IUIAutomationTextRange> {
    // SAFETY: `focused` is live and the id is the one of the interface.
    let with_caret: windows::core::Result<IUIAutomationTextPattern2> =
        unsafe { focused.GetCurrentPatternAs(UIA_TextPattern2Id) };
    let mut is_active = BOOL::default();
    // SAFETY: `text` is live and `is_active` is a valid out pointer.
    let caret = with_caret.and_then(|text| unsafe { text.GetCaretRange(&raw mut is_active) });
    caret.ok().or_else(|| selected_range(focused))
}

fn selected_range(focused: &IUIAutomationElement) -> Option<IUIAutomationTextRange> {
    // SAFETY: `focused` is live and the id is the one of the interface.
    let text: IUIAutomationTextPattern =
        unsafe { focused.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
    // SAFETY: `text` is live.
    let selected = unsafe { text.GetSelection() }.ok()?;
    // SAFETY: `selected` is live; without a selection the call only fails.
    unsafe { selected.GetElement(0) }.ok()
}

/// At the end of a text there is no character under the cursor.
fn after_the_last_character(caret: &IUIAutomationTextRange) -> Option<Rect> {
    // SAFETY: `caret` is live.
    unsafe { caret.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1) }
        .ok()?;
    let last = area_of(caret)?;
    Some(Rect {
        left: last.right,
        ..last
    })
}

/// The first line of the range.
fn area_of(range: &IUIAutomationTextRange) -> Option<Rect> {
    // SAFETY: `range` is live.
    let lines = unsafe { range.GetBoundingRectangles() }.ok()?;
    if lines.is_null() {
        return None;
    }
    let first = first_area(lines);
    // SAFETY: the array was given to us above and is not used after this.
    let _destroyed = unsafe { SafeArrayDestroy(lines) };
    first
}

/// Each area comes as its left, top, width and height.
#[expect(
    clippy::cast_possible_truncation,
    reason = "places on the screen are a few thousand pixels at most"
)]
fn first_area(numbers: *const SAFEARRAY) -> Option<Rect> {
    let mut area = [0.0_f64; 4];
    for (place, number) in (0..).zip(&mut area) {
        let number: *mut f64 = number;
        // SAFETY: the array holds doubles, `number` has room for one and a place that is not there
        // only makes the call fail.
        unsafe { SafeArrayGetElement(numbers, &raw const place, number.cast()) }.ok()?;
    }
    let [left, top, width, height] = area;
    Some(Rect {
        left: left.round() as i32,
        top: top.round() as i32,
        right: (left + width).round() as i32,
        bottom: (top + height).round() as i32,
    })
}
