use std::error::Error;
use std::fmt;
use std::io;
use std::time::Duration;

#[derive(Debug)]
pub enum ClaudeError {
    MalformedStatusLine(serde_json::Error),
    WriteRecord(io::Error),
    CliNotFound,
    CliSpawn(io::Error),
    CliOutput(io::Error),
    CliTimedOut(Duration),
    MalformedUsageOutput(serde_json::Error),
    UsageNotLocal,
}

impl fmt::Display for ClaudeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedStatusLine(error) => write!(
                formatter,
                "Claude Code sent status line data that could not be read ({error}). Updating Refined Windows may fix it."
            ),
            Self::WriteRecord(error) => {
                write!(formatter, "could not save the Claude limits: {error}")
            }
            Self::CliNotFound => formatter.write_str(
                "Claude Code was not found. Install Claude Code or the Claude desktop app and sign in.",
            ),
            Self::CliSpawn(error) => {
                write!(formatter, "could not start Claude Code to read /usage: {error}")
            }
            Self::CliOutput(error) => {
                write!(formatter, "could not read the answer of Claude Code to /usage: {error}")
            }
            Self::CliTimedOut(limit) => write!(
                formatter,
                "Claude Code did not answer /usage within {} seconds",
                limit.as_secs()
            ),
            Self::MalformedUsageOutput(error) => write!(
                formatter,
                "Claude Code answered /usage in a format that could not be read ({error}). Updating Refined Windows may fix it."
            ),
            Self::UsageNotLocal => formatter.write_str(
                "Claude Code sent /usage to a model instead of answering it locally, so Refined Windows stopped asking until it restarts. Updating Refined Windows may fix it.",
            ),
        }
    }
}

impl Error for ClaudeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::MalformedStatusLine(error) | Self::MalformedUsageOutput(error) => Some(error),
            Self::WriteRecord(error) | Self::CliSpawn(error) | Self::CliOutput(error) => {
                Some(error)
            }
            Self::CliNotFound | Self::CliTimedOut(_) | Self::UsageNotLocal => None,
        }
    }
}
