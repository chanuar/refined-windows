use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::{Result, w};

pub(crate) struct SingleInstance(HANDLE);

impl SingleInstance {
    pub(crate) fn acquire() -> Result<Option<Self>> {
        // SAFETY: the mutex name is a static string and default security is requested.
        let handle =
            unsafe { CreateMutexW(None, false, w!(r"Local\RefinedWindows.SingleInstance")) }?;
        let instance = Self(handle);
        // SAFETY: reads this thread's last error, set by the CreateMutexW call just above.
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        Ok((!already_running).then_some(instance))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed only here.
        let _closed = unsafe { CloseHandle(self.0) };
    }
}
