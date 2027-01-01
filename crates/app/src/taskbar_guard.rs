use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};

use refined_windows_core::freeze::{Decision, FreezeWatch};
use refined_windows_shell::WatchedApp;

use crate::error_log::ErrorLog;

pub(crate) const COMMAND: &str = "guard";
pub(crate) const LAUNCH_COMMAND: &str = "launch-guard";
pub(crate) const STARTUP_WAIT: Duration = Duration::from_secs(3);

const READY: &str = "ready";
const RESTART_PAUSE: Duration = Duration::from_secs(30);
const STEADY_AFTER: Duration = Duration::from_mins(10);
const MAX_STARTS: u8 = 3;
const LOG_NAME: &str = "Taskbar guard";

type OnChange = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct TaskbarGuard {
    spawn: fn() -> Option<Child>,
    on_change: OnChange,
    restart_pause: Duration,
    watched: Option<Watched>,
    starts: u8,
    last_start: Option<Instant>,
}

struct Watched {
    launcher: Child,
    ready: Receiver<()>,
    confirmed: bool,
}

impl Watched {
    fn hear(&mut self, news: Result<(), RecvTimeoutError>) -> bool {
        self.confirmed |= news.is_ok();
        let launched = match self.launcher.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => status.success(),
            Err(_) => false,
        };
        launched && news != Err(RecvTimeoutError::Disconnected)
    }
}

impl Default for TaskbarGuard {
    fn default() -> Self {
        Self::new(|| None, Arc::new(|| {}))
    }
}

impl TaskbarGuard {
    pub(crate) fn for_this_process(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self::new(spawn_guard, Arc::new(on_change))
    }

    fn new(spawn: fn() -> Option<Child>, on_change: OnChange) -> Self {
        Self {
            spawn,
            on_change,
            restart_pause: RESTART_PAUSE,
            watched: None,
            starts: 0,
            last_start: None,
        }
    }

    pub(crate) fn start(&mut self) {
        if self.watched.is_some() || self.starts >= MAX_STARTS {
            return;
        }
        self.starts += 1;
        self.last_start = Some(Instant::now());
        let Some(mut launcher) = (self.spawn)() else {
            return;
        };
        match launcher
            .stdout
            .take()
            .and_then(|stdout| listen(stdout, Arc::clone(&self.on_change)))
        {
            Some(ready) => {
                self.watched = Some(Watched {
                    launcher,
                    ready,
                    confirmed: false,
                });
            }
            None => stop(launcher),
        }
    }

    pub(crate) fn start_by_hand(&mut self) {
        self.starts = 0;
        self.last_start = None;
        self.start();
    }

    pub(crate) fn wait_until_ready(&mut self, timeout: Duration) -> bool {
        if let Some(watched) = &mut self.watched
            && !watched.confirmed
        {
            let news = watched.ready.recv_timeout(timeout);
            if !watched.hear(news) {
                self.give_up_on_this_one();
            }
        }
        self.is_watching()
    }

    pub(crate) fn is_watching(&mut self) -> bool {
        let Some(watched) = &mut self.watched else {
            return false;
        };
        let news = watched.ready.try_recv().map_err(|error| match error {
            TryRecvError::Empty => RecvTimeoutError::Timeout,
            TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
        });
        if watched.hear(news) {
            return watched.confirmed;
        }
        self.give_up_on_this_one();
        false
    }

    pub(crate) fn keep_alive(&mut self) {
        let running_for = self.last_start.map(|started| started.elapsed());
        let waited_enough = running_for.is_none_or(|elapsed| elapsed >= self.restart_pause);
        if self.is_watching() {
            if running_for.is_some_and(|elapsed| elapsed >= STEADY_AFTER) {
                self.starts = 0;
            }
        } else if waited_enough {
            self.give_up_on_this_one();
            self.start();
        }
    }

    pub(crate) fn has_given_up(&self) -> bool {
        self.watched.is_none() && self.starts >= MAX_STARTS
    }

    fn give_up_on_this_one(&mut self) {
        if let Some(watched) = self.watched.take() {
            stop(watched.launcher);
        }
    }
}

// "End process tree" follows parent ids, so the guard is started by a launcher that ends at once:
// with no living parent it stays out of the app's tree. Its pipe closes when it ends.
fn spawn_guard() -> Option<Child> {
    spawn_self(
        LAUNCH_COMMAND,
        &std::process::id().to_string(),
        Stdio::piped(),
    )
}

fn spawn_self(command: &str, parent: &str, stdout: Stdio) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .args([command, parent])
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn listen(stdout: ChildStdout, on_change: OnChange) -> Option<Receiver<()>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("taskbar-guard".to_owned())
        .spawn(move || {
            report_until_closed(BufReader::new(stdout), &sender, &*on_change);
            drop(sender);
            on_change();
        })
        .ok()?;
    Some(receiver)
}

fn report_until_closed(mut output: impl BufRead, ready: &Sender<()>, on_change: &dyn Fn()) {
    let mut line = String::new();
    if output.read_line(&mut line).is_err() || line.trim() != READY || ready.send(()).is_err() {
        return;
    }
    on_change();
    let _closed = output.read_to_end(&mut Vec::new());
}

fn stop(mut child: Child) {
    child.kill().ok();
    child.wait().ok();
}

pub(crate) fn launch(parent: &str) -> ExitCode {
    match spawn_self(COMMAND, parent, Stdio::inherit()) {
        Some(_guard) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

pub(crate) fn run(parent: &str) -> ExitCode {
    let Ok(parent) = parent.parse::<u32>() else {
        return ExitCode::from(2);
    };
    if !watch_until_exit(parent) {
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

fn watch_until_exit(process: u32) -> bool {
    // SAFETY: OpenProcess only reads its arguments; the handle is closed below.
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            process,
        )
    }) else {
        return false;
    };
    // What shows the Windows taskbar is loaded now and not when the app has just ended.
    let _loaded = WatchedApp::windows_taskbars();
    report_ready();
    let log = ErrorLog::of_this_user().ok();
    let exited = watch_for_freezes(handle, WatchedApp::new(process), log.as_ref());
    if let (Some(log), Some(code)) = (&log, exit_code(handle).filter(|code| *code != 0)) {
        log.write(LOG_NAME, format!("the app ended with code {code:#x}"));
    }
    // SAFETY: `handle` is open and is not used after this call.
    let _closed = unsafe { CloseHandle(handle) };
    exited
}

fn exit_code(process: HANDLE) -> Option<u32> {
    let mut code = 0;
    // SAFETY: the caller keeps `process` open and `code` is a valid out pointer.
    unsafe { GetExitCodeProcess(process, &raw mut code) }.ok()?;
    Some(code)
}

fn watch_for_freezes(process: HANDLE, app: WatchedApp, log: Option<&ErrorLog>) -> bool {
    let started = Instant::now();
    let mut watch = FreezeWatch::new();
    loop {
        let pause = u32::try_from(watch.next_probe_in().as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the caller keeps `process` open, with SYNCHRONIZE access, during this call.
        let waited = unsafe { WaitForSingleObject(process, pause) };
        if waited != WAIT_TIMEOUT {
            return waited == WAIT_OBJECT_0;
        }
        let probe = app.probe();
        match watch.observe(probe, WatchedApp::windows_taskbars(), started.elapsed()) {
            Decision::Nothing => {}
            Decision::ShowWindowsTaskbar => {
                app.show_windows_taskbars();
                if let Some(log) = log {
                    log.write(LOG_NAME, "the app does not answer");
                }
            }
            Decision::AskAppToHideIt => app.ask_to_hide_windows_taskbars(),
        }
    }
}

fn report_ready() {
    let mut stdout = std::io::stdout();
    let _reported = writeln!(stdout, "{READY}").and_then(|()| stdout.flush());
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::sync::mpsc::RecvTimeoutError;

    use super::*;

    const SOON: Duration = Duration::from_secs(10);
    const BRIEFLY: Duration = Duration::from_millis(100);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn cmd(script: &str) -> Option<Child> {
        Command::new(r"C:\Windows\System32\cmd.exe")
            .raw_arg(format!("/d /c {script}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()
    }

    fn ready_at_once() -> Option<Child> {
        cmd("echo ready& set /p stay=")
    }

    fn ready_after_a_line() -> Option<Child> {
        cmd("set /p go=& echo ready& set /p stay=")
    }

    fn silent() -> Option<Child> {
        cmd("set /p stay=")
    }

    fn ends_at_once() -> Option<Child> {
        cmd("exit 1")
    }

    fn says_something_else() -> Option<Child> {
        cmd("echo hello& set /p stay=")
    }

    fn guard(spawn: fn() -> Option<Child>) -> (TaskbarGuard, Receiver<()>) {
        let (sender, changes) = mpsc::channel();
        let on_change = move || {
            let _sent = sender.send(());
        };
        (TaskbarGuard::new(spawn, Arc::new(on_change)), changes)
    }

    fn launched_apart() -> Option<Child> {
        cmd("start /b cmd /d /c \"echo ready& set /p stay=\"")
    }

    fn child_of(guard: &mut TaskbarGuard) -> &mut Child {
        &mut guard.watched.as_mut().expect("running").launcher
    }

    #[test]
    fn a_confirmed_guard_watches() {
        let (mut guard, _changes) = guard(ready_at_once);
        assert!(!guard.is_watching());
        guard.start();
        assert!(guard.wait_until_ready(SOON));
        assert!(guard.is_watching());
        guard.give_up_on_this_one();
    }

    #[test]
    fn a_guard_outlives_its_launcher_and_its_end_is_still_announced() {
        let (mut guard, changes) = guard(launched_apart);
        guard.start();
        let input = child_of(&mut guard).stdin.take().expect("piped");
        assert!(guard.wait_until_ready(SOON));
        changes.recv_timeout(SOON).expect("ready announced");
        let status = child_of(&mut guard).wait().expect("launcher ended");
        assert!(status.success());
        assert!(guard.is_watching());
        drop(input);
        changes.recv_timeout(SOON).expect("end announced");
        assert!(!guard.is_watching());
        assert!(guard.watched.is_none());
    }

    #[test]
    fn watching_ends_with_the_process() {
        let mut child = ends_at_once().expect("running");
        child.wait().expect("ended");
        let app = WatchedApp::new(child.id());
        assert!(watch_for_freezes(HANDLE(child.as_raw_handle()), app, None));
    }

    #[test]
    fn a_process_that_cannot_be_waited_on_is_not_taken_for_ended() {
        assert!(!watch_for_freezes(
            HANDLE::default(),
            WatchedApp::new(0),
            None
        ));
    }

    #[test]
    fn a_guard_that_cannot_start_never_watches() {
        for spawn in [|| None, ends_at_once, says_something_else] {
            let (mut guard, _changes) = guard(spawn);
            guard.start();
            assert!(!guard.wait_until_ready(SOON));
            assert!(guard.watched.is_none());
        }
    }

    #[test]
    fn a_late_confirmation_is_announced_and_counts() {
        let (mut guard, changes) = guard(ready_after_a_line);
        guard.start();
        assert!(!guard.wait_until_ready(BRIEFLY));
        assert_eq!(
            changes.recv_timeout(BRIEFLY),
            Err(RecvTimeoutError::Timeout)
        );
        let input = child_of(&mut guard).stdin.as_mut().expect("piped");
        input.write_all(b"go\r\n").expect("written");
        changes.recv_timeout(SOON).expect("announced");
        assert!(guard.is_watching());
        guard.give_up_on_this_one();
    }

    #[test]
    fn a_guard_that_dies_is_announced_and_stops_watching() {
        let (mut guard, changes) = guard(ready_at_once);
        guard.start();
        assert!(guard.wait_until_ready(SOON));
        changes.recv_timeout(SOON).expect("ready announced");
        child_of(&mut guard).kill().expect("killed");
        changes.recv_timeout(SOON).expect("death announced");
        assert!(!guard.is_watching());
        assert!(guard.watched.is_none());
    }

    #[test]
    fn a_dead_guard_restarts_only_after_the_pause() {
        let (mut guard, _changes) = guard(ends_at_once);
        guard.start();
        assert!(!guard.wait_until_ready(SOON));
        guard.keep_alive();
        assert_eq!(guard.starts, 1);
        guard.restart_pause = Duration::ZERO;
        guard.spawn = ready_at_once;
        guard.keep_alive();
        assert_eq!(guard.starts, 2);
        assert!(guard.wait_until_ready(SOON));
        guard.give_up_on_this_one();
    }

    #[test]
    fn a_guard_that_never_answers_is_replaced_after_the_pause() {
        let (mut guard, _changes) = guard(silent);
        guard.start();
        let first = child_of(&mut guard).id();
        guard.keep_alive();
        assert_eq!(child_of(&mut guard).id(), first);
        guard.restart_pause = Duration::ZERO;
        guard.keep_alive();
        assert_ne!(child_of(&mut guard).id(), first);
        guard.give_up_on_this_one();
    }

    #[test]
    fn retries_run_out_until_it_is_started_by_hand() {
        let (mut guard, _changes) = guard(|| None);
        guard.restart_pause = Duration::ZERO;
        for _ in 0..5 {
            assert_eq!(guard.has_given_up(), guard.starts == MAX_STARTS);
            guard.keep_alive();
        }
        assert_eq!(guard.starts, MAX_STARTS);
        assert!(guard.has_given_up());
        guard.spawn = ready_at_once;
        guard.start_by_hand();
        assert!(guard.wait_until_ready(SOON));
        assert!(!guard.has_given_up());
        guard.give_up_on_this_one();
    }

    #[test]
    fn a_wrong_parent_is_refused() {
        assert_eq!(run("not a process"), ExitCode::from(2));
    }
}
