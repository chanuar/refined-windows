use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Shell::{ABM_NEW, ABM_REMOVE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    IsWindowVisible, IsZoomed, WINDOW_LONG_PTR_INDEX, WM_APP, WS_CAPTION, WS_EX_TOPMOST,
};
use windows::core::BOOL;

use refined_windows_core::fullscreen::{self, Foreground, ScreenWindow, WindowKind};
use refined_windows_core::layout::Rect;

use crate::explorer_answers::Question;
use crate::win32::{class_of, monitor_rect, rect_from_win32};
use crate::window_contact::is_app_window;

pub(crate) const WM_APPBAR: u32 = WM_APP + 2;

const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];
const TASKBAR_CLASSES: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

pub(crate) struct Appbar {
    data: APPBARDATA,
}

impl Appbar {
    pub(crate) fn register(control: HWND) -> Option<Self> {
        let mut data = APPBARDATA {
            cbSize: u32::try_from(size_of::<APPBARDATA>()).ok()?,
            hWnd: control,
            uCallbackMessage: WM_APPBAR,
            ..APPBARDATA::default()
        };
        // SAFETY: `data` is a fully initialised APPBARDATA whose size is in `cbSize`. No position is
        // ever set, so the appbar reserves no screen space and only receives notifications.
        let registered = unsafe { SHAppBarMessage(ABM_NEW, &raw mut data) };
        (registered != 0).then_some(Self { data })
    }
}

impl Drop for Appbar {
    fn drop(&mut self) {
        // SAFETY: `data` is the same APPBARDATA that registered the appbar.
        let _removed = unsafe { SHAppBarMessage(ABM_REMOVE, &raw mut self.data) };
    }
}

pub(crate) fn hides_pills(monitor: Rect) -> bool {
    fullscreen::hides_pills(monitor, foreground(), front_to_back)
}

/// Whether the user is in a window of that monitor, like a game that covers it.
pub(crate) fn is_front_window_on(monitor: Rect) -> bool {
    foreground().is_some_and(|front| {
        front.window.monitor == monitor && front.window.kind != WindowKind::Desktop
    })
}

fn foreground() -> Option<Foreground> {
    // SAFETY: GetForegroundWindow has no preconditions and may return a null handle.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    Some(Foreground {
        window: describe(window)?,
        exclusive_fullscreen: Question::RunsInExclusiveFullscreen.last_answer(),
    })
}

fn front_to_back() -> Vec<ScreenWindow> {
    let mut windows: Vec<ScreenWindow> = Vec::new();
    // SAFETY: `collect` only runs during this call and receives a pointer to `windows`, which
    // outlives it.
    let _listed = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut windows) as isize)) };
    windows
}

extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
    // SAFETY: `windows` carries the pointer to the vector `front_to_back` passed to EnumWindows,
    // which is alive and not otherwise borrowed while the enumeration runs.
    let windows = unsafe { &mut *(windows.0 as *mut Vec<ScreenWindow>) };
    if is_shown_desktop(window) || is_app_window(window) {
        windows.extend(describe(window));
    }
    BOOL::from(true)
}

fn is_shown_desktop(window: HWND) -> bool {
    // SAFETY: IsWindowVisible only reads from the handle.
    let visible = unsafe { IsWindowVisible(window) }.as_bool();
    visible && DESKTOP_CLASSES.contains(&class_of(window).as_str())
}

fn describe(window: HWND) -> Option<ScreenWindow> {
    let mut rect = RECT::default();
    // SAFETY: `window` is a window handle and `rect` is a valid out pointer.
    unsafe { GetWindowRect(window, &raw mut rect) }.ok()?;
    // SAFETY: `window` is a window handle; MONITOR_DEFAULTTONEAREST always returns a monitor.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    Some(ScreenWindow {
        kind: kind_of(window),
        rect: rect_from_win32(rect),
        monitor: monitor_rect(monitor)?,
        always_on_top: has_style(window, GWL_EXSTYLE, WS_EX_TOPMOST.0),
    })
}

fn kind_of(window: HWND) -> WindowKind {
    let class = class_of(window);
    if DESKTOP_CLASSES.contains(&class.as_str()) {
        return WindowKind::Desktop;
    }
    if TASKBAR_CLASSES.contains(&class.as_str()) {
        return WindowKind::Taskbar;
    }
    // SAFETY: IsZoomed only reads from the window handle.
    let zoomed = unsafe { IsZoomed(window) }.as_bool();
    if zoomed && has_style(window, GWL_STYLE, WS_CAPTION.0) {
        WindowKind::Maximized
    } else {
        WindowKind::Other
    }
}

fn has_style(window: HWND, index: WINDOW_LONG_PTR_INDEX, flag: u32) -> bool {
    // SAFETY: GetWindowLongPtrW only reads from the window handle.
    let style = unsafe { GetWindowLongPtrW(window, index) };
    u32::try_from(style).is_ok_and(|style| style & flag == flag)
}
