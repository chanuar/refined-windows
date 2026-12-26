use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use refined_windows_core::layout::{Rect, touches_band};

use crate::win32::{class_of, rect_from_win32};

const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

struct Search {
    band: Rect,
    touching: bool,
}

pub(crate) fn any_window_touches(band: Rect) -> bool {
    let mut search = Search {
        band,
        touching: false,
    };
    // SAFETY: `search` outlives the enumeration, which calls `visit` synchronously on this thread.
    let _enumerated = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.touching
}

extern "system" fn visit(window: HWND, state: LPARAM) -> BOOL {
    // SAFETY: `state` is the `Search` passed by `any_window_touches`, alive for the whole call.
    let search = unsafe { &mut *(state.0 as *mut Search) };
    if is_app_window(window)
        && frame_of(window).is_some_and(|frame| touches_band(frame, search.band))
    {
        search.touching = true;
        return BOOL::from(false);
    }
    BOOL::from(true)
}

pub(crate) fn is_app_window(window: HWND) -> bool {
    // SAFETY: the handle comes from EnumWindows; a closed window makes these calls fail.
    let visible = unsafe { IsWindowVisible(window) }.as_bool();
    // SAFETY: as above.
    if !visible || unsafe { IsIconic(window) }.as_bool() || is_cloaked(window) {
        return false;
    }
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer for the call.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    if process == std::process::id() || is_shell_class(window) {
        return false;
    }
    // SAFETY: reading the extended style only queries the window.
    let style = u32::try_from(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) }.cast_unsigned())
        .unwrap_or_default();
    // SAFETY: GetWindow only queries the window.
    let owned = unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
    let tool = style & WS_EX_TOOLWINDOW.0 != 0;
    let app = style & WS_EX_APPWINDOW.0 != 0;
    let no_activate = style & WS_EX_NOACTIVATE.0 != 0;
    !tool && (app || (!owned && !no_activate))
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    dwm_attribute(window, DWMWA_CLOAKED, &mut cloaked) && cloaked != 0
}

fn frame_of(window: HWND) -> Option<Rect> {
    let mut frame = RECT::default();
    if dwm_attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame) {
        return Some(rect_from_win32(frame));
    }
    // SAFETY: `frame` is a valid out pointer for the call.
    unsafe { GetWindowRect(window, &raw mut frame) }.ok()?;
    Some(rect_from_win32(frame))
}

fn dwm_attribute<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &mut T) -> bool {
    let size = u32::try_from(size_of::<T>()).unwrap_or_default();
    // SAFETY: `value` points to a writable value of the size DWM expects for `attribute`.
    unsafe { DwmGetWindowAttribute(window, attribute, std::ptr::from_mut(value).cast(), size) }
        .is_ok()
}

fn is_shell_class(window: HWND) -> bool {
    SHELL_CLASSES.contains(&class_of(window).as_str())
}
