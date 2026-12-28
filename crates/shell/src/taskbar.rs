use windows::Win32::Foundation::{HWND, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, GetWindowThreadProcessId, IsHungAppWindow,
    IsWindowVisible, SW_HIDE, SW_SHOWNA, ShowWindow,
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

    /// Hiding waits for Explorer, so while it hangs its taskbar stays in sight. The full check
    /// tries again.
    pub(crate) fn hide_again(&self) {
        // SAFETY: IsHungAppWindow only reads from the handle.
        let hung = unsafe { IsHungAppWindow(self.window) }.as_bool();
        if is_visible(self.window) && !hung {
            // SAFETY: ShowWindow only acts on the handle; a stale one makes it fail.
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    use super::*;

    fn window_that_hangs(busy: Duration) -> (HWND, JoinHandle<()>) {
        let (sender, window) = mpsc::channel();
        let owner = thread::spawn(move || {
            // SAFETY: STATIC is a class of Windows and every pointer argument is null or static.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    PCWSTR::null(),
                    WS_POPUP | WS_VISIBLE,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("window");
            sender.send(window.0 as usize).expect("listening");
            thread::sleep(busy);
            let mut message = MSG::default();
            // SAFETY: `message` is a valid out pointer; this also answers what others sent.
            while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {}
            // SAFETY: the window belongs to this thread.
            unsafe { DestroyWindow(window) }.expect("destroyed");
        });
        let window = window.recv().expect("created");
        (HWND(window as *mut _), owner)
    }

    #[test]
    #[ignore = "hangs a window without size for ten seconds"]
    fn a_taskbar_that_hangs_is_left_in_sight_without_waiting() {
        let (window, owner) = window_that_hangs(Duration::from_secs(10));
        thread::sleep(Duration::from_secs(8));
        let hidden = HiddenTaskbar { window };
        let asked_at = Instant::now();
        hidden.hide_again();
        assert!(asked_at.elapsed() < Duration::from_millis(100));
        assert!(is_visible(window));
        owner.join().expect("owner");
    }

    #[test]
    #[ignore = "shows a window without size for two seconds"]
    fn a_taskbar_that_answers_late_is_hidden() {
        let (window, owner) = window_that_hangs(Duration::from_secs(2));
        let hidden = HiddenTaskbar { window };
        let asked_at = Instant::now();
        hidden.hide_again();
        assert!(asked_at.elapsed() > Duration::from_secs(1));
        owner.join().expect("owner");
    }
}
