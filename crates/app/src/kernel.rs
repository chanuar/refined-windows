use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, Result};

use refined_windows_core::time::Timestamp;

const SECONDS_FROM_1601_TO_1970: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;
const NANOSECONDS_PER_FILETIME_TICK: u128 = 100;

pub(crate) trait Waitable {
    fn raw_handle(&self) -> HANDLE;
}

pub(crate) struct OwnedHandle(HANDLE);

// SAFETY: kernel event and timer handles may be used and closed from any thread.
unsafe impl Send for OwnedHandle {}
// SAFETY: SetEvent, SetWaitableTimer and waits are thread-safe on the same handle.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// The handle must be open, and nothing else may close it.
    pub(crate) const fn owning(handle: HANDLE) -> Self {
        Self(handle)
    }
}

impl Waitable for OwnedHandle {
    fn raw_handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was created by this module and is closed only here.
        let _closed = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) struct FolderWatch(HANDLE);

// SAFETY: change notification handles may be waited on, re-armed and closed from any thread.
unsafe impl Send for FolderWatch {}

impl FolderWatch {
    pub(crate) fn tree(folder: &Path) -> Result<Self> {
        let path = HSTRING::from(folder.as_os_str());
        let changes = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME;
        // SAFETY: `path` is a NUL-terminated wide string that outlives the call.
        let handle = unsafe { FindFirstChangeNotificationW(&path, true, changes) }?;
        Ok(Self(handle))
    }

    pub(crate) fn rearm(&self) -> Result<()> {
        // SAFETY: `self.0` is a live change notification handle owned by this value.
        unsafe { FindNextChangeNotification(self.0) }
    }
}

impl Waitable for FolderWatch {
    fn raw_handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        // SAFETY: the handle came from FindFirstChangeNotificationW and is closed only here.
        let _closed = unsafe { FindCloseChangeNotification(self.0) };
    }
}

pub(crate) fn manual_reset_event() -> Result<OwnedHandle> {
    // SAFETY: an unnamed event with default security, created non-signaled.
    let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
    Ok(OwnedHandle(handle))
}

/// It is signaled when the process ends.
pub(crate) fn process(id: u32) -> Result<OwnedHandle> {
    // SAFETY: the call takes no pointers.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id) }?;
    Ok(OwnedHandle(handle))
}

/// To ask about it, also when it has more rights than this one.
pub(crate) fn process_to_ask(id: u32) -> Result<OwnedHandle> {
    // SAFETY: the call takes no pointers.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }?;
    Ok(OwnedHandle(handle))
}

pub(crate) fn ends_within(object: &OwnedHandle, wait: Duration) -> bool {
    let milliseconds = u32::try_from(wait.as_millis()).unwrap_or(INFINITE);
    // SAFETY: the handle belongs to an object borrowed for the whole wait.
    unsafe { WaitForSingleObject(object.0, milliseconds) == WAIT_OBJECT_0 }
}

pub(crate) fn auto_reset_event() -> Result<OwnedHandle> {
    // SAFETY: an unnamed event with default security, created non-signaled.
    let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }?;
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

pub(crate) fn arm_after(timer: &OwnedHandle, delay: Duration) -> Result<()> {
    let due = relative_filetime(delay);
    // SAFETY: `timer` is a live waitable timer and `due` outlives the call; a negative due time
    // is relative to now.
    unsafe { SetWaitableTimer(timer.0, &raw const due, 0, None, None, false) }
}

pub(crate) fn wait_for_any(objects: &[&dyn Waitable]) -> Option<usize> {
    let handles: Vec<HANDLE> = objects.iter().map(|object| object.raw_handle()).collect();
    // SAFETY: every handle belongs to an object borrowed for the whole wait.
    let result: WAIT_EVENT = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
    let index = usize::try_from(result.0.checked_sub(WAIT_OBJECT_0.0)?).ok()?;
    (index < handles.len()).then_some(index)
}

fn absolute_filetime(at: Timestamp) -> i64 {
    at.unix_seconds()
        .saturating_add(SECONDS_FROM_1601_TO_1970)
        .saturating_mul(FILETIME_TICKS_PER_SECOND)
}

fn relative_filetime(delay: Duration) -> i64 {
    let ticks = (delay.as_nanos() / NANOSECONDS_PER_FILETIME_TICK).max(1);
    i64::try_from(ticks).map_or(i64::MIN, |ticks| -ticks)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    const STOP: usize = 0;
    const TIMER: usize = 1;

    fn is_signaled_within(object: &dyn Waitable, milliseconds: u32) -> bool {
        // SAFETY: the handle belongs to an object borrowed for the whole wait.
        let result = unsafe { WaitForSingleObject(object.raw_handle(), milliseconds) };
        result == WAIT_OBJECT_0
    }

    struct TempFolder(PathBuf);

    impl Drop for TempFolder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn temp_folder(name: &str) -> TempFolder {
        let path = std::env::temp_dir().join(format!(
            "refined-windows-kernel-{name}-{}",
            std::process::id()
        ));
        fs::remove_dir_all(&path).ok();
        fs::create_dir_all(path.join("2030").join("03")).expect("temp folder");
        TempFolder(path)
    }

    #[test]
    fn unix_epoch_is_the_known_filetime() {
        assert_eq!(
            absolute_filetime(Timestamp::from_unix_seconds(0)),
            116_444_736_000_000_000
        );
    }

    #[test]
    fn relative_due_times_are_negative_ticks() {
        assert_eq!(relative_filetime(Duration::from_secs(2)), -20_000_000);
        assert_eq!(relative_filetime(Duration::ZERO), -1);
        assert_eq!(relative_filetime(Duration::MAX), i64::MIN);
    }

    #[test]
    fn a_timer_in_the_past_fires_at_once() {
        let stop = manual_reset_event().expect("event");
        let timer = waitable_timer().expect("timer");
        arm_at(&timer, Timestamp::from_unix_seconds(1)).expect("armed");
        assert_eq!(wait_for_any(&[&stop, &timer]), Some(TIMER));
    }

    #[test]
    fn a_relative_timer_fires_after_its_delay() {
        let stop = manual_reset_event().expect("event");
        let timer = waitable_timer().expect("timer");
        arm_after(&timer, Duration::from_millis(30)).expect("armed");
        assert!(!is_signaled_within(&timer, 0));
        assert_eq!(wait_for_any(&[&stop, &timer]), Some(TIMER));
    }

    #[test]
    fn a_signaled_event_wakes_the_wait() {
        let stop = manual_reset_event().expect("event");
        let timer = waitable_timer().expect("timer");
        signal(&stop).expect("signaled");
        assert_eq!(wait_for_any(&[&stop, &timer]), Some(STOP));
    }

    #[test]
    fn a_folder_watch_sees_new_and_appended_files_in_subfolders() {
        let folder = temp_folder("watch");
        let watch = FolderWatch::tree(&folder.0).expect("watch");
        assert!(!is_signaled_within(&watch, 0));

        let file = folder.0.join("2030").join("03").join("session.jsonl");
        fs::write(&file, b"{}\n").expect("new file");
        assert!(is_signaled_within(&watch, 2_000));

        watch.rearm().expect("rearmed");
        while is_signaled_within(&watch, 200) {
            watch.rearm().expect("rearmed");
        }
        let mut appender = OpenOptions::new()
            .append(true)
            .open(&file)
            .expect("open for append");
        appender.write_all(b"{}\n").expect("appended");
        drop(appender);
        assert!(is_signaled_within(&watch, 2_000));
    }

    #[test]
    fn watching_a_missing_folder_fails() {
        let folder = temp_folder("missing");
        assert!(FolderWatch::tree(&folder.0.join("absent")).is_err());
    }
}
