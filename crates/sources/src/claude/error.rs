use std::error::Error;
use std::fmt;
use std::io;

#[derive(Debug)]
pub enum ClaudeError {
    MalformedStatusLine(serde_json::Error),
    WriteRecord(io::Error),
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
        }
    }
}

impl Error for ClaudeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::MalformedStatusLine(error) => Some(error),
            Self::WriteRecord(error) => Some(error),
        }
    }
}
