use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST, IsWindow, MA_NOACTIVATE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    SetWindowTextW, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use refined_windows_core::layout::Rect;

use crate::win32::register_class;

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Pill");
const PLACEHOLDER_FILL: COLORREF = COLORREF(0x0024_2220);

pub(crate) struct PillWindow {
    hwnd: HWND,
    shown_at: Option<Rect>,
}

impl PillWindow {
    pub(crate) fn register(instance: HINSTANCE) -> Result<()> {
        // SAFETY: creating a solid brush has no preconditions; it lives as long as the class.
        let fill = unsafe { CreateSolidBrush(PLACEHOLDER_FILL) };
        register_class(instance, CLASS_NAME, Some(pill_proc), fill)
    }

    pub(crate) fn create(instance: HINSTANCE, taskbar: HWND) -> Result<Self> {
        // SAFETY: the class is registered by `register`, every pointer argument is null or static,
        // and owning the window by the taskbar keeps it above the taskbar in z-order.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(taskbar),
                None,
                Some(instance),
                None,
            )
        }?;
        let corners = DWMWCP_ROUND;
        // SAFETY: the attribute value is a DWM_WINDOW_CORNER_PREFERENCE that outlives the call,
        // and its exact size is passed.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                u32::try_from(size_of::<DWM_WINDOW_CORNER_PREFERENCE>())?,
            )
        }?;
        Ok(Self {
            hwnd,
            shown_at: None,
        })
    }

    pub(crate) fn show_at(&mut self, rect: Rect) {
        if self.shown_at == Some(rect) {
            return;
        }
        // SAFETY: `hwnd` is a window owned by this thread.
        let moved = unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        self.shown_at = moved.is_ok().then_some(rect);
    }

    pub(crate) fn set_label(&self, text: &str) {
        // SAFETY: `hwnd` is a window owned by this thread and the text is copied during the call.
        let _set = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(text)) };
    }

    pub(crate) fn is_alive(&self) -> bool {
        // SAFETY: IsWindow only checks the handle; the system destroys owned windows with the taskbar.
        unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
    }

    pub(crate) fn hide(&mut self) {
        if self.shown_at.is_none() {
            return;
        }
        // SAFETY: `hwnd` is a window owned by this thread.
        let _hidden = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW,
            )
        };
        self.shown_at = None;
    }
}

impl Drop for PillWindow {
    fn drop(&mut self) {
        if self.is_alive() {
            // SAFETY: the window was created by this thread and is still alive.
            let _destroyed = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

extern "system" fn pill_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default());
    }
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
