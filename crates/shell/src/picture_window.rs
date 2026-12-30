use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{DKGRAY_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LWA_ALPHA, SetLayeredWindowAttributes,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::layout::Rect;

use crate::pill_window::set_window_attribute;
use crate::win32::register_class;

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Picture");

/// Holds the live picture of one window. Windows rounds its corners and gives it its shadow, which
/// a thumbnail inside another window cannot have. The pointer goes through it.
pub(crate) struct PictureWindow {
    hwnd: HWND,
    opacity: Cell<Option<u8>>,
}

impl PictureWindow {
    pub(crate) fn register(instance: HINSTANCE) -> Result<()> {
        // SAFETY: a stock brush always exists and is never released.
        let background = unsafe { GetStockObject(DKGRAY_BRUSH) };
        register_class(
            instance,
            CLASS_NAME,
            Some(picture_proc),
            HBRUSH(background.0),
        )
    }

    pub(crate) fn create(instance: HINSTANCE, owner: HWND, place: Rect) -> Result<Self> {
        // SAFETY: the class is registered by `register`, every pointer argument is null or static,
        // and `owner` is a window of this thread that stays below this one.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                place.left,
                place.top,
                place.width(),
                place.height(),
                Some(owner),
                None,
                Some(instance),
                None,
            )
        }?;
        let window = Self {
            hwnd,
            opacity: Cell::new(None),
        };
        set_window_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND)?;
        window.set_opacity(0.0);
        Ok(window)
    }

    pub(crate) const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn set_opacity(&self, opacity: f32) {
        let opacity = opacity_byte(opacity);
        if self.opacity.replace(Some(opacity)) == Some(opacity) {
            return;
        }
        // SAFETY: `hwnd` is a layered window owned by this thread.
        let _set =
            unsafe { SetLayeredWindowAttributes(self.hwnd, COLORREF(0), opacity, LWA_ALPHA) };
    }
}

impl Drop for PictureWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread; if its owner took it along, this fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the opacity is clamped to 0..=1 before scaling to a byte"
)]
fn opacity_byte(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8
}

extern "system" fn picture_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
