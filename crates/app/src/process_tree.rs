use std::os::windows::io::AsRawHandle;
use std::process::Child;

use refined_windows_sources::ProcessTree;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::core::{PCWSTR, Result};

const ENDED_BY_THE_APP: u32 = 1;

pub(crate) struct JobObject(HANDLE);

// SAFETY: a job handle may be used and closed from any thread.
unsafe impl Send for JobObject {}

impl JobObject {
    /// Git Bash starts its programs outside a job that lets them leave.
    fn closed(child: &Child) -> Result<Self> {
        let job = Self::new()?;
        job.hold(child)?;
        Ok(job)
    }

    fn open(child: &Child) -> Result<Self> {
        let job = Self::new()?;
        job.let_children_leave()?;
        job.hold(child)?;
        Ok(job)
    }

    fn new() -> Result<Self> {
        // SAFETY: an unnamed job with default security needs no pointers.
        unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map(Self)
    }

    fn hold(&self, child: &Child) -> Result<()> {
        // SAFETY: the job handle is open and `child` keeps its process handle open.
        unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())) }
    }

    fn let_children_leave(&self) -> Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = u32::try_from(size_of_val(&limits)).unwrap_or_default();
        // SAFETY: `limits` outlives the call, `size` is its exact size and it is the structure
        // this information class expects.
        unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        }
    }
}

impl ProcessTree for JobObject {
    fn end(&self) {
        // SAFETY: the job handle is open for as long as `self`.
        let _ended = unsafe { TerminateJobObject(self.0, ENDED_BY_THE_APP) };
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        // SAFETY: the handle was created by this value and is closed only here.
        let _closed = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn tree_of(child: &Child) -> Option<Box<dyn ProcessTree>> {
    let job = JobObject::open(child).ok()?;
    Some(Box::new(job))
}

pub(crate) fn closed_tree_of(child: &Child) -> Option<Box<dyn ProcessTree>> {
    let job = JobObject::closed(child).ok()?;
    Some(Box::new(job))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[test]
    fn ending_the_tree_ends_the_programs_the_child_started() {
        let mut child = Command::new(r"C:\Windows\System32\cmd.exe")
            .raw_arg("/d /c set /p start= & ping -n 60 127.0.0.1 & rem")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("started");
        let tree = tree_of(&child).expect("job");
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(b"go\r\n").expect("written");
        let mut stdout = child.stdout.take().expect("stdout");
        let mut first_output = [0];
        stdout.read_exact(&mut first_output).expect("ping prints");

        tree.end();

        let (sender, closed) = mpsc::channel();
        std::thread::spawn(move || {
            stdout.read_to_end(&mut Vec::new()).ok();
            sender.send(()).ok();
        });
        let output_closed = closed.recv_timeout(Duration::from_secs(20));
        child.kill().ok();
        child.wait().expect("ended");
        assert_eq!(output_closed, Ok(()));
    }
}
