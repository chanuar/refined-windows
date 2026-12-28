use refined_windows_core::version::Version;
use serde::Deserialize;

use super::client::{FetchError, HttpResponse, TransportError};
use super::parse::{ParseError, malformed};

/// Asks without an account, so it also works for those who do not use the GitHub CLI.
pub trait ReleaseTransport {
    fn get_latest_release(&self) -> Result<HttpResponse, TransportError>;
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

pub fn latest_release(transport: &impl ReleaseTransport) -> Result<Version, FetchError> {
    let response = transport
        .get_latest_release()
        .map_err(FetchError::Transport)?;
    response.check()?;
    let release: Release = serde_json::from_slice(&response.body)
        .map_err(|error| FetchError::Response(malformed(&error)))?;
    Version::parse(&release.tag_name).ok_or(FetchError::Response(ParseError::MissingData))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answering(u16, &'static str);

    impl ReleaseTransport for Answering {
        fn get_latest_release(&self) -> Result<HttpResponse, TransportError> {
            Ok(HttpResponse {
                status: self.0,
                rate_limit_remaining: None,
                body: self.1.as_bytes().to_vec(),
            })
        }
    }

    #[test]
    fn the_version_comes_from_the_tag() {
        let answer = Answering(
            200,
            r#"{"tag_name":"v0.7.0","name":"Refined Windows 0.7.0"}"#,
        );
        assert_eq!(
            latest_release(&answer).expect("release"),
            Version::parse("0.7.0").expect("version")
        );
    }

    #[test]
    fn a_tag_that_is_not_a_version_is_not_offered() {
        let answer = Answering(200, r#"{"tag_name":"nightly"}"#);
        assert!(matches!(
            latest_release(&answer),
            Err(FetchError::Response(ParseError::MissingData))
        ));
    }

    #[test]
    fn a_refused_request_is_told_apart_from_too_many() {
        assert!(matches!(
            latest_release(&Answering(404, "{}")),
            Err(FetchError::HttpStatus(404))
        ));
        assert!(matches!(
            latest_release(&Answering(403, r#"{"message":"API rate limit exceeded"}"#)),
            Err(FetchError::RateLimited)
        ));
    }
}
