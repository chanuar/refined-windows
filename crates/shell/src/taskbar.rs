use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNA, ShowWindowAsync,
};
use windows::core::{PCWSTR, w};

use refined_windows_core::autohide::docked_at_bottom;
use refined_windows_core::layout::{Dpi, Rect};

use crate::hidden_icons::reveal_hidden_icons;
use crate::win32::{class_of, monitor_rect, rect_from_win32};

const PRIMARY_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_CLASS: &str = "Shell_SecondaryTrayWnd";
const LONGEST_SHOW: Duration = Duration::from_secs(2);
const BETWEEN_LOOKS: Duration = Duration::from_millis(5);

static HIDDEN_BY_THIS_APP: AtomicUsize = AtomicUsize::new(0);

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
        HIDDEN_BY_THIS_APP.fetch_add(1, Ordering::SeqCst);
        // It may be out of sight and about to be shown, so this asks in any case.
        ask(window, SW_HIDE);
        Self { window }
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.window.0 as usize == wparam.0
    }

    pub(crate) fn hide_again(&self) {
        if is_visible(self.window) {
            ask(self.window, SW_HIDE);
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
        HIDDEN_BY_THIS_APP.fetch_sub(1, Ordering::SeqCst);
        if is_taskbar(self.window) {
            ask(self.window, SW_SHOWNA);
            reveal_hidden_icons();
        }
    }
}

pub fn restore_windows_taskbar() -> bool {
    show(&windows_taskbars());
    windows_taskbar_is_shown()
}

pub(crate) fn windows_taskbar_is_shown() -> bool {
    primary_taskbar().is_some_and(is_visible)
}

/// It may take Explorer a while to show it.
pub(crate) fn windows_taskbar_comes_back() -> bool {
    HIDDEN_BY_THIS_APP.load(Ordering::SeqCst) == 0 || windows_taskbar_is_shown()
}

fn is_visible(window: HWND) -> bool {
    // SAFETY: IsWindowVisible only reads from the handle.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// Waits for Explorer, but not if it hangs. What was asked of it is still done when it answers.
pub(crate) fn show(taskbars: &[HWND]) {
    for &taskbar in taskbars {
        ask(taskbar, SW_SHOWNA);
    }
    let asked_at = Instant::now();
    while !taskbars.iter().copied().all(is_visible) && asked_at.elapsed() < LONGEST_SHOW {
        thread::sleep(BETWEEN_LOOKS);
    }
    reveal_hidden_icons();
}

/// Explorer does it when it can, in the order in which every process asked.
fn ask(window: HWND, command: SHOW_WINDOW_CMD) {
    // SAFETY: ShowWindowAsync only acts on the handle; a stale one makes it fail.
    let _asked = unsafe { ShowWindowAsync(window, command) };
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    use super::*;

    /// Answers nothing until it is told to go on, and then tells whether it ended up visible.
    struct BusyWindow {
        window: HWND,
        go_on: mpsc::Sender<()>,
        owner: JoinHandle<bool>,
    }

    impl BusyWindow {
        fn new() -> Self {
            let (created, window) = mpsc::channel();
            let (go_on, until) = mpsc::channel();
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
                created.send(window.0 as usize).expect("listening");
                until.recv().expect("told to go on");
                let mut message = MSG::default();
                // SAFETY: `message` is a valid out pointer; this also does what others asked.
                while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {}
                let is_shown = is_visible(window);
                // SAFETY: the window belongs to this thread.
                unsafe { DestroyWindow(window) }.expect("destroyed");
                is_shown
            });
            Self {
                window: HWND(window.recv().expect("created") as *mut _),
                go_on,
                owner,
            }
        }

        fn shown_at_the_end(self) -> bool {
            self.go_on.send(()).expect("waiting");
            self.owner.join().expect("owner")
        }
    }

    #[test]
    #[ignore = "shows a window without size"]
    fn a_taskbar_that_does_not_answer_is_hidden_later_without_waiting() {
        let busy = BusyWindow::new();
        let asked_at = Instant::now();
        let hidden = HiddenTaskbar::hide(busy.window);
        hidden.hide_again();
        assert!(asked_at.elapsed() < Duration::from_millis(100));
        assert!(is_visible(busy.window));
        assert!(!busy.shown_at_the_end());
    }

    #[test]
    #[ignore = "shows a window without size"]
    fn a_taskbar_that_did_not_answer_ends_as_it_was_last_asked() {
        for (last, is_shown) in [(SW_SHOWNA, true), (SW_HIDE, false)] {
            let busy = BusyWindow::new();
            for command in [SW_HIDE, SW_SHOWNA, SW_HIDE, last] {
                ask(busy.window, command);
            }
            assert_eq!(busy.shown_at_the_end(), is_shown);
        }
    }

    #[test]
    #[ignore = "shows a window without size"]
    fn hiding_again_counts_while_it_was_about_to_be_shown() {
        let busy = BusyWindow::new();
        ask(busy.window, SW_HIDE);
        ask(busy.window, SW_SHOWNA);
        let _hidden = HiddenTaskbar::hide(busy.window);
        assert!(!busy.shown_at_the_end());
    }
}
