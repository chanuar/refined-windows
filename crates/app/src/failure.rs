use refined_windows_core::freshness::Source;
use refined_windows_sources::claude::ClaudeError;
use refined_windows_sources::codex::CodexError;
use refined_windows_sources::github::{FetchError, ParseError, TokenError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    NotInstalled,
    NotSignedIn,
    DidNotStart,
    NoAnswer,
    Offline,
    RateLimited,
    Refused,
    Unreadable,
    NoLimits,
    StoppedAsking,
}

impl Cause {
    pub(crate) fn text(self, source: Source) -> &'static str {
        match source {
            Source::Codex => self.codex_text(),
            Source::Claude => self.claude_text(),
            Source::GitHub => self.github_text(),
        }
    }

    const fn codex_text(self) -> &'static str {
        match self {
            Self::NotInstalled => "No se ha encontrado Codex",
            Self::NotSignedIn => "Inicia sesión en Codex con codex login",
            Self::DidNotStart => "No se ha podido abrir Codex",
            Self::NoAnswer | Self::Offline => "Codex no ha respondido",
            Self::RateLimited | Self::Refused => "Codex ha rechazado la consulta",
            Self::Unreadable => "No se ha entendido la respuesta de Codex",
            Self::NoLimits | Self::StoppedAsking => "Codex no ha dado ningún límite",
        }
    }

    const fn claude_text(self) -> &'static str {
        match self {
            Self::NotInstalled => "No se ha encontrado Claude Code",
            Self::NotSignedIn => "Inicia sesión en Claude Code",
            Self::DidNotStart => "No se ha podido abrir Claude Code",
            Self::NoAnswer | Self::Offline => "Claude Code no ha respondido",
            Self::RateLimited | Self::Refused => "Claude Code ha rechazado la consulta",
            Self::Unreadable => "No se ha entendido la respuesta de Claude Code",
            Self::NoLimits => "Claude Code no ha dado ningún límite",
            Self::StoppedAsking => "Consulta detenida para no gastar tu uso de Claude",
        }
    }

    const fn github_text(self) -> &'static str {
        match self {
            Self::NotInstalled => "falta GitHub CLI (gh)",
            Self::NotSignedIn => "inicia sesión con gh auth login",
            Self::DidNotStart => "no se ha podido abrir GitHub CLI (gh)",
            Self::NoAnswer => "GitHub CLI (gh) no ha respondido",
            Self::Offline => "sin conexión",
            Self::RateLimited => "límite de consultas a GitHub alcanzado",
            Self::Refused => "GitHub ha devuelto un error",
            Self::Unreadable | Self::NoLimits | Self::StoppedAsking => {
                "respuesta de GitHub no válida"
            }
        }
    }
}

impl From<&CodexError> for Cause {
    fn from(error: &CodexError) -> Self {
        match error {
            CodexError::NotInstalled => Self::NotInstalled,
            CodexError::NotSignedIn => Self::NotSignedIn,
            CodexError::Spawn(_) => Self::DidNotStart,
            CodexError::Pipe(_) | CodexError::ClosedEarly | CodexError::TimedOut(_) => {
                Self::NoAnswer
            }
            CodexError::Server { .. } => Self::Refused,
            CodexError::MalformedMessage(_) | CodexError::SessionRead(_) => Self::Unreadable,
            CodexError::MissingResult
            | CodexError::NoSessionFile
            | CodexError::NoLimitsInSession => Self::NoLimits,
        }
    }
}

impl From<&ClaudeError> for Cause {
    fn from(error: &ClaudeError) -> Self {
        match error {
            ClaudeError::CliNotFound => Self::NotInstalled,
            ClaudeError::CliSpawn(_) => Self::DidNotStart,
            ClaudeError::CliOutput(_) | ClaudeError::CliTimedOut(_) => Self::NoAnswer,
            ClaudeError::UsageNotLocal => Self::StoppedAsking,
            ClaudeError::MalformedStatusLine(_)
            | ClaudeError::MalformedUsageOutput(_)
            | ClaudeError::WriteRecord(_) => Self::Unreadable,
        }
    }
}

impl From<&FetchError> for Cause {
    fn from(error: &FetchError) -> Self {
        match error {
            FetchError::Token(TokenError::GhNotInstalled) => Self::NotInstalled,
            FetchError::Token(TokenError::NotLoggedIn) | FetchError::Unauthorized => {
                Self::NotSignedIn
            }
            FetchError::Token(TokenError::CouldNotRunGh(_)) => Self::DidNotStart,
            FetchError::Token(TokenError::TimedOut(_)) => Self::NoAnswer,
            FetchError::Transport(_) => Self::Offline,
            FetchError::RateLimited { .. } => Self::RateLimited,
            FetchError::HttpStatus(_) | FetchError::Response(ParseError::GraphQl { .. }) => {
                Self::Refused
            }
            FetchError::Response(ParseError::Malformed { .. } | ParseError::MissingData) => {
                Self::Unreadable
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_sources::github::TransportError;

    use super::*;

    #[test]
    fn a_signed_out_gh_is_not_a_lost_connection() {
        let signed_out = Cause::from(&FetchError::Token(TokenError::NotLoggedIn));
        let offline = Cause::from(&FetchError::Transport(TransportError::new("no route")));
        assert_eq!(
            signed_out.text(Source::GitHub),
            "inicia sesión con gh auth login"
        );
        assert_eq!(offline.text(Source::GitHub), "sin conexión");
    }

    #[test]
    fn a_refused_token_asks_to_sign_in() {
        assert_eq!(Cause::from(&FetchError::Unauthorized), Cause::NotSignedIn);
    }

    #[test]
    fn each_service_names_itself() {
        assert_eq!(
            Cause::NotInstalled.text(Source::Codex),
            "No se ha encontrado Codex"
        );
        assert_eq!(
            Cause::NotInstalled.text(Source::Claude),
            "No se ha encontrado Claude Code"
        );
    }
}
