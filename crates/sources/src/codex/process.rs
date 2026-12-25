use std::io::{self, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::{CodexError, CodexLimits, locate_executable, request_limits};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EXIT_GRACE: Duration = Duration::from_millis(500);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub fn read_limits() -> Result<CodexLimits, CodexError> {
    let executable = locate_executable().ok_or(CodexError::NotInstalled)?;
    read_limits_from(&executable, DEFAULT_TIMEOUT)
}

pub fn read_limits_from(executable: &Path, timeout: Duration) -> Result<CodexLimits, CodexError> {
    let mut child = spawn_app_server(executable)?;
    let outcome = exchange_before_deadline(&mut child, timeout);
    let grace = match outcome {
        Err(CodexError::TimedOut(_)) => Duration::ZERO,
        _ => EXIT_GRACE,
    };
    shut_down(&mut child, grace);
    outcome
}

fn spawn_app_server(executable: &Path) -> Result<Child, CodexError> {
    Command::new(executable)
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => CodexError::NotInstalled,
            _ => CodexError::Spawn(error),
        })
}

fn exchange_before_deadline(
    child: &mut Child,
    timeout: Duration,
) -> Result<CodexLimits, CodexError> {
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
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

fn shut_down(child: &mut Child, grace: Duration) {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(EXIT_POLL_INTERVAL);
    }
    child.kill().ok();
    child.wait().ok();
}

#[cfg(test)]
mod tests {
    use refined_windows_core::time::{Clock, SystemClock};

    use super::*;

    #[test]
    fn a_missing_executable_is_not_installed() {
        let missing = Path::new(r"Z:\does-not-exist\codex.exe");
        let outcome = read_limits_from(missing, Duration::from_secs(1));
        assert!(matches!(outcome, Err(CodexError::NotInstalled)));
    }

    #[test]
    fn a_program_that_exits_without_answering_closes_early() {
        let where_exe = Path::new(r"C:\Windows\System32\where.exe");
        let started = Instant::now();
        let outcome = read_limits_from(where_exe, Duration::from_secs(5));
        assert!(matches!(outcome, Err(CodexError::ClosedEarly)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_program_that_never_answers_times_out_and_is_killed() {
        let findstr = Path::new(r"C:\Windows\System32\findstr.exe");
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
            assert!(window.resets_at.elapsed_since(now) <= Duration::from_hours(24 * 8));
            assert!(now.elapsed_since(window.resets_at) <= Duration::from_hours(24));
        }
        println!(
            "read Codex limits in {} ms (short window present: {}, weekly window present: {})",
            elapsed.as_millis(),
            limits.limits.short.is_some(),
            limits.limits.weekly.is_some()
        );
    }
}
