use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::usage_report::parse_usage_output;
use super::{ClaudeError, UsageReport};
use crate::child::{CaptureError, capture_output};

pub const USAGE_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const USAGE_ARGUMENTS: [&str; 14] = [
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
    "--strict-mcp-config",
];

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
    let captured = capture_output(command, timeout).map_err(|error| usage_error(error, timeout))?;
    parse_usage_output(&captured.bytes)
}

fn usage_error(error: CaptureError, timeout: Duration) -> ClaudeError {
    match error {
        CaptureError::Spawn(error) if error.kind() == io::ErrorKind::NotFound => {
            ClaudeError::CliNotFound
        }
        CaptureError::Spawn(error) => ClaudeError::CliSpawn(error),
        CaptureError::Output(error) => ClaudeError::CliOutput(error),
        CaptureError::TimedOut => ClaudeError::CliTimedOut(timeout),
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
        assert!(USAGE_ARGUMENTS.contains(&"--strict-mcp-config"));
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
