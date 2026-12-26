use windows::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowTextW, IDC_ARROW, LoadCursorW,
    MSG, RegisterClassW, SW_SHOWNORMAL, WNDCLASSW, WNDPROC,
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

pub(crate) const fn rect_from_win32(rect: RECT) -> Rect {
    Rect {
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
