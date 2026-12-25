use std::{ffi::c_void, ptr::NonNull};

use windows::Win32::Networking::WinHttp::WinHttpCloseHandle;

use crate::error::{NetError, Step};

pub(crate) struct InternetHandle(NonNull<c_void>);

impl InternetHandle {
    pub(crate) fn from_raw(raw: *mut c_void, step: Step) -> Result<Self, NetError> {
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| NetError::last_win32(step))
    }

    pub(crate) const fn as_raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

// SAFETY: WinHTTP handles are not tied to the thread that opened them, and the handle is only
// closed by the single owner in `Drop`.
unsafe impl Send for InternetHandle {}

impl Drop for InternetHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by a WinHTTP open call, is owned only by this value and
        // is closed exactly once, here.
        let closed = unsafe { WinHttpCloseHandle(self.as_raw()) };
        drop(closed);
    }
}
