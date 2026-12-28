use std::io;
use std::process::Command;
use std::time::Duration;

use super::token::{Token, TokenError, TokenSource};
use crate::child::{CaptureError, Captured, capture_output};
use crate::programs::program;

const GH: &str = "gh.exe";
const TIMEOUT: Duration = Duration::from_secs(30);
const TOKEN_VARIABLES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

#[derive(Debug, Default, Clone, Copy)]
pub struct GhCli;

impl GhCli {
    /// The active account as `gh` has it written down, without asking GitHub. A token in the
    /// environment takes the place of that account and does not say whose it is.
    pub fn account(self) -> Option<String> {
        if TOKEN_VARIABLES
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
        {
            return None;
        }
        let mut command = Command::new(program(GH)?);
        command.args(["config", "get", "user", "--host", "github.com"]);
        account_printed_by(command, TIMEOUT)
    }
}

impl TokenSource for GhCli {
    fn token(&self) -> Result<Token, TokenError> {
        let mut command = Command::new(program(GH).ok_or(TokenError::GhNotInstalled)?);
        command.args(["auth", "token", "--hostname", "github.com"]);
        token_printed_by(command, TIMEOUT)
    }
}

fn account_printed_by(command: Command, timeout: Duration) -> Option<String> {
    let Captured {
        bytes, succeeded, ..
    } = capture_output(command, timeout).ok()?;
    let printed = String::from_utf8(bytes).ok()?;
    let account = printed.trim();
    (succeeded && !account.is_empty()).then(|| account.to_owned())
}

fn token_printed_by(command: Command, timeout: Duration) -> Result<Token, TokenError> {
    let Captured {
        bytes, succeeded, ..
    } = capture_output(command, timeout).map_err(token_error)?;
    if !succeeded {
        return Err(TokenError::NotLoggedIn);
    }
    let printed = String::from_utf8(bytes).map_err(|_| TokenError::NotLoggedIn)?;
    Token::new(&printed).ok_or(TokenError::NotLoggedIn)
}

fn token_error(error: CaptureError) -> TokenError {
    match error {
        CaptureError::Spawn(error) if error.kind() == io::ErrorKind::NotFound => {
            TokenError::GhNotInstalled
        }
        CaptureError::Spawn(error) | CaptureError::Output(error) => {
            TokenError::CouldNotRunGh(error)
        }
        CaptureError::TimedOut => TokenError::TimedOut(TIMEOUT),
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::Instant;

    use super::*;

    const ENOUGH: Duration = Duration::from_secs(5);

    fn cmd(script: &str) -> Command {
        let mut command = Command::new(r"C:\Windows\System32\cmd.exe");
        command.args(["/d", "/c", script]);
        command
    }

    #[test]
    fn a_missing_executable_means_gh_is_not_installed() {
        let missing = Command::new("refined-windows-missing-program-fixture.exe");
        let outcome = token_printed_by(missing, ENOUGH);
        assert!(matches!(outcome, Err(TokenError::GhNotInstalled)));
    }

    #[test]
    fn other_launch_failures_keep_their_cause() {
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let error = token_error(CaptureError::Spawn(denied));
        assert!(matches!(error, TokenError::CouldNotRunGh(_)));
        assert!(error.source().is_some());
    }

    #[test]
    fn the_printed_line_is_the_token() {
        let token = token_printed_by(cmd("echo invented-token"), ENOUGH).expect("token");
        assert_eq!(token.secret(), "invented-token");
    }

    #[test]
    fn the_account_is_known_only_when_it_is_printed() {
        let account = |script| account_printed_by(cmd(script), ENOUGH);
        assert_eq!(account("echo ana-sample").as_deref(), Some("ana-sample"));
        assert_eq!(account("echo ana-sample& exit 1"), None);
        assert_eq!(account("exit 0"), None);
    }

    #[test]
    fn a_failing_program_means_not_logged_in() {
        let outcome = token_printed_by(cmd("exit 1"), ENOUGH);
        assert!(matches!(outcome, Err(TokenError::NotLoggedIn)));
    }

    #[test]
    fn a_program_that_hangs_is_given_up() {
        let mut slow = Command::new(r"C:\Windows\System32\PING.EXE");
        slow.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        let outcome = token_printed_by(slow, Duration::from_millis(300));
        assert!(matches!(outcome, Err(TokenError::TimedOut(_))));
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
