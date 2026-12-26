use std::{error::Error, fmt, io, time::Duration};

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
    TimedOut(Duration),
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
            Self::TimedOut(limit) => write!(
                f,
                "GitHub CLI (gh) did not answer within {} seconds.",
                limit.as_secs()
            ),
        }
    }
}

impl Error for TokenError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CouldNotRunGh(error) => Some(error),
            Self::GhNotInstalled | Self::NotLoggedIn | Self::TimedOut(_) => None,
        }
    }
}

pub trait TokenSource {
    fn token(&self) -> Result<Token, TokenError>;
}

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
