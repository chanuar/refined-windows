use std::io::{self, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use super::locate::locate_executable;
use super::protocol::request_limits;
use super::{CodexError, CodexLimits};
use crate::child::{self, CREATE_NO_WINDOW, RunningChild};

pub(super) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

const EXIT_GRACE: Duration = Duration::from_millis(500);

/// With plugins, each start also runs `git` against their repository. `--disable plugins` would
/// fail in a Codex that does not know them.
const ARGUMENTS: [&str; 3] = ["app-server", "-c", "features.plugins=false"];

pub(super) fn read_limits() -> Result<CodexLimits, CodexError> {
    let executable = locate_executable().ok_or(CodexError::NotInstalled)?;
    read_limits_from(app_server(&executable), DEFAULT_TIMEOUT)
}

fn app_server(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command.args(ARGUMENTS);
    command
}

fn read_limits_from(command: Command, timeout: Duration) -> Result<CodexLimits, CodexError> {
    let child = spawn(command)?;
    let outcome = exchange_before_deadline(&child, timeout);
    let grace = match outcome {
        Err(CodexError::TimedOut(_)) => Duration::ZERO,
        _ => EXIT_GRACE,
    };
    child.shut_down(grace);
    outcome
}

fn spawn(mut command: Command) -> Result<RunningChild<'static>, CodexError> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    child::spawn(&mut command).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => CodexError::NotInstalled,
        _ => CodexError::Spawn(error),
    })
}

fn exchange_before_deadline(
    child: &RunningChild<'_>,
    timeout: Duration,
) -> Result<CodexLimits, CodexError> {
    let (Some(stdin), Some(stdout)) = (child.take_stdin(), child.take_stdout()) else {
        return Err(CodexError::Spawn(io::Error::other(
            "the app-server pipes were not created",
        )));
    };
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("codex-app-server".to_owned())
        .spawn(move || {
            let outcome = request_limits(BufReader::new(stdout), stdin);
            sender.send(outcome).ok();
        })
        .map_err(CodexError::Spawn)?;
    receiver
        .recv_timeout(timeout)
        .unwrap_or_else(|error| match error {
            RecvTimeoutError::Timeout => Err(CodexError::TimedOut(timeout)),
            RecvTimeoutError::Disconnected => Err(CodexError::ClosedEarly),
        })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use refined_windows_core::time::{Clock, SystemClock};

    use super::*;

    #[test]
    fn a_missing_executable_is_not_installed() {
        let missing = Command::new(r"Z:\does-not-exist\codex.exe");
        let outcome = read_limits_from(missing, Duration::from_secs(1));
        assert!(matches!(outcome, Err(CodexError::NotInstalled)));
    }

    #[test]
    fn a_program_that_exits_without_answering_closes_early() {
        let mut hostname = Command::new(r"C:\Windows\System32\hostname.exe");
        hostname.arg("app-server");
        let started = Instant::now();
        let outcome = read_limits_from(hostname, Duration::from_secs(5));
        assert!(matches!(outcome, Err(CodexError::ClosedEarly)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_program_that_never_answers_times_out_and_is_killed() {
        let mut findstr = Command::new(r"C:\Windows\System32\findstr.exe");
        findstr.arg("app-server");
        let started = Instant::now();
        let outcome = read_limits_from(findstr, Duration::from_millis(300));
        assert!(matches!(outcome, Err(CodexError::TimedOut(_))));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    #[ignore = "needs a local Codex install"]
    fn reads_real_limits_from_the_installed_codex() {
        let started = Instant::now();
        let limits = read_limits().expect("limits from the installed Codex");
        let elapsed = started.elapsed();
        let now = SystemClock.now();
        let windows = [limits.limits.short, limits.limits.weekly];
        for window in windows.into_iter().flatten() {
            assert!((0.0..=100.0).contains(&window.used.value()));
            assert!(window.length > Duration::ZERO);
            let resets_at = window.resets_at.unwrap_or(now);
            assert!(resets_at.elapsed_since(now) <= Duration::from_hours(24 * 8));
            assert!(now.elapsed_since(resets_at) <= Duration::from_hours(24));
        }
        println!(
            "read Codex limits in {} ms (short window present: {}, weekly window present: {})",
            elapsed.as_millis(),
            limits.limits.short.is_some(),
            limits.limits.weekly.is_some()
        );
    }
}
