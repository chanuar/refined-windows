use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HBRUSH, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromRect, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetWindowTextW, IDC_ARROW, LoadCursorW, MSG, RegisterClassW, SM_CXDRAG, TranslateMessage,
    WNDCLASSW, WNDPROC,
};
use windows::core::{Error, PCWSTR, Result};

use refined_windows_core::layout::{Dpi, Rect};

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

/// The wheel reports a point of the screen; this carries the point of the window and the turn.
pub(crate) fn packed_wheel(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LPARAM {
    let (x, y) = client_point(lparam);
    let mut point = POINT { x, y };
    // SAFETY: `point` is a valid in/out pointer and `hwnd` is this thread's window.
    let _converted = unsafe { ScreenToClient(hwnd, &raw mut point) };
    let [x0, x1, y0, y1, ..] = packed_point((point.x, point.y)).0.to_le_bytes();
    let [_, _, turn0, turn1, ..] = wparam.0.to_le_bytes();
    LPARAM(isize::from_le_bytes([x0, x1, y0, y1, turn0, turn1, 0, 0]))
}

pub(crate) fn wheel_turn(packed: LPARAM) -> i32 {
    let [_, _, _, _, turn0, turn1, ..] = packed.0.to_le_bytes();
    i32::from(i16::from_le_bytes([turn0, turn1]))
}

pub(crate) fn client_point(lparam: LPARAM) -> (i32, i32) {
    let packed = lparam.0.to_le_bytes();
    let x = i16::from_le_bytes([packed[0], packed[1]]);
    let y = i16::from_le_bytes([packed[2], packed[3]]);
    (i32::from(x), i32::from(y))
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
        // SAFETY: `message` was just filled in by GetMessageW. The result only tells whether a
        // character message was posted.
        let _is_a_character = unsafe { TranslateMessage(&raw const message) };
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

pub(crate) fn left_button_down(keys: WPARAM) -> bool {
    u32::try_from(keys.0).is_ok_and(|keys| keys & MK_LBUTTON.0 != 0)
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

pub(crate) fn pointer_place() -> Option<Rect> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer owned by this frame.
    unsafe { GetCursorPos(&raw mut point) }.ok()?;
    Some(Rect {
        left: point.x,
        top: point.y,
        right: point.x,
        bottom: point.y,
    })
}

pub(crate) struct Screen {
    pub(crate) whole: Rect,
    /// Without the taskbar.
    pub(crate) work: Rect,
    pub(crate) dpi: Dpi,
}

pub(crate) fn screen_with(x: i32, y: i32) -> Option<Screen> {
    // SAFETY: MonitorFromPoint takes the point by value and always returns a monitor here.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let info = monitor_info(monitor)?;
    let (mut across, mut down) = (0, 0);
    // SAFETY: both numbers are valid out pointers owned by this frame.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut across, &raw mut down) }.ok()?;
    Some(Screen {
        whole: rect_from_win32(info.rcMonitor),
        work: rect_from_win32(info.rcWork),
        dpi: Dpi::new(across),
    })
}

pub(crate) fn monitor_rect(monitor: HMONITOR) -> Option<Rect> {
    monitor_info(monitor).map(|info| rect_from_win32(info.rcMonitor))
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `info` has its size set and a stale monitor handle only makes the call fail.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .ok()
        .ok()?;
    Some(info)
}

pub(crate) fn room_above(band: Rect) -> Option<i32> {
    let area = rect_to_win32(band);
    // SAFETY: MonitorFromRect only reads the rectangle and always returns a monitor here.
    let monitor = unsafe { MonitorFromRect(&raw const area, MONITOR_DEFAULTTONEAREST) };
    monitor_rect(monitor).map(|monitor| band.top - monitor.top)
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

pub(crate) fn drag_threshold(dpi: Dpi) -> u32 {
    // SAFETY: GetSystemMetricsForDpi only reads its arguments.
    let pixels = unsafe { GetSystemMetricsForDpi(SM_CXDRAG, dpi.value()) };
    u32::try_from(pixels).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_wheel_keeps_the_point_and_the_direction_of_the_turn() {
        let turned_down = WPARAM(usize::from((-120i16).cast_unsigned()) << 16);
        let packed = packed_wheel(HWND::default(), turned_down, packed_point((-300, 40)));
        assert_eq!(client_point(packed), (-300, 40));
        assert_eq!(wheel_turn(packed), -120);
    }
}
