use std::{
    error::Error,
    fmt, io,
    process::{Command, Stdio},
};

pub struct Token(String);

impl Token {
    pub fn new(secret: &str) -> Option<Self> {
        let trimmed = secret.trim();
        (!trimmed.is_empty()).then(|| Self(trimmed.to_owned()))
    }

    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Debug)]
pub enum TokenError {
    GhNotInstalled,
    NotLoggedIn,
    CouldNotRunGh(io::Error),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GhNotInstalled => f.write_str(
                "GitHub CLI (gh) is not installed. Install it from https://cli.github.com and run `gh auth login`.",
            ),
            Self::NotLoggedIn => {
                f.write_str("GitHub CLI is not logged in to github.com. Run `gh auth login`.")
            }
            Self::CouldNotRunGh(error) => write!(f, "Could not run GitHub CLI (gh): {error}"),
        }
    }
}

impl Error for TokenError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CouldNotRunGh(error) => Some(error),
            Self::GhNotInstalled | Self::NotLoggedIn => None,
        }
    }
}

pub trait TokenSource {
    fn token(&self) -> Result<Token, TokenError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct GhCli;

impl TokenSource for GhCli {
    fn token(&self) -> Result<Token, TokenError> {
        let mut command = Command::new("gh");
        command
            .args(["auth", "token", "--hostname", "github.com"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        hide_console_window(&mut command);
        let output = command.output().map_err(launch_error)?;
        if !output.status.success() {
            return Err(TokenError::NotLoggedIn);
        }
        let printed = String::from_utf8(output.stdout).map_err(|_| TokenError::NotLoggedIn)?;
        Token::new(&printed).ok_or(TokenError::NotLoggedIn)
    }
}

fn launch_error(error: io::Error) -> TokenError {
    if error.kind() == io::ErrorKind::NotFound {
        TokenError::GhNotInstalled
    } else {
        TokenError::CouldNotRunGh(error)
    }
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_the_secret() {
        let token = Token::new("gho_invented0000000000000000").unwrap();
        let printed = format!("{token:?}");
        assert!(!printed.contains("gho_"));
        assert_eq!(printed, "Token(<redacted>)");
    }

    #[test]
    fn surrounding_whitespace_is_trimmed() {
        let token = Token::new("gho_invented\r\n").unwrap();
        assert_eq!(token.secret(), "gho_invented");
    }

    #[test]
    fn blank_output_is_not_a_token() {
        assert!(Token::new("").is_none());
        assert!(Token::new(" \n").is_none());
    }

    #[test]
    fn a_missing_executable_means_gh_is_not_installed() {
        let error = launch_error(io::Error::from(io::ErrorKind::NotFound));
        assert!(matches!(error, TokenError::GhNotInstalled));
    }

    #[test]
    fn other_launch_failures_keep_their_cause() {
        let error = launch_error(io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(matches!(error, TokenError::CouldNotRunGh(_)));
        assert!(error.source().is_some());
    }

    #[test]
    fn errors_say_what_to_do() {
        assert!(
            TokenError::GhNotInstalled
                .to_string()
                .contains("gh auth login")
        );
        assert!(
            TokenError::NotLoggedIn
                .to_string()
                .contains("gh auth login")
        );
    }
}
