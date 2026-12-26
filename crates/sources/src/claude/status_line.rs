use std::time::Duration;

use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow};
use serde::Deserialize;

use super::ClaudeError;

pub const SHORT_WINDOW: Duration = Duration::from_hours(5);
pub const WEEKLY_WINDOW: Duration = Duration::from_hours(7 * 24);

pub fn parse_status_line(json: &[u8]) -> Result<UsageLimits, ClaudeError> {
    let input: StatusLineInput =
        serde_json::from_slice(json).map_err(ClaudeError::MalformedStatusLine)?;
    Ok(input.rate_limits.map_or_default(RateLimits::into_limits))
}

#[derive(Deserialize)]
struct StatusLineInput {
    rate_limits: Option<RateLimits>,
}

#[derive(Deserialize)]
struct RateLimits {
    five_hour: Option<RateLimitWindow>,
    seven_day: Option<RateLimitWindow>,
}

#[derive(Deserialize)]
struct RateLimitWindow {
    used_percentage: Option<f64>,
    resets_at: Option<f64>,
}

impl RateLimits {
    fn into_limits(self) -> UsageLimits {
        UsageLimits {
            short: self
                .five_hour
                .and_then(|window| window.into_usage_window(SHORT_WINDOW)),
            weekly: self
                .seven_day
                .and_then(|window| window.into_usage_window(WEEKLY_WINDOW)),
        }
    }
}

impl RateLimitWindow {
    fn into_usage_window(self, length: Duration) -> Option<UsageWindow> {
        Some(UsageWindow {
            used: Percent::new(self.used_percentage?)?,
            length,
            resets_at: self.resets_at.and_then(timestamp_from_seconds),
        })
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is finite and inside the i64 range, so only the fraction of a second is dropped"
)]
fn timestamp_from_seconds(seconds: f64) -> Option<Timestamp> {
    const LIMIT: f64 = 9_007_199_254_740_992.0;
    let whole = seconds.floor();
    (whole.is_finite() && whole.abs() <= LIMIT).then(|| Timestamp::from_unix_seconds(whole as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_INPUT: &str = r#"{
        "hook_event_name": "Status",
        "session_id": "session-fixture",
        "model": { "id": "model-fixture", "display_name": "Fixture" },
        "workspace": { "current_dir": "C:/fixture/project", "project_dir": "C:/fixture/project" },
        "cost": { "total_cost_usd": 0.42, "total_duration_ms": 61000 },
        "context_window": { "used_percentage": 18, "context_window_size": 200000 },
        "rate_limits": {
            "five_hour": { "used_percentage": 23.5, "resets_at": 1900003600 },
            "seven_day": { "used_percentage": 41.2, "resets_at": 1900500000 },
            "spend_limit": { "used_percentage": 62.8, "resets_at": 1900900000 }
        }
    }"#;

    fn window(used: f64, length: Duration, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length,
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    fn parse(json: &str) -> UsageLimits {
        parse_status_line(json.as_bytes()).expect("valid status line input")
    }

    #[test]
    fn five_hour_becomes_the_short_window_and_seven_day_the_weekly_one() {
        assert_eq!(
            parse(FULL_INPUT),
            UsageLimits {
                short: Some(window(23.5, SHORT_WINDOW, 1_900_003_600)),
                weekly: Some(window(41.2, WEEKLY_WINDOW, 1_900_500_000)),
            }
        );
    }

    #[test]
    fn window_lengths_are_five_hours_and_seven_days() {
        assert_eq!(SHORT_WINDOW.as_secs(), 5 * 60 * 60);
        assert_eq!(WEEKLY_WINDOW.as_secs(), 7 * 24 * 60 * 60);
    }

    #[test]
    fn input_without_rate_limits_has_no_limits() {
        let json = r#"{"model":{"display_name":"Fixture"},"session_id":"session-fixture"}"#;
        assert!(parse(json).is_empty());
        assert!(parse(r#"{"rate_limits":null}"#).is_empty());
        assert!(parse("{}").is_empty());
    }

    #[test]
    fn each_window_can_be_missing_on_its_own() {
        let only_weekly =
            parse(r#"{"rate_limits":{"seven_day":{"used_percentage":8,"resets_at":1900500000}}}"#);
        assert_eq!(only_weekly.short, None);
        assert_eq!(
            only_weekly.weekly,
            Some(window(8.0, WEEKLY_WINDOW, 1_900_500_000))
        );

        let only_short = parse(
            r#"{"rate_limits":{"five_hour":{"used_percentage":3,"resets_at":1900003600},"seven_day":null}}"#,
        );
        assert_eq!(
            only_short.short,
            Some(window(3.0, SHORT_WINDOW, 1_900_003_600))
        );
        assert_eq!(only_short.weekly, None);
    }

    #[test]
    fn an_empty_rate_limits_object_has_no_limits() {
        assert!(parse(r#"{"rate_limits":{}}"#).is_empty());
    }

    #[test]
    fn a_window_needs_a_percentage_but_not_a_reset_time() {
        let limits = parse(
            r#"{"rate_limits":{
                "five_hour": { "resets_at": 1900003600 },
                "seven_day": { "used_percentage": 41, "resets_at": null }
            }}"#,
        );
        assert_eq!(limits.short, None);
        assert_eq!(
            limits.weekly,
            Some(UsageWindow {
                resets_at: None,
                ..window(41.0, WEEKLY_WINDOW, 0)
            })
        );
    }

    #[test]
    fn a_fractional_reset_time_is_rounded_down_to_the_second() {
        let limits = parse(
            r#"{"rate_limits":{"five_hour":{"used_percentage":1,"resets_at":1900003600.75}}}"#,
        );
        assert_eq!(
            limits.short.and_then(|window| window.resets_at),
            Some(Timestamp::from_unix_seconds(1_900_003_600))
        );
    }

    #[test]
    fn a_reset_time_beyond_exact_seconds_is_left_out() {
        let limits =
            parse(r#"{"rate_limits":{"five_hour":{"used_percentage":1,"resets_at":1e300}}}"#);
        assert_eq!(limits.short.map(|window| window.resets_at), Some(None));
    }

    #[test]
    fn used_percentage_is_clamped_to_the_valid_range() {
        let limits = parse(
            r#"{"rate_limits":{
                "five_hour": { "used_percentage": 104, "resets_at": 1900003600 },
                "seven_day": { "used_percentage": -2, "resets_at": 1900500000 }
            }}"#,
        );
        assert_eq!(limits.short.map(|w| w.used.value()), Some(100.0));
        assert_eq!(limits.weekly.map(|w| w.used.value()), Some(0.0));
    }

    #[test]
    fn unknown_fields_inside_windows_are_ignored() {
        let limits = parse(
            r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":1900003600,"label":"new"}}}"#,
        );
        assert_eq!(limits.short, Some(window(5.0, SHORT_WINDOW, 1_900_003_600)));
    }

    #[test]
    fn text_that_is_not_json_is_malformed() {
        let error = parse_status_line(b"5h 23%").expect_err("not json");
        assert!(matches!(error, ClaudeError::MalformedStatusLine(_)));
    }

    #[test]
    fn empty_input_is_malformed() {
        let error = parse_status_line(b"").expect_err("empty");
        assert!(matches!(error, ClaudeError::MalformedStatusLine(_)));
    }

    #[test]
    fn json_that_is_not_an_object_is_malformed() {
        let error = parse_status_line(b"[1,2]").expect_err("array");
        assert!(matches!(error, ClaudeError::MalformedStatusLine(_)));
    }

    #[test]
    fn a_percentage_of_the_wrong_type_is_malformed() {
        let json =
            br#"{"rate_limits":{"five_hour":{"used_percentage":"23","resets_at":1900003600}}}"#;
        let error = parse_status_line(json).expect_err("string percentage");
        assert!(matches!(error, ClaudeError::MalformedStatusLine(_)));
    }
}
