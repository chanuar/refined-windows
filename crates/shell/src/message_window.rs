use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW, GetMessageW, HWND_MESSAGE,
    MSG, PostMessageW, PostQuitMessage, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_DESTROY, WNDCLASSW,
};
use windows::core::{Error, PCWSTR, Result, w};

const CLASS_NAME: PCWSTR = w!("RefinedWindows.MessageWindow");

pub struct MessageWindow {
    _hwnd: HWND,
}

impl MessageWindow {
    pub fn create() -> Result<Self> {
        // SAFETY: passing no module name returns the handle of the running executable.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..WNDCLASSW::default()
        };
        // SAFETY: `class` is fully initialized and its class name is a static string.
        if unsafe { RegisterClassW(&raw const class) } == 0 {
            return Err(Error::from_thread());
        }
        // SAFETY: the class is registered above and every pointer argument is null or static.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                PCWSTR::null(),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        }?;
        Ok(Self { _hwnd: hwnd })
    }

    pub fn run(self) -> Result<()> {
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
}

pub fn ask_running_instance_to_quit() -> bool {
    // SAFETY: the class name is a static string and no window name is given.
    let Ok(hwnd) = (unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS_NAME, PCWSTR::null()) })
    else {
        return false;
    };
    // SAFETY: WM_CLOSE carries no pointers, so posting it to another process is sound.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DESTROY {
        // SAFETY: window procedures run on the thread that owns the message loop.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
