use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWLP_USERDATA, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    HWND_TOPMOST, IsWindow, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SetWindowLongPtrW, SetWindowPos,
    WM_NULL,
};
use windows::core::PCWSTR;

use refined_windows_core::freeze::{ANSWER_WITHIN, Probe, WindowsTaskbars};
use refined_windows_core::layout::Rect;

use crate::band_window;
use crate::control::WM_TASKBAR_SHOWN;
use crate::shell::CONTROL_CLASS;
use crate::taskbar::{show, windows_taskbars};
use crate::win32::rect_from_win32;

const TASKBAR_REPLACED: isize = 1;

pub(crate) fn mark_taskbar_replaced(control: HWND, replaced: bool) {
    let mark = if replaced { TASKBAR_REPLACED } else { 0 };
    // SAFETY: `control` is this thread's window, and its user data is only ever this plain number.
    let _previous = unsafe { SetWindowLongPtrW(control, GWLP_USERDATA, mark) };
}

fn replaces_taskbar(control: HWND) -> bool {
    // SAFETY: GetWindowLongPtrW only reads from the handle and returns 0 if it is stale.
    unsafe { GetWindowLongPtrW(control, GWLP_USERDATA) == TASKBAR_REPLACED }
}

#[derive(Debug, Clone, Copy)]
pub struct WatchedApp {
    process: u32,
}

impl WatchedApp {
    pub const fn new(process: u32) -> Self {
        Self { process }
    }

    pub fn probe(self) -> Probe {
        self.control().map_or(Probe::NothingToWatch, probe_window)
    }

    pub fn windows_taskbars() -> WindowsTaskbars {
        let shown: Vec<bool> = windows_taskbars().into_iter().map(is_shown).collect();
        WindowsTaskbars {
            any_shown: shown.contains(&true),
            any_hidden: shown.contains(&false),
        }
    }

    pub fn show_windows_taskbars(self) {
        let frozen_bands: Vec<Rect> = windows_of(self.process, band_window::CLASS_NAME)
            .into_iter()
            .filter(|&band| is_shown(band))
            .filter_map(rect_of)
            .collect();
        let taskbars = windows_taskbars();
        show(&taskbars);
        for taskbar in taskbars {
            let covered = rect_of(taskbar)
                .is_some_and(|rect| frozen_bands.iter().any(|band| band.overlaps(rect)));
            if covered {
                raise(taskbar);
            }
        }
    }

    pub fn ask_to_hide_windows_taskbars(self) {
        let Some(control) = self.control() else {
            return;
        };
        for taskbar in windows_taskbars().into_iter().filter(|&bar| is_shown(bar)) {
            let sender = WPARAM(taskbar.0 as usize);
            // SAFETY: the message carries a window handle by value, never a pointer.
            let _posted =
                unsafe { PostMessageW(Some(control), WM_TASKBAR_SHOWN, sender, LPARAM(0)) };
        }
    }

    fn control(self) -> Option<HWND> {
        windows_of(self.process, CONTROL_CLASS).into_iter().next()
    }
}

fn probe_window(control: HWND) -> Probe {
    if !replaces_taskbar(control) {
        return Probe::NothingToWatch;
    }
    if answers(control) {
        return Probe::Answered;
    }
    // SAFETY: IsWindow accepts any handle, also a stale one.
    if unsafe { IsWindow(Some(control)) }.as_bool() {
        Probe::Silent
    } else {
        Probe::NothingToWatch
    }
}

fn answers(window: HWND) -> bool {
    let timeout = u32::try_from(ANSWER_WITHIN.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: WM_NULL carries no data and its result is not requested.
    let answered = unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            timeout,
            None,
        )
    };
    answered.0 != 0
}

fn windows_of(process: u32, class: PCWSTR) -> Vec<HWND> {
    let mut found = Vec::new();
    let mut last = None;
    while let Some(window) = next_window(last, class) {
        if process_of(window) == process {
            found.push(window);
        }
        last = Some(window);
    }
    found
}

fn next_window(after: Option<HWND>, class: PCWSTR) -> Option<HWND> {
    // SAFETY: `class` is a static string, no window name is given, and `after` is either nothing
    // or a window found by the previous call; a stale one makes the call fail.
    unsafe { FindWindowExW(None, after, class, PCWSTR::null()) }.ok()
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a stale handle leaves it at zero.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    process
}

fn is_shown(window: HWND) -> bool {
    // SAFETY: IsWindowVisible only reads from the handle.
    unsafe { IsWindowVisible(window) }.as_bool()
}

fn rect_of(window: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; a stale handle makes the call fail.
    unsafe { GetWindowRect(window, &raw mut rect) }.ok()?;
    Some(rect_from_win32(rect))
}

fn raise(window: HWND) {
    let only_order = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: SetWindowPos only acts on the handle; a stale one makes it fail.
    let _raised = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, only_order) };
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, GW_HWNDPREV, GetWindow, MSG, PM_REMOVE,
        PeekMessageW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::w;

    use super::*;

    const CLASS: PCWSTR = w!("Static");

    fn invisible_window() -> HWND {
        // SAFETY: the class belongs to Windows and every pointer argument is null or static.
        unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                PCWSTR::null(),
                WS_POPUP,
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
        .expect("window")
    }

    fn destroy(window: HWND) {
        // SAFETY: the window was created by this thread and is not used afterwards.
        unsafe { DestroyWindow(window) }.expect("destroyed");
    }

    fn answer_messages() {
        let mut message = MSG::default();
        // SAFETY: `message` is a valid MSG owned by this frame.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: `message` was just filled in by PeekMessageW.
            unsafe { DispatchMessageW(&raw const message) };
        }
    }

    enum Order {
        Freeze(Receiver<()>),
        Close,
    }

    struct OtherThread {
        window: usize,
        orders: Sender<Order>,
        thread: JoinHandle<()>,
    }

    impl OtherThread {
        fn with_window(replaced: bool) -> Self {
            let (orders, inbox) = mpsc::channel();
            let (created, window) = mpsc::channel();
            let thread = thread::spawn(move || {
                let window = invisible_window();
                mark_taskbar_replaced(window, replaced);
                created.send(window.0 as usize).expect("announced");
                loop {
                    match inbox.recv_timeout(Duration::from_millis(5)) {
                        Ok(Order::Freeze(until)) => {
                            let _thawed = until.recv();
                        }
                        Ok(Order::Close) => break,
                        Err(_) => answer_messages(),
                    }
                }
                destroy(window);
            });
            Self {
                window: window.recv().expect("window"),
                orders,
                thread,
            }
        }

        fn window(&self) -> HWND {
            HWND(self.window as *mut _)
        }

        fn freeze(&self) -> Sender<()> {
            let (thaw, until) = mpsc::channel();
            self.orders.send(Order::Freeze(until)).expect("frozen");
            thaw
        }

        fn close(self) {
            self.orders.send(Order::Close).expect("closing");
            self.thread.join().expect("closed");
        }
    }

    fn eventually(window: HWND, expected: Probe) -> bool {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if probe_window(window) == expected {
                return true;
            }
        }
        false
    }

    #[test]
    fn a_frozen_window_is_silent_and_answers_once_it_thaws() {
        let app = OtherThread::with_window(true);
        assert!(eventually(app.window(), Probe::Answered));
        let thaw = app.freeze();
        assert!(eventually(app.window(), Probe::Silent));
        assert_eq!(probe_window(app.window()), Probe::Silent);
        drop(thaw);
        assert!(eventually(app.window(), Probe::Answered));
        app.close();
    }

    #[test]
    fn an_app_that_uses_the_windows_taskbar_is_not_watched_even_if_frozen() {
        let app = OtherThread::with_window(false);
        assert_eq!(probe_window(app.window()), Probe::NothingToWatch);
        let thaw = app.freeze();
        assert_eq!(probe_window(app.window()), Probe::NothingToWatch);
        drop(thaw);
        app.close();
    }

    #[test]
    fn a_closed_window_is_not_a_freeze() {
        let app = OtherThread::with_window(true);
        let window = app.window();
        app.close();
        assert_eq!(probe_window(window), Probe::NothingToWatch);
    }

    #[test]
    fn a_process_without_a_control_window_is_not_watched() {
        assert_eq!(
            WatchedApp::new(std::process::id()).probe(),
            Probe::NothingToWatch
        );
    }

    #[test]
    fn windows_are_found_by_class_and_process() {
        let window = invisible_window();
        assert!(windows_of(std::process::id(), CLASS).contains(&window));
        assert!(!windows_of(0, CLASS).contains(&window));
        destroy(window);
    }

    #[test]
    fn raising_puts_a_window_over_the_other_topmost_ones() {
        let taskbar = invisible_window();
        let frozen_band = invisible_window();
        raise(frozen_band);
        assert!(is_above(frozen_band, taskbar));
        raise(taskbar);
        assert!(is_above(taskbar, frozen_band));
        destroy(frozen_band);
        destroy(taskbar);
    }

    fn is_above(upper: HWND, lower: HWND) -> bool {
        let mut window = lower;
        // SAFETY: GetWindow only reads from the handle and fails at the top of the order.
        while let Ok(previous) = unsafe { GetWindow(window, GW_HWNDPREV) } {
            if previous == upper {
                return true;
            }
            window = previous;
        }
        false
    }
}
