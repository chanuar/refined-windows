use std::time::Duration;

use refined_windows_sources::github::{
    HttpResponse, ReleaseTransport, Token, Transport, TransportError,
};

use crate::error::NetError;
use crate::request::{Header, RawResponse, Request};
use crate::session::WinHttpSession;

pub const USER_AGENT: &str = concat!("refined-windows/", env!("CARGO_PKG_VERSION"));
pub const TIMEOUT: Duration = Duration::from_secs(15);

const GITHUB_API_HOST: &str = "api.github.com";
const GRAPHQL_PATH: &str = "/graphql";
const LATEST_RELEASE_PATH: &str = "/repos/chanuar/refined-windows/releases/latest";
const RATE_LIMIT_REMAINING: &str = "x-ratelimit-remaining";
const JSON: &str = "application/json";

pub struct WinHttpTransport {
    session: WinHttpSession,
}

impl WinHttpTransport {
    pub fn new() -> Result<Self, NetError> {
        Ok(Self::with_session(WinHttpSession::open(
            USER_AGENT, TIMEOUT,
        )?))
    }

    pub const fn with_session(session: WinHttpSession) -> Self {
        Self { session }
    }
}

impl Transport for WinHttpTransport {
    fn post_graphql(&self, body: &str, token: &Token) -> Result<HttpResponse, TransportError> {
        let raw = {
            let authorization = authorization(token);
            let headers = [
                Header::new("Authorization", &authorization),
                Header::new("Content-Type", JSON),
                Header::new("Accept", JSON),
            ];
            self.session.post(&Request {
                host: GITHUB_API_HOST,
                path: GRAPHQL_PATH,
                headers: &headers,
                body: body.as_bytes(),
                response_headers: &[RATE_LIMIT_REMAINING],
            })
        };
        raw.map(http_response)
            .map_err(|error| transport_error(&error))
    }
}

impl ReleaseTransport for WinHttpTransport {
    fn get_latest_release(&self) -> Result<HttpResponse, TransportError> {
        self.session
            .get(&Request {
                host: GITHUB_API_HOST,
                path: LATEST_RELEASE_PATH,
                headers: &[Header::new("Accept", JSON)],
                body: &[],
                response_headers: &[RATE_LIMIT_REMAINING],
            })
            .map(http_response)
            .map_err(|error| transport_error(&error))
    }
}

fn authorization(token: &Token) -> String {
    const SCHEME: &str = "bearer ";
    let mut value = String::with_capacity(SCHEME.len() + token.secret().len());
    value.push_str(SCHEME);
    value.push_str(token.secret());
    value
}

fn http_response(raw: RawResponse) -> HttpResponse {
    HttpResponse {
        status: raw.status,
        rate_limit_remaining: raw.header(RATE_LIMIT_REMAINING).map(str::to_owned),
        body: raw.body,
    }
}

fn transport_error(error: &NetError) -> TransportError {
    if error.is_offline() {
        TransportError::offline(error.to_string())
    } else {
        TransportError::new(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_sources::github::GRAPHQL_ENDPOINT;

    use super::*;
    use crate::error::Step;

    #[test]
    fn host_and_path_match_the_graphql_endpoint() {
        assert_eq!(
            format!("https://{GITHUB_API_HOST}{GRAPHQL_PATH}"),
            GRAPHQL_ENDPOINT
        );
    }

    #[test]
    fn the_token_is_sent_as_a_bearer_credential() {
        let token = Token::new("invented-token").unwrap();
        assert_eq!(authorization(&token), "bearer invented-token");
    }

    #[test]
    fn the_requests_left_are_copied_into_the_response() {
        let raw = RawResponse {
            status: 200,
            headers: vec![("x-ratelimit-remaining".to_owned(), "4987".to_owned())],
            body: b"{}".to_vec(),
        };
        assert_eq!(
            http_response(raw),
            HttpResponse {
                status: 200,
                rate_limit_remaining: Some("4987".to_owned()),
                body: b"{}".to_vec(),
            }
        );
    }

    #[test]
    fn a_missing_rate_limit_header_is_none() {
        let raw = RawResponse {
            status: 502,
            headers: Vec::new(),
            body: Vec::new(),
        };
        let response = http_response(raw);
        assert_eq!(response.status, 502);
        assert_eq!(response.rate_limit_remaining, None);
    }

    #[test]
    fn only_a_server_out_of_reach_means_no_connection() {
        let failed = |code| {
            transport_error(&NetError::Win32 {
                step: Step::SendRequest,
                code,
            })
        };
        assert!(failed(12007).is_offline());
        assert!(failed(12029).is_offline());
        assert!(!failed(12175).is_offline());
        assert!(!transport_error(&NetError::ResponseTooLarge { limit: 1 }).is_offline());
    }

    #[test]
    fn transport_errors_carry_the_win32_code() {
        let error = transport_error(&NetError::Win32 {
            step: Step::ReceiveResponse,
            code: 12002,
        });
        assert!(error.to_string().contains("Win32 error 12002"));
    }
}
