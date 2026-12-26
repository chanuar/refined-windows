use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use refined_windows_core::debounce::{Debounce, Patience};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::SetTimer;

thread_local! {
    static WAITS: RefCell<HashMap<usize, Debounce>> = RefCell::new(HashMap::new());
}

pub(crate) fn request(control: HWND, timer: usize, patience: Patience) {
    let delay = with_wait(timer, |wait| wait.request(Instant::now(), patience));
    let Some(delay) = delay else {
        return;
    };
    let milliseconds = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `control` is this thread's window; setting a timer again only restarts it.
    if unsafe { SetTimer(Some(control), timer, milliseconds, None) } == 0 {
        finish(timer);
    }
}

pub(crate) fn finish(timer: usize) {
    with_wait(timer, Debounce::finish);
}

fn with_wait<T>(timer: usize, action: impl FnOnce(&mut Debounce) -> T) -> T {
    WAITS.with_borrow_mut(|waits| action(waits.entry(timer).or_default()))
}
