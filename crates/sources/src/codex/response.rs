use std::time::Duration;

use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow};
use serde::Deserialize;

use super::CodexError;
use super::windows::sorted_by_length;

const SIGNED_OUT_MESSAGE: &str = "authentication required";

#[derive(Debug, Clone, PartialEq)]
pub struct CodexLimits {
    pub limits: UsageLimits,
    pub plan: Option<Plan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Free,
    Go,
    Plus,
    Pro,
    ProLite,
    ProMax,
    Team,
    Business,
    Enterprise,
    Edu,
    Other(String),
}

impl Plan {
    pub fn name(&self) -> &str {
        match self {
            Self::Free => "Free",
            Self::Go => "Go",
            Self::Plus => "Plus",
            Self::Pro => "Pro",
            Self::ProLite => "Pro Lite",
            Self::ProMax => "Pro Max",
            Self::Team => "Team",
            Self::Business => "Business",
            Self::Enterprise => "Enterprise",
            Self::Edu => "Edu",
            Self::Other(name) => name,
        }
    }

    pub(super) fn from_wire_name(name: &str) -> Option<Self> {
        let plan = match name {
            "unknown" => return None,
            "free" => Self::Free,
            "go" => Self::Go,
            "plus" => Self::Plus,
            "pro" => Self::Pro,
            "prolite" => Self::ProLite,
            "promax" => Self::ProMax,
            "team" => Self::Team,
            "business" => Self::Business,
            "enterprise" => Self::Enterprise,
            "edu" => Self::Edu,
            other => Self::Other(other.to_owned()),
        };
        Some(plan)
    }
}

pub(super) fn parse_rate_limits_response(json: &str) -> Result<CodexLimits, CodexError> {
    let response: Response = serde_json::from_str(json).map_err(CodexError::MalformedMessage)?;
    if let Some(error) = response.error {
        return Err(error.into());
    }
    let result = response.result.ok_or(CodexError::MissingResult)?;
    let read = CodexLimits::from(result.rate_limits);
    if read.limits.is_empty() {
        return Err(CodexError::MissingResult);
    }
    Ok(read)
}

#[derive(Debug, Deserialize)]
pub(super) struct ServerError {
    code: i64,
    message: String,
}

impl From<ServerError> for CodexError {
    fn from(error: ServerError) -> Self {
        if error.message.contains(SIGNED_OUT_MESSAGE) {
            return Self::NotSignedIn;
        }
        Self::Server {
            code: error.code,
            message: error.message,
        }
    }
}

#[derive(Deserialize)]
struct Response {
    result: Option<RateLimitsResult>,
    error: Option<ServerError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitsResult {
    rate_limits: RateLimitSnapshot,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitSnapshot {
    primary: Option<RateLimitWindow>,
    secondary: Option<RateLimitWindow>,
    plan_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitWindow {
    used_percent: f64,
    window_duration_mins: Option<i64>,
    resets_at: Option<i64>,
}

impl From<RateLimitSnapshot> for CodexLimits {
    fn from(snapshot: RateLimitSnapshot) -> Self {
        Self {
            limits: sorted_by_length(
                snapshot
                    .primary
                    .and_then(RateLimitWindow::into_usage_window),
                snapshot
                    .secondary
                    .and_then(RateLimitWindow::into_usage_window),
            ),
            plan: snapshot.plan_type.as_deref().and_then(Plan::from_wire_name),
        }
    }
}

impl RateLimitWindow {
    fn into_usage_window(self) -> Option<UsageWindow> {
        let minutes = u64::try_from(self.window_duration_mins?).ok()?;
        let length = Duration::from_secs(minutes.checked_mul(60)?);
        Some(UsageWindow {
            used: Percent::new(self.used_percent)?,
            length,
            resets_at: self.resets_at.map(Timestamp::from_unix_seconds),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_RESPONSE: &str = r#"{
        "id": 2,
        "result": {
            "accountId": "account-fixture",
            "rateLimits": {
                "limitId": "codex",
                "primary": { "usedPercent": 37, "windowDurationMins": 300, "resetsAt": 1900003600 },
                "secondary": { "usedPercent": 12, "windowDurationMins": 10080, "resetsAt": 1900500000 },
                "credits": { "hasCredits": false, "unlimited": false, "balance": null },
                "planType": "plus",
                "rateLimitReachedType": null
            },
            "rateLimitsByLimitId": {
                "codex": {
                    "primary": { "usedPercent": 37, "windowDurationMins": 300, "resetsAt": 1900003600 }
                }
            }
        }
    }"#;

    fn window(used: f64, minutes: u64, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_mins(minutes),
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    fn response_with_snapshot(snapshot: &str) -> String {
        format!(r#"{{"id":2,"result":{{"rateLimits":{snapshot}}}}}"#)
    }

    #[test]
    fn primary_becomes_the_short_window_and_secondary_the_weekly_one() {
        let parsed = parse_rate_limits_response(FULL_RESPONSE).expect("valid response");
        assert_eq!(
            parsed,
            CodexLimits {
                limits: UsageLimits {
                    short: Some(window(37.0, 300, 1_900_003_600)),
                    weekly: Some(window(12.0, 10_080, 1_900_500_000)),
                },
                plan: Some(Plan::Plus),
            }
        );
    }

    #[test]
    fn a_weekly_window_sent_first_is_still_the_weekly_one() {
        let json = response_with_snapshot(
            r#"{"primary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":1900500000},"secondary":null}"#,
        );
        let limits = parse_rate_limits_response(&json)
            .expect("valid response")
            .limits;
        assert_eq!(limits.short, None);
        assert_eq!(limits.weekly, Some(window(12.0, 10_080, 1_900_500_000)));
    }

    #[test]
    fn a_null_window_is_absent() {
        let json = response_with_snapshot(
            r#"{"primary":null,"secondary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":1900500000},"planType":"pro"}"#,
        );
        let parsed = parse_rate_limits_response(&json).expect("valid response");
        assert_eq!(parsed.limits.short, None);
        assert_eq!(
            parsed.limits.weekly,
            Some(window(12.0, 10_080, 1_900_500_000))
        );
        assert_eq!(parsed.plan, Some(Plan::Pro));
    }

    #[test]
    fn a_window_needs_a_length_but_not_a_reset_time() {
        let json = response_with_snapshot(
            r#"{
                "primary": { "usedPercent": 40, "windowDurationMins": 300, "resetsAt": null },
                "secondary": { "usedPercent": 40, "resetsAt": 1900500000 }
            }"#,
        );
        let limits = parse_rate_limits_response(&json)
            .expect("one window")
            .limits;
        assert_eq!(
            limits.short,
            Some(UsageWindow {
                resets_at: None,
                ..window(40.0, 300, 0)
            })
        );
        assert_eq!(limits.weekly, None);
    }

    #[test]
    fn a_window_with_negative_length_is_absent() {
        let json = response_with_snapshot(
            r#"{"primary":{"usedPercent":5,"windowDurationMins":-300,"resetsAt":1900003600},"secondary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":1900500000}}"#,
        );
        let parsed = parse_rate_limits_response(&json).expect("valid response");
        assert_eq!(parsed.limits.short, None);
        assert!(parsed.limits.weekly.is_some());
    }

    #[test]
    fn used_percent_is_clamped_to_the_valid_range() {
        let json = response_with_snapshot(
            r#"{
                "primary": { "usedPercent": 130, "windowDurationMins": 300, "resetsAt": 1900003600 },
                "secondary": { "usedPercent": -4, "windowDurationMins": 10080, "resetsAt": 1900500000 }
            }"#,
        );
        let limits = parse_rate_limits_response(&json)
            .expect("valid response")
            .limits;
        assert_eq!(limits.short.map(|w| w.used.value()), Some(100.0));
        assert_eq!(limits.weekly.map(|w| w.used.value()), Some(0.0));
    }

    #[test]
    fn plan_names_map_to_known_plans_or_other() {
        assert_eq!(Plan::from_wire_name("team"), Some(Plan::Team));
        assert_eq!(Plan::from_wire_name("prolite"), Some(Plan::ProLite));
        assert_eq!(
            Plan::from_wire_name("edu_plus"),
            Some(Plan::Other("edu_plus".to_owned()))
        );
        assert_eq!(Plan::from_wire_name("unknown"), None);
    }

    #[test]
    fn a_missing_plan_is_none() {
        let json = response_with_snapshot(
            r#"{"primary":{"usedPercent":5,"windowDurationMins":300,"resetsAt":1900003600}}"#,
        );
        let parsed = parse_rate_limits_response(&json).expect("valid response");
        assert_eq!(parsed.plan, None);
    }

    #[test]
    fn an_error_response_becomes_a_server_error() {
        let json = r#"{"id":2,"error":{"code":-32600,"message":"not signed in","data":null}}"#;
        let error = parse_rate_limits_response(json).expect_err("error response");
        assert!(matches!(
            error,
            CodexError::Server { code: -32600, ref message } if message == "not signed in"
        ));
    }

    #[test]
    fn a_signed_out_codex_is_told_apart_from_other_errors() {
        let json = r#"{"id":2,"error":{"code":-32600,"message":"codex account authentication required to read rate limits"}}"#;
        let error = parse_rate_limits_response(json).expect_err("signed out");
        assert!(matches!(error, CodexError::NotSignedIn));
    }

    #[test]
    fn an_answer_without_windows_is_not_a_reading() {
        let json = r#"{"id":2,"result":{"rateLimits":{"primary":null,"secondary":null,"planType":"plus"}}}"#;
        let error = parse_rate_limits_response(json).expect_err("no windows");
        assert!(matches!(error, CodexError::MissingResult));
    }

    #[test]
    fn a_response_without_result_is_missing_result() {
        let error = parse_rate_limits_response(r#"{"id":2}"#).expect_err("no result");
        assert!(matches!(error, CodexError::MissingResult));
        let error = parse_rate_limits_response(r#"{"id":2,"result":null}"#).expect_err("null");
        assert!(matches!(error, CodexError::MissingResult));
    }

    #[test]
    fn text_that_is_not_json_is_malformed() {
        let error = parse_rate_limits_response("rate limits: 37%").expect_err("not json");
        assert!(matches!(error, CodexError::MalformedMessage(_)));
    }

    #[test]
    fn a_result_without_rate_limits_is_malformed() {
        let error =
            parse_rate_limits_response(r#"{"id":2,"result":{}}"#).expect_err("no rateLimits");
        assert!(matches!(error, CodexError::MalformedMessage(_)));
    }
}
