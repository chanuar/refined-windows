use windows::Win32::Foundation::{HWND, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE,
    SW_SHOWNA, ShowWindow,
};
use windows::core::{PCWSTR, w};

use refined_windows_core::autohide::docked_at_bottom;
use refined_windows_core::layout::{Dpi, Rect};

use crate::hidden_icons::reveal_hidden_icons;
use crate::win32::{class_of, monitor_rect, rect_from_win32};

const PRIMARY_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_CLASS: &str = "Shell_SecondaryTrayWnd";

#[derive(Clone, Copy)]
pub(crate) struct Band {
    pub(crate) window: HWND,
    pub(crate) rect: Rect,
    pub(crate) dpi: Dpi,
    pub(crate) monitor: Rect,
}

impl Band {
    pub(crate) fn docked(self) -> Self {
        Self {
            rect: docked_at_bottom(self.rect, self.monitor),
            ..self
        }
    }
}

pub(crate) fn primary_band() -> Option<Band> {
    band_of(primary_taskbar()?)
}

pub(crate) fn secondary_bands() -> Vec<Band> {
    secondary_taskbars()
        .into_iter()
        .filter_map(band_of)
        .collect()
}

pub(crate) fn is_secondary_taskbar(window: HWND) -> bool {
    class_of(window) == SECONDARY_CLASS
}

fn band_of(taskbar: HWND) -> Option<Band> {
    let mut rect = RECT::default();
    // SAFETY: `taskbar` is a window handle and `rect` is a valid out pointer.
    unsafe { GetWindowRect(taskbar, &raw mut rect) }.ok()?;
    // SAFETY: GetDpiForWindow only reads from the handle and returns 0 if it is invalid.
    let dpi = unsafe { GetDpiForWindow(taskbar) };
    if dpi == 0 {
        return None;
    }
    let rect = rect_from_win32(rect);
    Some(Band {
        window: taskbar,
        rect,
        dpi: Dpi::new(dpi),
        monitor: monitor_with_top_of(rect)?,
    })
}

fn monitor_with_top_of(taskbar: Rect) -> Option<Rect> {
    let top = POINT {
        x: taskbar.center_x(),
        y: taskbar.top,
    };
    // SAFETY: MonitorFromPoint only reads the point and always returns a monitor here.
    monitor_rect(unsafe { MonitorFromPoint(top, MONITOR_DEFAULTTONEAREST) })
}

fn primary_taskbar() -> Option<HWND> {
    // SAFETY: the class name is a static string and no window name is given.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()
}

fn secondary_taskbars() -> Vec<HWND> {
    let mut taskbars = Vec::new();
    while let Some(taskbar) = next_secondary_taskbar(taskbars.last().copied()) {
        taskbars.push(taskbar);
    }
    taskbars
}

fn next_secondary_taskbar(after: Option<HWND>) -> Option<HWND> {
    // SAFETY: the class name is a static string, no window name is given, and `after` is either
    // nothing or a window found by the previous call.
    unsafe { FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) }.ok()
}

pub(crate) fn windows_taskbars() -> Vec<HWND> {
    primary_taskbar()
        .into_iter()
        .chain(secondary_taskbars())
        .collect()
}

fn is_taskbar(window: HWND) -> bool {
    let class = class_of(window);
    class == PRIMARY_CLASS || class == SECONDARY_CLASS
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
        if is_taskbar(self.window) {
            show(self.window);
        }
    }
}

pub fn restore_windows_taskbar() -> bool {
    secondary_taskbars().into_iter().for_each(show);
    primary_taskbar().is_some_and(|taskbar| {
        show(taskbar);
        is_visible(taskbar)
    })
}

pub(crate) fn windows_taskbar_is_shown() -> bool {
    primary_taskbar().is_some_and(is_visible)
}

fn is_visible(window: HWND) -> bool {
    // SAFETY: IsWindowVisible only reads from the handle.
    unsafe { IsWindowVisible(window) }.as_bool()
}

pub(crate) fn show(window: HWND) {
    // SAFETY: ShowWindow only acts on the handle; a stale one makes it fail.
    let _was_visible = unsafe { ShowWindow(window, SW_SHOWNA) };
    reveal_hidden_icons();
}
