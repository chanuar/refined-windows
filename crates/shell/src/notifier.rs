use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::control::{WM_CARET_ANSWER, WM_DOCK_CHANGED, WM_PASTED};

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
        self.post(WM_WAKE)
    }

    pub fn dock_changed(&self) -> bool {
        self.post(WM_DOCK_CHANGED)
    }

    pub(crate) fn text_pasted(self) -> bool {
        self.post(WM_PASTED)
    }

    pub(crate) fn caret_answered(self) -> bool {
        self.post(WM_CARET_ANSWER)
    }

    fn post(self, message: u32) -> bool {
        let control = HWND(self.control as *mut _);
        // SAFETY: PostMessageW may be called from any thread, and these messages carry no
        // pointers.
        unsafe { PostMessageW(Some(control), message, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}
