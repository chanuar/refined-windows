use std::time::Duration;
use std::{error::Error, fmt, io};

const SIGNED_OUT: [&str; 8] = [
    "http 401",
    ": 401 ",
    "unauthorized",
    "invalid_grant",
    "refresh the oauth2 token",
    "refresh token",
    "been authenticated with glab",
    "no token",
];
const RATE_LIMITED: [&str; 3] = ["http 429", ": 429 ", "too many requests"];
const UNREACHABLE: [&str; 9] = [
    "dial tcp",
    "no such host",
    "timeout",
    "deadline exceeded",
    "connection",
    "network is unreachable",
    "proxyconnect",
    "x509",
    "tls:",
];

#[derive(Debug)]
pub enum GitLabError {
    NotInstalled,
    CouldNotRun(io::Error),
    TimedOut(Duration),
    NotSignedIn,
    Unreachable,
    RateLimited,
    Refused,
    Malformed,
}

impl GitLabError {
    pub(super) fn from_complaint(complaint: &str) -> Self {
        let complaint = complaint.to_lowercase();
        let mentions = |texts: &[&str]| texts.iter().any(|text| complaint.contains(text));
        if mentions(&RATE_LIMITED) {
            Self::RateLimited
        } else if mentions(&SIGNED_OUT) {
            Self::NotSignedIn
        } else if mentions(&UNREACHABLE) {
            Self::Unreachable
        } else {
            Self::Refused
        }
    }
}

impl fmt::Display for GitLabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("The GitLab CLI (glab) is not installed."),
            Self::CouldNotRun(_) => f.write_str("Could not run the GitLab CLI (glab)."),
            Self::TimedOut(limit) => write!(
                f,
                "The GitLab CLI (glab) did not answer in {} seconds.",
                limit.as_secs()
            ),
            Self::NotSignedIn => {
                f.write_str("Not signed in to GitLab. Run `glab auth login` to sign in.")
            }
            Self::Unreachable => f.write_str("Could not reach GitLab."),
            Self::RateLimited => f.write_str("GitLab request limit reached."),
            Self::Refused => f.write_str("GitLab refused the request."),
            Self::Malformed => f.write_str("The answer from GitLab could not be read."),
        }
    }
}

impl Error for GitLabError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CouldNotRun(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_glab_complains_about_gives_the_cause() {
        let cause = |complaint| GitLabError::from_complaint(complaint);
        for signed_out in [
            "401 Unauthorized (HTTP 401)",
            "ERROR no GitLab instances have been authenticated with glab; run `glab auth login`",
            "failed to refresh the OAuth2 token",
            "x gitlab.example.com: API call failed: GET https://gitlab.example.com/api/v4/user: 401 {message: expired}",
        ] {
            assert!(matches!(cause(signed_out), GitLabError::NotSignedIn));
        }
        for unreachable in [
            "Get \"https://gitlab.example.com/api/v4/user\": dial tcp: lookup gitlab.example.com: no such host",
            "tls: failed to verify certificate: x509: certificate signed by unknown authority",
            "read tcp 192.0.2.5:54013->192.0.2.9:443: connection reset by peer",
        ] {
            assert!(matches!(cause(unreachable), GitLabError::Unreachable));
        }
        assert!(matches!(
            cause("glab: HTTP 429 Too Many Requests"),
            GitLabError::RateLimited
        ));
        assert!(matches!(cause("glab: HTTP 500"), GitLabError::Refused));
    }
}
