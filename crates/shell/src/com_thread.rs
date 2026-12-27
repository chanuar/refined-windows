use std::io;
use std::thread;

use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};

/// What `work` creates must not outlive it, because COM ends right after.
pub fn start_com_thread(
    name: &str,
    apartment: COINIT,
    work: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            // SAFETY: COM is initialized once for this thread and uninitialized below, after
            // `work` and every COM object it used are gone.
            let initialized = unsafe { CoInitializeEx(None, apartment) }.is_ok();
            work();
            if initialized {
                // SAFETY: pairs with the successful CoInitializeEx above on this thread.
                unsafe { CoUninitialize() };
            }
        })
        .map(drop)
}
