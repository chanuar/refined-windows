use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);
const EXIT_GRACE: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT: u64 = 1024 * 1024;

static CHILDREN: Children = Children::new();

pub fn stop_children() {
    CHILDREN.stop_all();
}

pub(crate) fn spawn(command: &mut Command) -> io::Result<RunningChild<'static>> {
    CHILDREN.spawn(command)
}

struct Children(Mutex<Registry>);

struct Registry {
    closing: bool,
    running: Vec<Arc<Mutex<Child>>>,
}

impl Children {
    const fn new() -> Self {
        Self(Mutex::new(Registry {
            closing: false,
            running: Vec::new(),
        }))
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spawn(&self, command: &mut Command) -> io::Result<RunningChild<'_>> {
        let mut registry = self.registry();
        if registry.closing {
            return Err(io::Error::other("the app is closing"));
        }
        let child = Arc::new(Mutex::new(command.spawn()?));
        registry.running.push(Arc::clone(&child));
        Ok(RunningChild {
            child,
            children: self,
        })
    }

    fn stop_all(&self) {
        let mut registry = self.registry();
        registry.closing = true;
        for child in &registry.running {
            lock(child).kill().ok();
        }
    }
}

pub(crate) struct RunningChild<'a> {
    child: Arc<Mutex<Child>>,
    children: &'a Children,
}

impl RunningChild<'_> {
    pub(crate) fn take_stdin(&self) -> Option<ChildStdin> {
        lock(&self.child).stdin.take()
    }

    pub(crate) fn take_stdout(&self) -> Option<ChildStdout> {
        lock(&self.child).stdout.take()
    }

    pub(crate) fn shut_down(&self, grace: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = lock(&self.child).try_wait() {
                return Some(status);
            }
            thread::sleep(EXIT_POLL_INTERVAL);
        }
        let mut child = lock(&self.child);
        child.kill().ok();
        child.wait().ok()
    }
}

impl Drop for RunningChild<'_> {
    fn drop(&mut self) {
        self.children
            .registry()
            .running
            .retain(|running| !Arc::ptr_eq(running, &self.child));
    }
}

fn lock(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) enum CaptureError {
    Spawn(io::Error),
    Output(io::Error),
    TimedOut,
}

#[derive(Debug)]
pub(crate) struct Captured {
    pub(crate) bytes: Vec<u8>,
    pub(crate) succeeded: bool,
}

pub(crate) fn capture_output(
    mut command: Command,
    timeout: Duration,
) -> Result<Captured, CaptureError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    let child = spawn(&mut command).map_err(CaptureError::Spawn)?;
    let output = output_before_deadline(&child, timeout);
    let grace = match output {
        Err(CaptureError::TimedOut) => Duration::ZERO,
        _ => EXIT_GRACE,
    };
    let status = child.shut_down(grace);
    output.map(|bytes| Captured {
        bytes,
        succeeded: status.is_some_and(|status| status.success()),
    })
}

fn output_before_deadline(
    child: &RunningChild<'_>,
    timeout: Duration,
) -> Result<Vec<u8>, CaptureError> {
    let Some(stdout) = child.take_stdout() else {
        return Err(CaptureError::Spawn(io::Error::other(
            "the output pipe was not created",
        )));
    };
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("child-output".to_owned())
        .spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout
                .take(OUTPUT_LIMIT)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            sender.send(read).ok();
        })
        .map_err(CaptureError::Spawn)?;
    match receiver.recv_timeout(timeout) {
        Ok(read) => read.map_err(CaptureError::Output),
        Err(RecvTimeoutError::Timeout) => Err(CaptureError::TimedOut),
        Err(RecvTimeoutError::Disconnected) => Err(CaptureError::Output(io::Error::other(
            "the output reader stopped",
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(script: &str) -> Command {
        let mut command = Command::new(r"C:\Windows\System32\cmd.exe");
        command.args(["/d", "/c", script]);
        command
    }

    #[test]
    fn a_program_that_never_answers_times_out_and_is_killed() {
        let mut slow = Command::new(r"C:\Windows\System32\PING.EXE");
        slow.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        let outcome = capture_output(slow, Duration::from_millis(300));
        assert!(matches!(outcome, Err(CaptureError::TimedOut)));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_whole_output_of_a_finished_program_is_captured() {
        let captured = capture_output(cmd("echo usage"), Duration::from_secs(5)).expect("output");
        assert_eq!(String::from_utf8_lossy(&captured.bytes).trim(), "usage");
        assert!(captured.succeeded);
    }

    #[test]
    fn a_failing_program_is_reported_as_failed() {
        let captured = capture_output(cmd("exit 1"), Duration::from_secs(5)).expect("output");
        assert!(!captured.succeeded);
    }

    #[test]
    fn closing_ends_running_children_and_starts_no_more() {
        let children = Children::new();
        let ping = || {
            let mut slow = Command::new(r"C:\Windows\System32\PING.EXE");
            slow.args(["-n", "30", "127.0.0.1"])
                .stdout(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW);
            slow
        };
        let running = children.spawn(&mut ping()).expect("started");
        let started = Instant::now();
        children.stop_all();
        let status = running
            .shut_down(Duration::from_secs(5))
            .expect("the child ended");
        assert!(!status.success());
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(children.spawn(&mut ping()).is_err());
        drop(running);
        assert_eq!(children.registry().running.len(), 0);
    }
}
