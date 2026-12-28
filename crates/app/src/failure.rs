use refined_windows_core::freshness::Source;
use refined_windows_sources::claude::ClaudeError;
use refined_windows_sources::codex::CodexError;
use refined_windows_sources::github::{FetchError, ParseError, TokenError};
use refined_windows_sources::gitlab::GitLabError;
use refined_windows_sources::why_unreadable;

use crate::language::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    NotInstalled,
    NotSignedIn,
    DidNotStart,
    NoAnswer,
    Offline,
    Unreachable,
    RateLimited,
    Refused,
    Unreadable,
    NoLimits,
    StoppedAsking,
}

impl Cause {
    pub(crate) fn text(self, source: Source, locale: Locale) -> &'static str {
        match source {
            Source::Codex => self.codex_text(locale),
            Source::Claude => self.claude_text(locale),
            Source::GitHub => self.github_text(locale),
            Source::GitLab => self.gitlab_text(locale),
        }
    }

    const fn codex_text(self, locale: Locale) -> &'static str {
        match self {
            Self::NotInstalled => locale.pick("No se ha encontrado Codex", "Codex was not found"),
            Self::NotSignedIn => locale.pick(
                "Inicia sesión en Codex con codex login",
                "Sign in to Codex with codex login",
            ),
            Self::DidNotStart => {
                locale.pick("No se ha podido abrir Codex", "Codex could not be opened")
            }
            Self::NoAnswer | Self::Offline | Self::Unreachable => {
                locale.pick("Codex no ha respondido", "Codex did not answer")
            }
            Self::RateLimited | Self::Refused => locale.pick(
                "Codex ha rechazado la consulta",
                "Codex refused the request",
            ),
            Self::Unreadable => locale.pick(
                "No se ha entendido la respuesta de Codex",
                "The answer from Codex could not be read",
            ),
            Self::NoLimits | Self::StoppedAsking => {
                locale.pick("Codex no ha dado ningún límite", "Codex gave no limits")
            }
        }
    }

    const fn claude_text(self, locale: Locale) -> &'static str {
        match self {
            Self::NotInstalled => locale.pick(
                "No se ha encontrado Claude Code",
                "Claude Code was not found",
            ),
            Self::NotSignedIn => {
                locale.pick("Inicia sesión en Claude Code", "Sign in to Claude Code")
            }
            Self::DidNotStart => locale.pick(
                "No se ha podido abrir Claude Code",
                "Claude Code could not be opened",
            ),
            Self::NoAnswer | Self::Offline | Self::Unreachable => {
                locale.pick("Claude Code no ha respondido", "Claude Code did not answer")
            }
            Self::RateLimited | Self::Refused => locale.pick(
                "Claude Code ha rechazado la consulta",
                "Claude Code refused the request",
            ),
            Self::Unreadable => locale.pick(
                "No se ha entendido la respuesta de Claude Code",
                "The answer from Claude Code could not be read",
            ),
            Self::NoLimits => locale.pick(
                "Claude Code no ha dado ningún límite",
                "Claude Code gave no limits",
            ),
            Self::StoppedAsking => locale.pick(
                "Consulta detenida para no gastar tu uso de Claude",
                "Stopped asking to avoid spending your Claude usage",
            ),
        }
    }

    const fn gitlab_text(self, locale: Locale) -> &'static str {
        match self {
            Self::NotInstalled => {
                locale.pick("falta GitLab CLI (glab)", "GitLab CLI (glab) is missing")
            }
            Self::NotSignedIn => locale.pick(
                "inicia sesión con glab auth login",
                "sign in with glab auth login",
            ),
            Self::DidNotStart => locale.pick(
                "no se ha podido abrir GitLab CLI (glab)",
                "GitLab CLI (glab) could not be opened",
            ),
            Self::NoAnswer => locale.pick(
                "GitLab CLI (glab) no ha respondido",
                "GitLab CLI (glab) did not answer",
            ),
            Self::Offline | Self::Unreachable => locale.pick(
                "no se ha podido conectar con GitLab",
                "could not connect to GitLab",
            ),
            Self::RateLimited => locale.pick(
                "límite de consultas a GitLab alcanzado",
                "GitLab request limit reached",
            ),
            Self::Refused => locale.pick("GitLab ha devuelto un error", "GitLab returned an error"),
            Self::Unreadable | Self::NoLimits | Self::StoppedAsking => locale.pick(
                "respuesta de GitLab no válida",
                "invalid answer from GitLab",
            ),
        }
    }

    const fn github_text(self, locale: Locale) -> &'static str {
        match self {
            Self::NotInstalled => {
                locale.pick("falta GitHub CLI (gh)", "GitHub CLI (gh) is missing")
            }
            Self::NotSignedIn => locale.pick(
                "inicia sesión con gh auth login",
                "sign in with gh auth login",
            ),
            Self::DidNotStart => locale.pick(
                "no se ha podido abrir GitHub CLI (gh)",
                "GitHub CLI (gh) could not be opened",
            ),
            Self::NoAnswer => locale.pick(
                "GitHub CLI (gh) no ha respondido",
                "GitHub CLI (gh) did not answer",
            ),
            Self::Offline => locale.pick("sin conexión", "offline"),
            Self::Unreachable => locale.pick(
                "no se ha podido conectar con GitHub",
                "could not connect to GitHub",
            ),
            Self::RateLimited => locale.pick(
                "límite de consultas a GitHub alcanzado",
                "GitHub request limit reached",
            ),
            Self::Refused => locale.pick("GitHub ha devuelto un error", "GitHub returned an error"),
            Self::Unreadable | Self::NoLimits | Self::StoppedAsking => locale.pick(
                "respuesta de GitHub no válida",
                "invalid answer from GitHub",
            ),
        }
    }
}

/// A cause for the user and the detail that goes to the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) cause: Cause,
    pub(crate) detail: String,
}

impl Failure {
    pub(crate) fn of<E: Loggable>(error: &E) -> Self
    where
        for<'a> Cause: From<&'a E>,
    {
        Self {
            cause: Cause::from(error),
            detail: error.for_the_log(),
        }
    }
}

/// The messages of these errors can quote what a service said, and the log is there to be shared.
pub(crate) trait Loggable {
    fn for_the_log(&self) -> String;
}

impl Loggable for GitLabError {
    fn for_the_log(&self) -> String {
        match self {
            Self::NotInstalled => "glab was not found".to_owned(),
            Self::CouldNotRun(error) => format!("glab could not be run: {error}"),
            Self::TimedOut(limit) => format!("no answer in {} seconds", limit.as_secs()),
            Self::NotSignedIn => "not signed in".to_owned(),
            Self::Unreachable => "could not be reached".to_owned(),
            Self::RateLimited => "too many requests".to_owned(),
            Self::Refused => "refused the request".to_owned(),
            Self::Malformed => "the answer could not be read".to_owned(),
        }
    }
}

impl Loggable for CodexError {
    fn for_the_log(&self) -> String {
        match self {
            Self::NotInstalled => "codex was not found".to_owned(),
            Self::NotSignedIn => "not signed in".to_owned(),
            Self::Spawn(error) => format!("codex could not be run: {error}"),
            Self::Pipe(error) => format!("the connection was lost: {error}"),
            Self::MalformedMessage(error) => {
                format!("the answer could not be read: {}", why_unreadable(error))
            }
            Self::Server { code, .. } => format!("refused the request with error {code}"),
            Self::MissingResult => "answered without limits".to_owned(),
            Self::ClosedEarly => "closed before answering".to_owned(),
            Self::TimedOut(limit) => format!("no answer in {} seconds", limit.as_secs()),
            Self::NoSessionFile => "there are no session files".to_owned(),
            Self::SessionRead(error) => format!("the session file could not be read: {error}"),
            Self::NoLimitsInSession => "the session file has no limits".to_owned(),
        }
    }
}

impl Loggable for ClaudeError {
    fn for_the_log(&self) -> String {
        match self {
            Self::CliNotFound => "claude was not found".to_owned(),
            Self::CliSpawn(error) => format!("claude could not be run: {error}"),
            Self::CliOutput(error) => format!("the connection was lost: {error}"),
            Self::CliTimedOut(limit) => format!("no answer in {} seconds", limit.as_secs()),
            Self::MalformedStatusLine(error) | Self::MalformedUsageOutput(error) => {
                format!("the answer could not be read: {}", why_unreadable(error))
            }
            Self::WriteRecord(error) => format!("the limits could not be saved: {error}"),
            Self::UsageNotLocal => "/usage reached a model, so it is not asked again".to_owned(),
        }
    }
}

impl Loggable for FetchError {
    fn for_the_log(&self) -> String {
        match self {
            Self::Token(TokenError::GhNotInstalled) => "gh was not found".to_owned(),
            Self::Token(TokenError::NotLoggedIn) => "not signed in".to_owned(),
            Self::Token(TokenError::CouldNotRunGh(error)) => {
                format!("gh could not be run: {error}")
            }
            Self::Token(TokenError::TimedOut(limit)) => {
                format!("no answer from gh in {} seconds", limit.as_secs())
            }
            Self::Transport(error) => error.to_string(),
            Self::Unauthorized => "HTTP status 401".to_owned(),
            Self::RateLimited => "too many requests".to_owned(),
            Self::HttpStatus(status) => format!("HTTP status {status}"),
            Self::Response(ParseError::GraphQl { errors }) => {
                let kinds: Vec<&str> = errors
                    .iter()
                    .map(|error| error.kind.as_deref().unwrap_or("no type"))
                    .collect();
                format!("refused the request ({})", kinds.join(", "))
            }
            Self::Response(ParseError::Malformed { reason }) => {
                format!("the answer could not be read: {reason}")
            }
            Self::Response(ParseError::MissingData) => "answered without data".to_owned(),
        }
    }
}

impl From<&GitLabError> for Cause {
    fn from(error: &GitLabError) -> Self {
        match error {
            GitLabError::NotInstalled => Self::NotInstalled,
            GitLabError::CouldNotRun(_) => Self::DidNotStart,
            GitLabError::TimedOut(_) => Self::NoAnswer,
            GitLabError::NotSignedIn => Self::NotSignedIn,
            GitLabError::Unreachable => Self::Unreachable,
            GitLabError::RateLimited => Self::RateLimited,
            GitLabError::Refused => Self::Refused,
            GitLabError::Malformed => Self::Unreadable,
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
            FetchError::Transport(error) if error.is_offline() => Self::Offline,
            FetchError::Transport(_) => Self::Unreachable,
            FetchError::RateLimited => Self::RateLimited,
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
    use refined_windows_sources::github::{GraphQlError, TransportError};

    use super::*;
    use crate::language::tests::SPANISH;

    #[test]
    fn a_signed_out_gh_is_not_a_lost_connection() {
        let signed_out = Cause::from(&FetchError::Token(TokenError::NotLoggedIn));
        let offline = Cause::from(&FetchError::Transport(TransportError::offline("no route")));
        let closed = Cause::from(&FetchError::Transport(TransportError::new("closed")));
        assert_eq!(closed, Cause::Unreachable);
        assert_eq!(
            signed_out.text(Source::GitHub, SPANISH),
            "inicia sesión con gh auth login"
        );
        assert_eq!(offline.text(Source::GitHub, SPANISH), "sin conexión");
    }

    #[test]
    fn the_log_never_quotes_what_a_service_said() {
        let github = FetchError::Response(ParseError::GraphQl {
            errors: vec![GraphQlError {
                kind: Some("FORBIDDEN".to_owned()),
                message: "private-org/secret-project".to_owned(),
            }],
        });
        assert_eq!(github.for_the_log(), "refused the request (FORBIDDEN)");
        let codex = CodexError::Server {
            code: -32600,
            message: "ana@example.com".to_owned(),
        };
        assert_eq!(codex.for_the_log(), "refused the request with error -32600");
    }

    #[test]
    fn a_refused_token_asks_to_sign_in() {
        assert_eq!(Cause::from(&FetchError::Unauthorized), Cause::NotSignedIn);
    }

    #[test]
    fn each_service_names_itself() {
        assert_eq!(
            Cause::NotInstalled.text(Source::Codex, SPANISH),
            "No se ha encontrado Codex"
        );
        assert_eq!(
            Cause::NotInstalled.text(Source::Claude, SPANISH),
            "No se ha encontrado Claude Code"
        );
    }
}
