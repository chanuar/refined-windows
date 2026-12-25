use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENTPROC,
};
use windows::Win32::UI::Shell::{
    ABM_NEW, ABM_REMOVE, APPBARDATA, QUNS_RUNNING_D3D_FULL_SCREEN, SHAppBarMessage,
    SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, IsZoomed, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WS_CAPTION,
};

use refined_windows_core::fullscreen::{Foreground, WindowKind};

use crate::win32::rect_from_win32;

pub(crate) const WM_APPBAR: u32 = WM_APP + 2;

const DESKTOP_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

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

pub(crate) struct ForegroundHook(HWINEVENTHOOK);

impl ForegroundHook {
    pub(crate) fn install(callback: WINEVENTPROC) -> Option<Self> {
        // SAFETY: an out-of-context hook runs `callback` on this thread from its message loop,
        // and the hook is removed in Drop before the callback could be unloaded.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                callback,
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        (!hook.is_invalid()).then_some(Self(hook))
    }
}

impl Drop for ForegroundHook {
    fn drop(&mut self) {
        // SAFETY: the hook was installed by `install` and is removed only here.
        let _removed = unsafe { UnhookWinEvent(self.0) };
    }
}

pub(crate) fn foreground_hides_pills(taskbar: HWND) -> bool {
    foreground(taskbar).is_some_and(|foreground| foreground.hides_pills())
}

fn foreground(taskbar: HWND) -> Option<Foreground> {
    // SAFETY: GetForegroundWindow has no preconditions and may return a null handle.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    // SAFETY: `window` is a window handle; MONITOR_DEFAULTTONEAREST always returns a monitor.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    // SAFETY: as above, for the taskbar window.
    let band_monitor = unsafe { MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `monitor` was just returned by MonitorFromWindow and `info` has its size set.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .ok()
        .ok()?;
    let mut rect = RECT::default();
    // SAFETY: `window` is a window handle and `rect` is a valid out pointer.
    unsafe { GetWindowRect(window, &raw mut rect) }.ok()?;
    Some(Foreground {
        kind: kind_of(window),
        rect: rect_from_win32(rect),
        monitor: rect_from_win32(info.rcMonitor),
        on_band_monitor: monitor == band_monitor,
        exclusive_fullscreen: exclusive_fullscreen(),
    })
}

fn kind_of(window: HWND) -> WindowKind {
    let mut class = [0u16; 64];
    // SAFETY: `class` is a writable buffer and its length is passed through the slice.
    let length = unsafe { GetClassNameW(window, &mut class) };
    let class = String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or_default()]);
    if DESKTOP_CLASSES.contains(&class.as_str()) {
        return WindowKind::Desktop;
    }
    // SAFETY: IsZoomed only reads from the window handle.
    let zoomed = unsafe { IsZoomed(window) }.as_bool();
    // SAFETY: GetWindowLongPtrW only reads from the window handle.
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) };
    let has_caption = u32::try_from(style).is_ok_and(|style| style & WS_CAPTION.0 == WS_CAPTION.0);
    if zoomed && has_caption {
        WindowKind::Maximized
    } else {
        WindowKind::Other
    }
}

fn exclusive_fullscreen() -> bool {
    // SAFETY: SHQueryUserNotificationState has no preconditions.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}
