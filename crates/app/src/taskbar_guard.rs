use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

pub(crate) const COMMAND: &str = "guard";
pub(crate) const STARTUP_WAIT: Duration = Duration::from_secs(3);
pub(crate) const TOGGLE_WAIT: Duration = Duration::from_millis(500);

const READY: &str = "ready";
const RESTART_PAUSE: Duration = Duration::from_secs(30);
const MAX_STARTS: u8 = 3;

#[derive(Default)]
pub(crate) struct TaskbarGuard {
    enabled: bool,
    child: Option<Child>,
    ready: Option<Receiver<bool>>,
    confirmed: bool,
    starts: u8,
    last_start: Option<Instant>,
}

impl TaskbarGuard {
    pub(crate) fn for_this_process() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    pub(crate) fn start(&mut self) {
        if !self.enabled || self.child.is_some() || self.starts >= MAX_STARTS {
            return;
        }
        self.starts += 1;
        self.last_start = Some(Instant::now());
        self.confirmed = false;
        let Some(mut child) = spawn_guard() else {
            return;
        };
        let Some(receiver) = child.stdout.take().and_then(watch_for_ready) else {
            stop(child);
            return;
        };
        self.child = Some(child);
        self.ready = Some(receiver);
    }

    pub(crate) fn start_by_hand(&mut self) {
        self.starts = 0;
        self.last_start = None;
        self.start();
    }

    pub(crate) fn wait_until_ready(&mut self, timeout: Duration) -> bool {
        let outcome = self
            .ready
            .as_ref()
            .map(|receiver| receiver.recv_timeout(timeout));
        match outcome {
            Some(Ok(ready)) => self.settle(ready),
            Some(Err(RecvTimeoutError::Disconnected)) => self.settle(false),
            Some(Err(RecvTimeoutError::Timeout)) | None => {}
        }
        self.is_watching()
    }

    pub(crate) fn is_watching(&mut self) -> bool {
        let outcome = self.ready.as_ref().map(Receiver::try_recv);
        match outcome {
            Some(Ok(ready)) => self.settle(ready),
            Some(Err(TryRecvError::Disconnected)) => self.settle(false),
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let alive = self
            .child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        if !alive {
            self.child = None;
            self.ready = None;
            self.confirmed = false;
        }
        self.confirmed && alive
    }

    pub(crate) fn keep_alive(&mut self) {
        let paused = self
            .last_start
            .is_some_and(|started| started.elapsed() < RESTART_PAUSE);
        if !self.is_watching() && self.ready.is_none() && !paused {
            self.start();
        }
    }

    fn settle(&mut self, ready: bool) {
        self.ready = None;
        self.confirmed = ready;
        if !ready && let Some(child) = self.child.take() {
            stop(child);
        }
    }
}

fn spawn_guard() -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .arg(COMMAND)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn watch_for_ready(stdout: ChildStdout) -> Option<Receiver<bool>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("taskbar-guard-ready".to_owned())
        .spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line);
            sender.send(read.is_ok() && line.trim() == READY).ok();
        })
        .ok()?;
    Some(receiver)
}

fn stop(mut child: Child) {
    child.kill().ok();
    child.wait().ok();
}

pub(crate) fn run(parent: &str) -> ExitCode {
    let Ok(parent) = parent.parse::<u32>() else {
        return ExitCode::from(2);
    };
    if !wait_for_exit(parent) {
        return ExitCode::FAILURE;
    }
    restore()
}

pub(crate) fn restore() -> ExitCode {
    if refined_windows_shell::restore_windows_taskbar() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn wait_for_exit(process: u32) -> bool {
    // SAFETY: OpenProcess only reads its arguments; the handle is closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, process) }) else {
        return false;
    };
    report_ready();
    // SAFETY: `handle` was opened above with SYNCHRONIZE access and is still open.
    let waited = unsafe { WaitForSingleObject(handle, INFINITE) };
    // SAFETY: `handle` is open and is not used after this call.
    let _closed = unsafe { CloseHandle(handle) };
    waited == WAIT_OBJECT_0
}

fn report_ready() {
    let mut stdout = std::io::stdout();
    let _reported = writeln!(stdout, "{READY}").and_then(|()| stdout.flush());
}
