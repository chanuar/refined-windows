use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);
const EXIT_GRACE: Duration = Duration::from_secs(2);
/// A page of GitLab events carries the whole text of each comment.
const OUTPUT_LIMIT: u64 = 8 * 1024 * 1024;

static CHILDREN: Children = Children::new();
static TREE_OF: OnceLock<TreeOf> = OnceLock::new();

type TreeOf = fn(&Child) -> Option<Box<dyn ProcessTree>>;

pub trait ProcessTree: Send {
    fn end(&self);
}

pub fn end_children_with(tree_of: TreeOf) {
    TREE_OF.get_or_init(|| tree_of);
}

pub fn stop_children() {
    CHILDREN.stop_all();
}

pub(crate) fn spawn(command: &mut Command) -> io::Result<RunningChild<'static>> {
    CHILDREN.spawn(command)
}

struct Children(Mutex<Registry>);

struct Registry {
    closing: bool,
    running: Vec<Arc<Mutex<Spawned>>>,
}

struct Spawned {
    child: Child,
    tree: Option<Box<dyn ProcessTree>>,
}

impl Spawned {
    fn end(&mut self) {
        if let Some(tree) = &self.tree {
            tree.end();
        }
        self.child.kill().ok();
    }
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
        let child = command.spawn()?;
        let tree = TREE_OF.get().and_then(|tree_of| tree_of(&child));
        let child = Arc::new(Mutex::new(Spawned { child, tree }));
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
            lock(child).end();
        }
    }
}

pub(crate) struct RunningChild<'a> {
    child: Arc<Mutex<Spawned>>,
    children: &'a Children,
}

impl RunningChild<'_> {
    pub(crate) fn take_stdin(&self) -> Option<ChildStdin> {
        lock(&self.child).child.stdin.take()
    }

    pub(crate) fn take_stdout(&self) -> Option<ChildStdout> {
        lock(&self.child).child.stdout.take()
    }

    fn take_stderr(&self) -> Option<ChildStderr> {
        lock(&self.child).child.stderr.take()
    }

    pub(crate) fn shut_down(&self, grace: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = lock(&self.child).child.try_wait() {
                return Some(status);
            }
            thread::sleep(EXIT_POLL_INTERVAL);
        }
        let mut spawned = lock(&self.child);
        spawned.end();
        spawned.child.wait().ok()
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

fn lock(child: &Mutex<Spawned>) -> MutexGuard<'_, Spawned> {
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
    pub(crate) complaints: Vec<u8>,
    pub(crate) succeeded: bool,
}

pub(crate) fn capture_output(
    command: Command,
    timeout: Duration,
) -> Result<Captured, CaptureError> {
    capture(command, timeout, Stdio::null())
}

pub(crate) fn capture_output_and_complaints(
    command: Command,
    timeout: Duration,
) -> Result<Captured, CaptureError> {
    capture(command, timeout, Stdio::piped())
}

fn capture(
    mut command: Command,
    timeout: Duration,
    complaints: Stdio,
) -> Result<Captured, CaptureError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(complaints)
        .creation_flags(CREATE_NO_WINDOW);
    let child = spawn(&mut command).map_err(CaptureError::Spawn)?;
    let complaints = child.take_stderr().map(read_aside).transpose();
    let output = complaints
        .map_err(CaptureError::Spawn)
        .and_then(|complaints| {
            output_before_deadline(&child, timeout).map(|bytes| (bytes, complaints))
        });
    let grace = match output {
        Err(CaptureError::TimedOut) => Duration::ZERO,
        _ => EXIT_GRACE,
    };
    let status = child.shut_down(grace);
    output.map(|(bytes, complaints)| Captured {
        bytes,
        complaints: complaints
            .and_then(|reader| reader.recv_timeout(EXIT_GRACE).ok()?.ok())
            .unwrap_or_default(),
        succeeded: status.is_some_and(|status| status.success()),
    })
}

fn read_aside(pipe: impl Read + Send + 'static) -> io::Result<mpsc::Receiver<io::Result<Vec<u8>>>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("child-output".to_owned())
        .spawn(move || {
            let mut bytes = Vec::new();
            let read = pipe
                .take(OUTPUT_LIMIT)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            sender.send(read).ok();
        })?;
    Ok(receiver)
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
    let receiver = read_aside(stdout).map_err(CaptureError::Spawn)?;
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
