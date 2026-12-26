use std::fs;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use super::{ClaudeError, UsageReport, parse_usage_output};
use crate::child::{CREATE_NO_WINDOW, shut_down};

pub const USAGE_TIMEOUT: Duration = Duration::from_secs(30);
pub const USAGE_ARGUMENTS: [&str; 13] = [
    "-p",
    "/usage",
    "--output-format",
    "json",
    "--no-session-persistence",
    "--setting-sources",
    "user",
    "--settings",
    r#"{"disableAllHooks":true}"#,
    "--tools",
    "",
    "--model",
    "haiku",
];

const OUTPUT_LIMIT: u64 = 1024 * 1024;
const EXIT_GRACE: Duration = Duration::from_secs(2);

pub fn read_usage(
    executable: &Path,
    working_folder: &Path,
    timeout: Duration,
) -> Result<UsageReport, ClaudeError> {
    fs::create_dir_all(working_folder).map_err(ClaudeError::CliSpawn)?;
    let mut command = Command::new(executable);
    command
        .args(USAGE_ARGUMENTS)
        .current_dir(working_folder)
        .env("NO_COLOR", "1")
        .env_remove("CLAUDECODE");
    parse_usage_output(&capture_output(command, timeout)?)
}

fn capture_output(mut command: Command, timeout: Duration) -> Result<Vec<u8>, ClaudeError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => ClaudeError::CliNotFound,
            _ => ClaudeError::CliSpawn(error),
        })?;
    let output = output_before_deadline(&mut child, timeout);
    let grace = match output {
        Err(ClaudeError::CliTimedOut(_)) => Duration::ZERO,
        _ => EXIT_GRACE,
    };
    shut_down(&mut child, grace);
    output
}

fn output_before_deadline(child: &mut Child, timeout: Duration) -> Result<Vec<u8>, ClaudeError> {
    let Some(stdout) = child.stdout.take() else {
        return Err(ClaudeError::CliSpawn(io::Error::other(
            "the output pipe was not created",
        )));
    };
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("claude-usage".to_owned())
        .spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout
                .take(OUTPUT_LIMIT)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            sender.send(read).ok();
        })
        .map_err(ClaudeError::CliSpawn)?;
    match receiver.recv_timeout(timeout) {
        Ok(read) => read.map_err(ClaudeError::CliOutput),
        Err(RecvTimeoutError::Timeout) => Err(ClaudeError::CliTimedOut(timeout)),
        Err(RecvTimeoutError::Disconnected) => Err(ClaudeError::CliOutput(io::Error::other(
            "the output reader stopped",
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use super::super::locate_cli;
    use super::*;

    fn test_folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "refined-windows-claude-usage-{name}-{}",
            std::process::id()
        ))
    }

    #[test]
    fn a_missing_executable_is_not_found() {
        let folder = test_folder("missing");
        let missing = Path::new(r"Z:\does-not-exist\claude.exe");
        let outcome = read_usage(missing, &folder, Duration::from_secs(1));
        assert!(matches!(outcome, Err(ClaudeError::CliNotFound)));
        fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn the_working_folder_is_created() {
        let folder = test_folder("created").join("claude-usage");
        let where_exe = Path::new(r"C:\Windows\System32\where.exe");
        let _outcome = read_usage(where_exe, &folder, Duration::from_secs(5));
        assert!(folder.is_dir());
        fs::remove_dir_all(folder.parent().expect("nested")).ok();
    }

    #[test]
    fn a_program_that_prints_no_json_is_malformed() {
        let folder = test_folder("malformed");
        let where_exe = Path::new(r"C:\Windows\System32\where.exe");
        let outcome = read_usage(where_exe, &folder, Duration::from_secs(5));
        assert!(matches!(outcome, Err(ClaudeError::MalformedUsageOutput(_))));
        fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn a_program_that_never_answers_times_out_and_is_killed() {
        let mut slow = Command::new(r"C:\Windows\System32\PING.EXE");
        slow.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        let outcome = capture_output(slow, Duration::from_millis(300));
        assert!(matches!(outcome, Err(ClaudeError::CliTimedOut(_))));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_whole_output_of_a_finished_program_is_captured() {
        let mut cmd = Command::new(r"C:\Windows\System32\cmd.exe");
        cmd.args(["/d", "/c", "echo usage"]);
        let output = capture_output(cmd, Duration::from_secs(5)).expect("output");
        assert_eq!(String::from_utf8_lossy(&output).trim(), "usage");
    }

    #[test]
    fn the_arguments_keep_the_model_away_from_the_request() {
        let has_pair = |flag: &str, value: &str| {
            USAGE_ARGUMENTS
                .windows(2)
                .any(|pair| pair[0] == flag && pair[1] == value)
        };
        assert!(has_pair("-p", "/usage"));
        assert!(has_pair("--tools", ""));
        assert!(has_pair("--model", "haiku"));
        assert!(has_pair("--settings", r#"{"disableAllHooks":true}"#));
    }

    #[test]
    #[ignore = "needs a local Claude Code install signed in with a subscription"]
    fn reads_real_usage_from_the_installed_claude_code() {
        let executable = locate_cli().expect("an installed Claude Code");
        let folder = test_folder("real");
        let started = Instant::now();
        let report = read_usage(&executable, &folder, USAGE_TIMEOUT).expect("local /usage");
        println!(
            "read /usage in {} ms (session present: {}, week present: {})",
            started.elapsed().as_millis(),
            report.session.is_some(),
            report.week.is_some()
        );
        assert!(!report.is_empty());
        fs::remove_dir_all(&folder).ok();
    }
}
