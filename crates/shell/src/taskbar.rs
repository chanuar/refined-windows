use windows::Win32::Foundation::{HWND, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, SW_HIDE, SW_SHOWNA, ShowWindow,
};
use windows::core::{PCWSTR, w};

use refined_windows_core::autohide::docked_at_bottom;
use refined_windows_core::layout::{Dpi, Rect};

use crate::win32::rect_from_win32;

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
    Some(Band {
        window: taskbar,
        rect: rect_from_win32(rect),
        dpi: Dpi::new(dpi),
        monitor: monitor_of(taskbar)?,
    })
}

fn monitor_of(window: HWND) -> Option<Rect> {
    // SAFETY: MonitorFromWindow only reads from the handle and always returns a monitor here.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `monitor` was just returned by MonitorFromWindow and `info` has its size set.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .ok()
        .ok()?;
    Some(rect_from_win32(info.rcMonitor))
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

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: `class` is a writable buffer whose length is passed through the slice.
    let length = unsafe { GetClassNameW(window, &mut class) };
    String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or_default()])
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
        // SAFETY: IsWindowVisible only reads from the handle.
        unsafe { IsWindowVisible(taskbar) }.as_bool()
    })
}

fn show(window: HWND) {
    // SAFETY: ShowWindow only acts on the handle; a stale one makes it fail.
    let _was_visible = unsafe { ShowWindow(window, SW_SHOWNA) };
}
