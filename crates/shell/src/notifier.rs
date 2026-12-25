use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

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
}

pub struct Labels<'a> {
    texts: &'a mut [String],
    changed: bool,
}

impl<'a> Labels<'a> {
    pub(crate) const fn new(texts: &'a mut [String]) -> Self {
        Self {
            texts,
            changed: false,
        }
    }

    pub fn set(&mut self, pill: usize, text: &str) {
        if let Some(current) = self.texts.get_mut(pill)
            && current != text
        {
            text.clone_into(current);
            self.changed = true;
        }
    }

    pub(crate) const fn changed(&self) -> bool {
        self.changed
    }
}
