use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::control::WM_DOCK_CHANGED;

pub(crate) const WM_WAKE: u32 = WM_APP + 1;

#[derive(Debug, Clone, Copy)]
pub struct Notifier {
    control: usize,
}

impl Notifier {
    pub(crate) fn new(control: HWND) -> Self {
        Self {
            control: control.0 as usize,
        }
    }

    pub fn notify(&self) -> bool {
        let control = HWND(self.control as *mut _);
        // SAFETY: PostMessageW may be called from any thread, and WM_WAKE carries no pointers.
        unsafe { PostMessageW(Some(control), WM_WAKE, WPARAM(0), LPARAM(0)) }.is_ok()
    }

    pub fn dock_changed(&self) -> bool {
        let control = HWND(self.control as *mut _);
        // SAFETY: PostMessageW may be called from any thread, and WM_DOCK_CHANGED carries no
        // pointers.
        unsafe { PostMessageW(Some(control), WM_DOCK_CHANGED, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}
