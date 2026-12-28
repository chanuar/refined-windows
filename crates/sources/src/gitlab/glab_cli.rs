use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::client::{Glab, Printed};
use super::error::GitLabError;
use crate::child::{CaptureError, capture_output_and_complaints};
use crate::programs::program;

const TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Debug, Default, Clone, Copy)]
pub struct GlabCli;

impl Glab for GlabCli {
    fn run(&self, arguments: &[&str]) -> Result<Printed, GitLabError> {
        let mut command = Command::new(program("glab.exe").ok_or(GitLabError::NotInstalled)?);
        command.args(arguments);
        printed_by(command, TIMEOUT)
    }
}

/// `glab` takes the site from the repository of its folder, so it runs in one that is not.
fn folder_without_repository() -> Option<PathBuf> {
    std::env::var_os("SystemRoot").map(PathBuf::from)
}

fn printed_by(mut command: Command, timeout: Duration) -> Result<Printed, GitLabError> {
    command
        .env("NO_COLOR", "1")
        .env("NO_PROMPT", "1")
        .env("GLAB_CHECK_UPDATE", "false")
        .env("GLAB_SEND_TELEMETRY", "false");
    if let Some(folder) = folder_without_repository() {
        command.current_dir(folder);
    }
    let captured =
        capture_output_and_complaints(command, timeout).map_err(|error| match error {
            CaptureError::Spawn(error) if error.kind() == io::ErrorKind::NotFound => {
                GitLabError::NotInstalled
            }
            CaptureError::Spawn(error) | CaptureError::Output(error) => {
                GitLabError::CouldNotRun(error)
            }
            CaptureError::TimedOut => GitLabError::TimedOut(timeout),
        })?;
    Ok(Printed {
        output: captured.bytes,
        complaints: String::from_utf8_lossy(&captured.complaints).into_owned(),
        succeeded: captured.succeeded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENOUGH: Duration = Duration::from_secs(5);

    fn cmd(script: &str) -> Command {
        let mut command = Command::new(r"C:\Windows\System32\cmd.exe");
        command.args(["/d", "/c", script]);
        command
    }

    #[test]
    fn a_missing_executable_means_glab_is_not_installed() {
        let missing = Command::new("refined-windows-missing-program-fixture.exe");
        assert!(matches!(
            printed_by(missing, ENOUGH),
            Err(GitLabError::NotInstalled)
        ));
    }

    #[test]
    fn the_answer_and_the_complaints_are_kept_apart() {
        let printed =
            printed_by(cmd("echo answer& echo complaint 1>&2& exit 1"), ENOUGH).expect("it ran");
        assert_eq!(String::from_utf8_lossy(&printed.output).trim(), "answer");
        assert_eq!(printed.complaints.trim(), "complaint");
        assert!(!printed.succeeded);
    }
}
