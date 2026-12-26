use windows::Win32::Foundation::{HWND, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, SW_SHOWNA,
    ShowWindow,
};
use windows::core::{PCWSTR, w};

use refined_windows_core::layout::{Dpi, Rect};

use crate::win32::rect_from_win32;

pub(crate) struct Band {
    pub(crate) window: HWND,
    pub(crate) rect: Rect,
    pub(crate) dpi: Dpi,
}

pub(crate) fn primary_band() -> Option<Band> {
    let taskbar = primary_taskbar()?;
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

fn primary_taskbar() -> Option<HWND> {
    // SAFETY: the class name is a static string and no window name is given.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()
}

pub(crate) struct HiddenTaskbar {
    window: HWND,
}

impl HiddenTaskbar {
    pub(crate) fn hide(window: HWND) -> Self {
        let hidden = Self { window };
        hidden.hide_again();
        hidden
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.window.0 as usize == wparam.0
    }

    pub(crate) fn hide_again(&self) {
        // SAFETY: IsWindowVisible and ShowWindow only act on the handle; a stale one makes them fail.
        if unsafe { IsWindowVisible(self.window) }.as_bool() {
            // SAFETY: as above.
            let _was_visible = unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }

    pub(crate) fn process(&self) -> u32 {
        let mut process = 0;
        // SAFETY: `process` is a valid out pointer; a stale handle leaves it at zero.
        unsafe { GetWindowThreadProcessId(self.window, Some(&raw mut process)) };
        process
    }
}

impl Drop for HiddenTaskbar {
    fn drop(&mut self) {
        show(self.window);
    }
}

pub fn restore_windows_taskbar() -> bool {
    primary_taskbar().is_some_and(|taskbar| {
        show(taskbar);
        // SAFETY: IsWindowVisible only reads from the handle.
        unsafe { IsWindowVisible(taskbar) }.as_bool()
    })
}

fn show(window: HWND) {
    // SAFETY: ShowWindow only acts on the handle; a stale one makes it fail.
    let _was_visible = unsafe { ShowWindow(window, SW_SHOWNA) };
}
