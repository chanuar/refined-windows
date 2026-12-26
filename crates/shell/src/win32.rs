use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HBRUSH, HMONITOR, MONITORINFO};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowTextW, IDC_ARROW,
    LoadCursorW, MSG, RegisterClassW, SW_SHOWNORMAL, WNDCLASSW, WNDPROC,
};
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

use refined_windows_core::layout::Rect;

pub(crate) fn module_instance() -> Result<HINSTANCE> {
    // SAFETY: passing no module name returns the handle of the running executable.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }?;
    Ok(module.into())
}

pub(crate) fn register_class(
    instance: HINSTANCE,
    name: PCWSTR,
    procedure: WNDPROC,
    background: HBRUSH,
) -> Result<()> {
    // SAFETY: IDC_ARROW is a system cursor, loaded without a module handle.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }?;
    let class = WNDCLASSW {
        lpfnWndProc: procedure,
        hInstance: instance,
        lpszClassName: name,
        hCursor: cursor,
        hbrBackground: background,
        ..WNDCLASSW::default()
    };
    // SAFETY: `class` is fully initialized and its class name is a static string.
    if unsafe { RegisterClassW(&raw const class) } == 0 {
        return Err(Error::from_thread());
    }
    Ok(())
}

pub(crate) fn packed_point((x, y): (i32, i32)) -> LPARAM {
    let [x0, x1, ..] = x.to_le_bytes();
    let [y0, y1, ..] = y.to_le_bytes();
    let packed = i32::from_le_bytes([x0, x1, y0, y1]);
    LPARAM(isize::try_from(packed).unwrap_or_default())
}

pub(crate) fn run_message_loop() -> Result<()> {
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid MSG owned by this frame.
        match unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 {
            0 => return Ok(()),
            -1 => return Err(Error::from_thread()),
            _ => {}
        }
        // SAFETY: `message` was just filled in by GetMessageW.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

pub(crate) const WM_MOUSELEAVE: u32 = 0x02A3;

pub(crate) fn track_leave(hwnd: HWND) {
    let mut tracking = TRACKMOUSEEVENT {
        cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or_default(),
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `tracking` is fully initialised and `hwnd` is this thread's window.
    let _tracked = unsafe { TrackMouseEvent(&raw mut tracking) };
}

pub(crate) fn has_capture(window: HWND) -> bool {
    // SAFETY: GetCapture has no preconditions and may return a null handle.
    let captured = unsafe { GetCapture() };
    captured == window
}

pub(crate) fn release_capture(window: HWND) {
    if has_capture(window) {
        // SAFETY: the capture belongs to a window of this thread, checked above.
        let _released = unsafe { ReleaseCapture() };
    }
}

pub(crate) fn window_title(window: HWND) -> String {
    let mut title = [0u16; 256];
    // SAFETY: `title` is a writable buffer whose length is passed through the slice; a closed
    // window reads as empty.
    let length = unsafe { GetWindowTextW(window, &mut title) };
    String::from_utf16_lossy(&title[..usize::try_from(length).unwrap_or_default()])
}

pub(crate) fn is_foreground(window: HWND) -> bool {
    // SAFETY: GetForegroundWindow has no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    foreground == window
}

pub(crate) fn class_of(window: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: `class` is a writable buffer whose length is passed through the slice.
    let length = unsafe { GetClassNameW(window, &mut class) };
    String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or_default()])
}

pub(crate) fn monitor_rect(monitor: HMONITOR) -> Option<Rect> {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `info` has its size set and a stale monitor handle only makes the call fail.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .ok()
        .ok()?;
    Some(rect_from_win32(info.rcMonitor))
}

pub(crate) const fn rect_from_win32(rect: RECT) -> Rect {
    Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

pub(crate) const fn rect_to_win32(rect: Rect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

pub(crate) fn open_in_browser(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    // SAFETY: every string outlives the call and no window or parameters are passed.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
