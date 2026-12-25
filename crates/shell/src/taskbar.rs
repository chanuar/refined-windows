use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
use windows::core::{PCWSTR, w};

use refined_windows_core::layout::{Dpi, Rect};

use crate::win32::rect_from_win32;

pub(crate) struct Band {
    pub(crate) window: HWND,
    pub(crate) rect: Rect,
    pub(crate) dpi: Dpi,
}

pub(crate) fn primary_band() -> Option<Band> {
    // SAFETY: the class name is a static string and no window name is given.
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    let mut rect = RECT::default();
    // SAFETY: `taskbar` is a window handle and `rect` is a valid out pointer.
    unsafe { GetWindowRect(taskbar, &raw mut rect) }.ok()?;
    // SAFETY: GetDpiForWindow only reads from the handle and returns 0 if it is invalid.
    let dpi = unsafe { GetDpiForWindow(taskbar) };
    (dpi != 0).then(|| Band {
        window: taskbar,
        rect: rect_from_win32(rect),
        dpi: Dpi::new(dpi),
    })
}
