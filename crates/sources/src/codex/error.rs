use std::error::Error;
use std::fmt;
use std::io;
use std::time::Duration;

#[derive(Debug)]
pub enum CodexError {
    NotInstalled,
    Spawn(io::Error),
    Pipe(io::Error),
    MalformedMessage(serde_json::Error),
    Server { code: i64, message: String },
    MissingResult,
    ClosedEarly,
    TimedOut(Duration),
}

impl fmt::Display for CodexError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => formatter.write_str(
                "Codex was not found. Install the Codex CLI with `npm install -g @openai/codex` and sign in.",
            ),
            Self::Spawn(error) => write!(formatter, "could not start `codex app-server`: {error}"),
            Self::Pipe(error) => {
                write!(formatter, "lost the connection to `codex app-server`: {error}")
            }
            Self::MalformedMessage(error) => write!(
                formatter,
                "`codex app-server` sent a message that could not be read ({error}). Updating Codex may fix it."
            ),
            Self::Server { code, message } => write!(
                formatter,
                "`codex app-server` refused the request (error {code}): {message}"
            ),
            Self::MissingResult => {
                formatter.write_str("`codex app-server` answered without any rate limits")
            }
            Self::ClosedEarly => formatter.write_str(
                "`codex app-server` closed before answering. Run `codex` in a terminal to check that it works and you are signed in.",
            ),
            Self::TimedOut(limit) => write!(
                formatter,
                "`codex app-server` did not answer within {} seconds",
                limit.as_secs()
            ),
        }
    }
}

impl Error for CodexError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Spawn(error) | Self::Pipe(error) => Some(error),
            Self::MalformedMessage(error) => Some(error),
            Self::NotInstalled
            | Self::Server { .. }
            | Self::MissingResult
            | Self::ClosedEarly
            | Self::TimedOut(_) => None,
        }
    }
}
