use std::{error::Error, fmt};

use refined_windows_core::time::Timestamp;

use super::model::GitHubSnapshot;
use super::parse::{GraphQlError, ParseError, parse_response};
use super::request::{QueryWindow, request_body};
use super::token::{Token, TokenError, TokenSource};

pub const GRAPHQL_ENDPOINT: &str = "https://api.github.com/graphql";

const UNAUTHORIZED: u16 = 401;
const FORBIDDEN: u16 = 403;
const TOO_MANY_REQUESTS: u16 = 429;

pub trait Transport {
    fn post_graphql(&self, body: &str, token: &Token) -> Result<HttpResponse, TransportError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub rate_limit_remaining: Option<String>,
    pub rate_limit_reset: Option<String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn rate_limit(&self) -> Option<RateLimit> {
        Some(RateLimit {
            remaining: self.rate_limit_remaining.as_deref()?.trim().parse().ok()?,
            resets_at: self.resets_at()?,
        })
    }

    fn resets_at(&self) -> Option<Timestamp> {
        let seconds = self.rate_limit_reset.as_deref()?.trim().parse().ok()?;
        Some(Timestamp::from_unix_seconds(seconds))
    }

    fn is_rate_limited(&self) -> bool {
        let exhausted = self.rate_limit().is_some_and(|limit| limit.remaining == 0);
        self.status == TOO_MANY_REQUESTS || (self.status == FORBIDDEN && exhausted)
    }

    const fn is_success(&self) -> bool {
        self.status >= 200 && self.status < 300
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub remaining: u32,
    pub resets_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    message: String,
}

impl TransportError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for TransportError {}

#[derive(Debug)]
pub struct Fetched {
    pub snapshot: GitHubSnapshot,
    pub rate_limit: Option<RateLimit>,
}

#[derive(Debug)]
pub enum FetchError {
    Token(TokenError),
    Transport(TransportError),
    Unauthorized,
    RateLimited { resets_at: Option<Timestamp> },
    HttpStatus(u16),
    Response(ParseError),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(error) => error.fmt(f),
            Self::Transport(error) => write!(f, "Could not reach GitHub: {error}"),
            Self::Unauthorized => f.write_str(
                "GitHub refused the GitHub CLI token. Run `gh auth login` to sign in again.",
            ),
            Self::RateLimited { .. } => {
                f.write_str("GitHub API rate limit reached. Data will refresh after it resets.")
            }
            Self::HttpStatus(status) => write!(f, "GitHub answered with HTTP status {status}."),
            Self::Response(error) => error.fmt(f),
        }
    }
}

impl Error for FetchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Token(error) => Some(error),
            Self::Transport(error) => Some(error),
            Self::Response(error) => Some(error),
            Self::Unauthorized | Self::RateLimited { .. } | Self::HttpStatus(_) => None,
        }
    }
}

pub struct GitHubClient<T, S> {
    transport: T,
    tokens: S,
    cached_token: Option<Token>,
}

impl<T: Transport, S: TokenSource> GitHubClient<T, S> {
    pub const fn new(transport: T, tokens: S) -> Self {
        Self {
            transport,
            tokens,
            cached_token: None,
        }
    }

    pub fn fetch(&mut self, now: Timestamp) -> Result<Fetched, FetchError> {
        let window = QueryWindow::ending_at(now);
        let body = request_body(window);
        let mut response = self.send(&body)?;
        if response.status == UNAUTHORIZED {
            self.cached_token = None;
            response = self.send(&body)?;
            if response.status == UNAUTHORIZED {
                self.cached_token = None;
                return Err(FetchError::Unauthorized);
            }
        }
        interpret(&response, window.runs_from())
    }

    fn send(&mut self, body: &str) -> Result<HttpResponse, FetchError> {
        let token = match self.cached_token.take() {
            Some(token) => token,
            None => self.tokens.token().map_err(FetchError::Token)?,
        };
        let response = self.transport.post_graphql(body, &token);
        self.cached_token = Some(token);
        response.map_err(FetchError::Transport)
    }
}

fn interpret(response: &HttpResponse, runs_from: Timestamp) -> Result<Fetched, FetchError> {
    let rate_limited = FetchError::RateLimited {
        resets_at: response.resets_at(),
    };
    if response.is_rate_limited() {
        return Err(rate_limited);
    }
    if !response.is_success() {
        return Err(FetchError::HttpStatus(response.status));
    }
    match parse_response(&response.body, runs_from) {
        Ok(snapshot) => Ok(Fetched {
            snapshot,
            rate_limit: response.rate_limit(),
        }),
        Err(ParseError::GraphQl { errors }) if errors.iter().any(GraphQlError::is_rate_limit) => {
            Err(rate_limited)
        }
        Err(error) => Err(FetchError::Response(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
    };

    use super::*;

    const FIXTURE: &str = include_str!("../../fixtures/github/response.json");
    const NOW: i64 = 1_798_203_723;
    const RESET: i64 = 1_798_205_400;

    struct FakeTransport {
        responses: RefCell<VecDeque<Result<HttpResponse, TransportError>>>,
        tokens_seen: RefCell<Vec<String>>,
    }

    impl FakeTransport {
        fn answering(responses: Vec<HttpResponse>) -> Self {
            Self::replying(responses.into_iter().map(Ok).collect())
        }

        fn failing(error: TransportError) -> Self {
            Self::replying(vec![Err(error)])
        }

        fn replying(replies: Vec<Result<HttpResponse, TransportError>>) -> Self {
            Self {
                responses: RefCell::new(replies.into()),
                tokens_seen: RefCell::new(Vec::new()),
            }
        }
    }

    impl Transport for &FakeTransport {
        fn post_graphql(&self, body: &str, token: &Token) -> Result<HttpResponse, TransportError> {
            assert!(body.contains("\"calendarFrom\":\"2025-12-26T00:00:00Z\""));
            self.tokens_seen
                .borrow_mut()
                .push(token.secret().to_owned());
            self.responses
                .borrow_mut()
                .pop_front()
                .expect("no more fake responses")
        }
    }

    #[derive(Default)]
    struct CountingTokens {
        issued: Cell<u32>,
    }

    impl TokenSource for &CountingTokens {
        fn token(&self) -> Result<Token, TokenError> {
            self.issued.set(self.issued.get() + 1);
            Ok(Token::new(&format!("invented-token-{}", self.issued.get())).unwrap())
        }
    }

    struct MissingGh;

    impl TokenSource for MissingGh {
        fn token(&self) -> Result<Token, TokenError> {
            Err(TokenError::GhNotInstalled)
        }
    }

    fn response(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            rate_limit_remaining: Some("4987".to_owned()),
            rate_limit_reset: Some(RESET.to_string()),
            body: body.as_bytes().to_vec(),
        }
    }

    fn exhausted(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            rate_limit_remaining: Some("0".to_owned()),
            rate_limit_reset: Some(RESET.to_string()),
            body: body.as_bytes().to_vec(),
        }
    }

    fn fetch_with(
        transport: &FakeTransport,
        tokens: &CountingTokens,
    ) -> Result<Fetched, FetchError> {
        GitHubClient::new(transport, tokens).fetch(Timestamp::from_unix_seconds(NOW))
    }

    #[test]
    fn a_successful_response_gives_the_snapshot_and_rate_limit() {
        let transport = FakeTransport::answering(vec![response(200, FIXTURE)]);
        let tokens = CountingTokens::default();
        let fetched = fetch_with(&transport, &tokens).unwrap();
        assert_eq!(fetched.snapshot.login, "ana-sample");
        assert_eq!(
            fetched.rate_limit,
            Some(RateLimit {
                remaining: 4987,
                resets_at: Timestamp::from_unix_seconds(RESET),
            })
        );
        assert_eq!(tokens.issued.get(), 1);
    }

    #[test]
    fn the_token_is_reused_between_fetches() {
        let transport =
            FakeTransport::answering(vec![response(200, FIXTURE), response(200, FIXTURE)]);
        let tokens = CountingTokens::default();
        let mut client = GitHubClient::new(&transport, &tokens);
        client.fetch(Timestamp::from_unix_seconds(NOW)).unwrap();
        client.fetch(Timestamp::from_unix_seconds(NOW)).unwrap();
        assert_eq!(tokens.issued.get(), 1);
        assert_eq!(
            *transport.tokens_seen.borrow(),
            ["invented-token-1", "invented-token-1"]
        );
    }

    #[test]
    fn a_401_fetches_a_new_token_and_retries_once() {
        let transport = FakeTransport::answering(vec![response(401, ""), response(200, FIXTURE)]);
        let tokens = CountingTokens::default();
        let fetched = fetch_with(&transport, &tokens).unwrap();
        assert_eq!(fetched.snapshot.login, "ana-sample");
        assert_eq!(
            *transport.tokens_seen.borrow(),
            ["invented-token-1", "invented-token-2"]
        );
    }

    #[test]
    fn two_401s_in_a_row_are_unauthorized() {
        let transport = FakeTransport::answering(vec![response(401, ""), response(401, "")]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(error, FetchError::Unauthorized));
        assert_eq!(transport.tokens_seen.borrow().len(), 2);
    }

    #[test]
    fn after_unauthorized_the_next_fetch_asks_for_a_new_token() {
        let transport = FakeTransport::answering(vec![
            response(401, ""),
            response(401, ""),
            response(200, FIXTURE),
        ]);
        let tokens = CountingTokens::default();
        let mut client = GitHubClient::new(&transport, &tokens);
        assert!(client.fetch(Timestamp::from_unix_seconds(NOW)).is_err());
        client.fetch(Timestamp::from_unix_seconds(NOW)).unwrap();
        assert_eq!(tokens.issued.get(), 3);
    }

    #[test]
    fn an_exhausted_rate_limit_reports_when_it_resets() {
        let transport = FakeTransport::answering(vec![exhausted(
            403,
            r#"{"message":"API rate limit exceeded"}"#,
        )]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        let FetchError::RateLimited { resets_at } = error else {
            panic!("expected a rate limit error, got {error:?}");
        };
        assert_eq!(resets_at, Some(Timestamp::from_unix_seconds(RESET)));
    }

    #[test]
    fn a_429_is_rate_limited_even_without_headers() {
        let transport = FakeTransport::answering(vec![HttpResponse {
            status: 429,
            rate_limit_remaining: None,
            rate_limit_reset: None,
            body: Vec::new(),
        }]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(error, FetchError::RateLimited { resets_at: None }));
    }

    #[test]
    fn a_graphql_rate_limit_error_is_rate_limited() {
        let body = r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#;
        let transport = FakeTransport::answering(vec![exhausted(200, body)]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(
            error,
            FetchError::RateLimited { resets_at: Some(at) } if at == Timestamp::from_unix_seconds(RESET)
        ));
    }

    #[test]
    fn a_403_with_quota_left_is_an_http_error() {
        let transport = FakeTransport::answering(vec![response(403, "")]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(error, FetchError::HttpStatus(403)));
    }

    #[test]
    fn server_errors_are_http_errors() {
        let transport = FakeTransport::answering(vec![response(502, "<html>Bad gateway</html>")]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(error, FetchError::HttpStatus(502)));
    }

    #[test]
    fn graphql_errors_are_response_errors() {
        let body = r#"{"data":null,"errors":[{"message":"Field 'nope' doesn't exist"}]}"#;
        let transport = FakeTransport::answering(vec![response(200, body)]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(
            error,
            FetchError::Response(ParseError::GraphQl { .. })
        ));
    }

    #[test]
    fn a_malformed_body_is_a_response_error() {
        let transport = FakeTransport::answering(vec![response(200, "{\"data\":")]);
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(
            error,
            FetchError::Response(ParseError::Malformed { .. })
        ));
    }

    #[test]
    fn transport_failures_are_reported() {
        let transport = FakeTransport::failing(TransportError::new("connection reset"));
        let tokens = CountingTokens::default();
        let error = fetch_with(&transport, &tokens).unwrap_err();
        assert!(matches!(error, FetchError::Transport(_)));
        assert_eq!(
            error.to_string(),
            "Could not reach GitHub: connection reset"
        );
    }

    #[test]
    fn token_failures_stop_before_sending() {
        let transport = FakeTransport::answering(Vec::new());
        let error = GitHubClient::new(&transport, MissingGh)
            .fetch(Timestamp::from_unix_seconds(NOW))
            .unwrap_err();
        assert!(matches!(
            error,
            FetchError::Token(TokenError::GhNotInstalled)
        ));
        assert!(transport.tokens_seen.borrow().is_empty());
    }

    #[test]
    fn unreadable_rate_limit_headers_are_ignored() {
        let response = HttpResponse {
            status: 200,
            rate_limit_remaining: Some("lots".to_owned()),
            rate_limit_reset: Some(RESET.to_string()),
            body: Vec::new(),
        };
        assert_eq!(response.rate_limit(), None);
    }
}
