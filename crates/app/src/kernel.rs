use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, INFINITE, SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS,
    WaitForMultipleObjects,
};
use windows::core::{PCWSTR, Result};

use refined_windows_core::time::Timestamp;

const SECONDS_FROM_1601_TO_1970: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;

pub(crate) struct OwnedHandle(HANDLE);

// SAFETY: kernel event and timer handles may be used and closed from any thread.
unsafe impl Send for OwnedHandle {}
// SAFETY: SetEvent, SetWaitableTimer and waits are thread-safe on the same handle.
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was created by this module and is closed only here.
        let _closed = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn manual_reset_event() -> Result<OwnedHandle> {
    // SAFETY: an unnamed event with default security, created non-signaled.
    let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
    Ok(OwnedHandle(handle))
}

pub(crate) fn waitable_timer() -> Result<OwnedHandle> {
    // SAFETY: an unnamed waitable timer with default security.
    let handle = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0) }?;
    Ok(OwnedHandle(handle))
}

pub(crate) fn signal(event: &OwnedHandle) -> Result<()> {
    // SAFETY: `event` is a live event handle.
    unsafe { SetEvent(event.0) }
}

pub(crate) fn arm_at(timer: &OwnedHandle, at: Timestamp) -> Result<()> {
    let due = absolute_filetime(at);
    // SAFETY: `timer` is a live waitable timer and `due` outlives the call; a positive due time
    // is absolute UTC, so the timer fires once on resume if the time passed during sleep.
    unsafe { SetWaitableTimer(timer.0, &raw const due, 0, None, None, false) }
}

pub(crate) enum Woken {
    First,
    Second,
}

pub(crate) fn wait_for_either(first: &OwnedHandle, second: &OwnedHandle) -> Option<Woken> {
    // SAFETY: both handles are alive for the whole wait.
    let result: WAIT_EVENT =
        unsafe { WaitForMultipleObjects(&[first.0, second.0], false, INFINITE) };
    match result.0.checked_sub(WAIT_OBJECT_0.0) {
        Some(0) => Some(Woken::First),
        Some(1) => Some(Woken::Second),
        _ => None,
    }
}

fn absolute_filetime(at: Timestamp) -> i64 {
    at.unix_seconds()
        .saturating_add(SECONDS_FROM_1601_TO_1970)
        .saturating_mul(FILETIME_TICKS_PER_SECOND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_epoch_is_the_known_filetime() {
        assert_eq!(
            absolute_filetime(Timestamp::from_unix_seconds(0)),
            116_444_736_000_000_000
        );
    }

    #[test]
    fn a_timer_in_the_past_fires_at_once() {
        let stop = manual_reset_event().expect("event");
        let timer = waitable_timer().expect("timer");
        arm_at(&timer, Timestamp::from_unix_seconds(1)).expect("armed");
        assert!(matches!(
            wait_for_either(&stop, &timer),
            Some(Woken::Second)
        ));
    }

    #[test]
    fn a_signaled_event_wakes_the_wait() {
        let stop = manual_reset_event().expect("event");
        let timer = waitable_timer().expect("timer");
        signal(&stop).expect("signaled");
        assert!(matches!(wait_for_either(&stop, &timer), Some(Woken::First)));
    }
}
