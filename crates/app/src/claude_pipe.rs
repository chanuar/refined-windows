use std::hash::{DefaultHasher, Hash, Hasher};

use windows::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::core::{Error, HRESULT, HSTRING, Result};

use crate::kernel::{OwnedHandle, Waitable, manual_reset_event, wait_for_any};

pub(crate) const LONGEST_MESSAGE: usize = 1024 * 1024;
const BUFFER: u32 = 4096;

/// Each user of the PC has their own.
pub(crate) fn pipe_name() -> String {
    let mut hasher = DefaultHasher::new();
    std::env::var_os("LOCALAPPDATA").hash(&mut hasher);
    format!(r"\\.\pipe\refined-windows-claude-{:016x}", hasher.finish())
}

/// One end of the pipe, on the side of the bar.
pub(crate) struct Line(OwnedHandle);

enum Transfer {
    Done(usize),
    Interrupted,
}

impl Line {
    /// Only the first one of a program can be sure that no other program listens there.
    pub(crate) fn open(name: &str, is_first: bool) -> Result<Self> {
        let first = if is_first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            FILE_FLAGS_AND_ATTRIBUTES(0)
        };
        // SAFETY: the name is a NUL-terminated string that outlives the call. The default security
        // lets only this user write to it.
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(name),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                None,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(Error::from_thread());
        }
        Ok(Self(OwnedHandle::owning(handle)))
    }

    /// Answers false when it is time to stop.
    pub(crate) fn wait_for_a_hook(&self, stop: &OwnedHandle) -> Result<bool> {
        let connected = self.transfer(&[stop], |pipe, overlapped| {
            // SAFETY: `pipe` is open and `transfer` keeps `overlapped` until the call ends.
            unsafe { ConnectNamedPipe(pipe, Some(overlapped)) }
        });
        match connected {
            Ok(Transfer::Interrupted) => Ok(false),
            Err(error) if !came_early(&error) => Err(error),
            Ok(Transfer::Done(_)) | Err(_) => Ok(true),
        }
    }

    pub(crate) fn read_line(&self, stop: &OwnedHandle) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        let mut part = vec![0; usize::try_from(BUFFER).ok()?];
        while line.len() < LONGEST_MESSAGE {
            let Transfer::Done(count @ 1..) = self.read(&mut part, &[stop]).ok()? else {
                return None;
            };
            line.extend_from_slice(part.get(..count)?);
            if line.ends_with(b"\n") {
                return Some(line);
            }
        }
        None
    }

    /// Waits until the hook ends or there is an answer for it. Answers whether it ended.
    pub(crate) fn ends_before(&self, others: &[&dyn Waitable]) -> bool {
        !matches!(self.read(&mut [0], others), Ok(Transfer::Interrupted))
    }

    pub(crate) fn answer(&self, bytes: &[u8], stop: &OwnedHandle) -> Result<()> {
        self.transfer(&[stop], |pipe, overlapped| {
            // SAFETY: `pipe` is open, and `transfer` keeps `overlapped` until the call ends, which
            // is also before `bytes` ends.
            unsafe { WriteFile(pipe, Some(bytes), None, Some(overlapped)) }
        })?;
        // SAFETY: the pipe is open. It waits for the hook to read, or fails when it has ended.
        unsafe { FlushFileBuffers(self.0.raw_handle()) }
    }

    fn read(&self, part: &mut [u8], others: &[&dyn Waitable]) -> Result<Transfer> {
        self.transfer(others, |pipe, overlapped| {
            // SAFETY: `pipe` is open, and `transfer` keeps `overlapped` until the call ends, which
            // is also before `part` ends.
            unsafe { ReadFile(pipe, Some(part), None, Some(overlapped)) }
        })
    }

    /// Whatever it started has ended when it comes back, so nothing it uses is written later.
    fn transfer(
        &self,
        others: &[&dyn Waitable],
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Result<()>,
    ) -> Result<Transfer> {
        let done = manual_reset_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: done.raw_handle(),
            ..OVERLAPPED::default()
        };
        let pipe = self.0.raw_handle();
        let mut is_interrupted = false;
        match start(pipe, &raw mut overlapped) {
            Err(error) if error.code() == code_of(ERROR_IO_PENDING) => {
                let waited: Vec<&dyn Waitable> = std::iter::once(&done as &dyn Waitable)
                    .chain(others.iter().copied())
                    .collect();
                if wait_for_any(&waited) != Some(0) {
                    is_interrupted = true;
                    // SAFETY: `overlapped` belongs to a transfer that started on this pipe.
                    let _already_done = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                }
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        let mut count = 0;
        // SAFETY: both pointers outlive the call, which waits until the transfer is over.
        let ended =
            unsafe { GetOverlappedResult(pipe, &raw const overlapped, &raw mut count, true) };
        if is_interrupted && ended.is_err() {
            return Ok(Transfer::Interrupted);
        }
        ended?;
        Ok(Transfer::Done(usize::try_from(count).unwrap_or_default()))
    }
}

/// The hook was there before anyone waited for it, and maybe has ended too. What it wrote is still
/// in the pipe.
fn came_early(error: &Error) -> bool {
    [ERROR_PIPE_CONNECTED, ERROR_NO_DATA]
        .map(code_of)
        .contains(&error.code())
}

fn code_of(error: WIN32_ERROR) -> HRESULT {
    error.to_hresult()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_hook_that_has_ended_before_anyone_waits_is_heard() {
        let name = format!(
            r"\\.\pipe\refined-windows-test-early-{}",
            std::process::id()
        );
        let line = Line::open(&name, true).expect("a pipe");
        let mut hook = std::fs::OpenOptions::new()
            .write(true)
            .open(&name)
            .expect("the bar listens");
        hook.write_all(b"done\n").expect("written");
        drop(hook);
        let stop = manual_reset_event().expect("an event");
        assert!(line.wait_for_a_hook(&stop).expect("no failure"));
        assert_eq!(line.read_line(&stop).as_deref(), Some(b"done\n".as_slice()));
    }
}
