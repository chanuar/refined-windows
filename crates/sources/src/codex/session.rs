use std::time::Duration;

use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageWindow};
use serde::Deserialize;

use super::response::Plan;
use super::windows::sorted_by_length;
use super::{CodexError, CodexLimits};

const TOKEN_COUNT_EVENT: &str = "token_count";
const MAIN_LIMIT: &str = "codex";

#[derive(Debug, Clone, PartialEq)]
pub struct SessionLimits {
    pub limits: CodexLimits,
    pub recorded_at: Timestamp,
}

pub(super) fn parse_session_tail(tail: &[u8]) -> Result<SessionLimits, CodexError> {
    tail.split(|&byte| byte == b'\n')
        .rev()
        .find_map(parse_limits_line)
        .ok_or(CodexError::NoLimitsInSession)
}

fn parse_limits_line(line: &[u8]) -> Option<SessionLimits> {
    let line: SessionLine = serde_json::from_slice(line.trim_ascii()).ok()?;
    let payload = line.payload?;
    if payload.kind.as_deref() != Some(TOKEN_COUNT_EVENT) {
        return None;
    }
    let recorded_at = parse_utc_timestamp(&line.timestamp?)?;
    let rate_limits = payload.rate_limits.filter(SessionRateLimits::is_main)?;
    let limits = sorted_by_length(
        rate_limits
            .primary
            .and_then(|window| window.into_usage_window(recorded_at)),
        rate_limits
            .secondary
            .and_then(|window| window.into_usage_window(recorded_at)),
    );
    if limits.is_empty() {
        return None;
    }
    Some(SessionLimits {
        limits: CodexLimits {
            limits,
            plan: rate_limits
                .plan_type
                .as_deref()
                .and_then(Plan::from_wire_name),
        },
        recorded_at,
    })
}

#[derive(Deserialize)]
struct SessionLine {
    timestamp: Option<String>,
    payload: Option<EventPayload>,
}

#[derive(Deserialize)]
struct EventPayload {
    #[serde(rename = "type")]
    kind: Option<String>,
    rate_limits: Option<SessionRateLimits>,
}

#[derive(Deserialize)]
struct SessionRateLimits {
    limit_id: Option<String>,
    primary: Option<SessionWindow>,
    secondary: Option<SessionWindow>,
    plan_type: Option<String>,
}

impl SessionRateLimits {
    fn is_main(&self) -> bool {
        self.limit_id.as_deref().is_none_or(|id| id == MAIN_LIMIT)
    }
}

#[derive(Deserialize)]
struct SessionWindow {
    used_percent: f64,
    window_minutes: Option<i64>,
    resets_at: Option<i64>,
    resets_in_seconds: Option<i64>,
}

impl SessionWindow {
    fn into_usage_window(self, recorded_at: Timestamp) -> Option<UsageWindow> {
        let minutes = u64::try_from(self.window_minutes?).ok()?;
        let length = Duration::from_secs(minutes.checked_mul(60)?);
        let counted_down = || {
            let seconds = u64::try_from(self.resets_in_seconds?).ok()?;
            Some(recorded_at.plus(Duration::from_secs(seconds)))
        };
        let resets_at = self
            .resets_at
            .map(Timestamp::from_unix_seconds)
            .or_else(counted_down);
        Some(UsageWindow {
            used: Percent::new(self.used_percent)?,
            length,
            resets_at,
        })
    }
}

fn parse_utc_timestamp(text: &str) -> Option<Timestamp> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date_parts = date.splitn(3, '-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    let whole_seconds = time.split_once('.').map_or(time, |(whole, _)| whole);
    let mut time_parts = whole_seconds.splitn(3, ':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next()?.parse().ok()?;
    let in_range = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=60).contains(&second);
    if !in_range {
        return None;
    }
    let days = days_since_unix_epoch(year, month, day);
    Some(Timestamp::from_unix_seconds(
        days * 86_400 + hour * 3_600 + minute * 60 + second,
    ))
}

fn days_since_unix_epoch(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = i64::from((month + 9) % 12);
    let day_of_year = (153 * month_from_march + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use refined_windows_core::usage::UsageLimits;

    use super::*;

    const RECORDED_AT: &str = "2030-03-17T09:15:30.250Z";
    const RECORDED_AT_SECONDS: i64 = 1_899_969_330;

    fn token_count_line(timestamp: &str, rate_limits: &str) -> String {
        format!(
            r#"{{"timestamp":"{timestamp}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":10,"output_tokens":5,"total_tokens":15}}}},"rate_limits":{rate_limits}}}}}"#
        )
    }

    fn current_limits(primary_used: u32, secondary_used: u32) -> String {
        format!(
            r#"{{"limit_id":"codex","limit_name":null,"primary":{{"used_percent":{primary_used},"window_minutes":300,"resets_at":1900070000}},"secondary":{{"used_percent":{secondary_used},"window_minutes":10080,"resets_at":1900600000}},"credits":{{"has_credits":false,"unlimited":false,"balance":"0"}},"plan_type":"plus","rate_limit_reached_type":null}}"#
        )
    }

    fn window(used: f64, minutes: u64, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_mins(minutes),
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    fn tail_of(lines: &[String]) -> Vec<u8> {
        let mut text = lines.join("\n");
        text.push('\n');
        text.into_bytes()
    }

    #[test]
    fn timestamps_are_read_as_utc_unix_seconds() {
        assert_eq!(
            parse_utc_timestamp("1970-01-01T00:00:00Z"),
            Some(Timestamp::from_unix_seconds(0))
        );
        assert_eq!(
            parse_utc_timestamp(RECORDED_AT),
            Some(Timestamp::from_unix_seconds(RECORDED_AT_SECONDS))
        );
        assert_eq!(
            parse_utc_timestamp("2028-02-29T23:59:59Z"),
            Some(Timestamp::from_unix_seconds(1_835_481_599))
        );
    }

    #[test]
    fn timestamps_without_utc_marker_or_out_of_range_are_rejected() {
        assert_eq!(parse_utc_timestamp("2030-03-17T09:15:30"), None);
        assert_eq!(parse_utc_timestamp("2030-03-17T09:15:30+02:00"), None);
        assert_eq!(parse_utc_timestamp("2030-13-17T09:15:30Z"), None);
        assert_eq!(parse_utc_timestamp("2030-03-17T24:15:30Z"), None);
        assert_eq!(parse_utc_timestamp("yesterday"), None);
    }

    #[test]
    fn the_last_token_count_event_wins() {
        let tail = tail_of(&[
            token_count_line("2030-03-17T09:00:00Z", &current_limits(10, 2)),
            r#"{"timestamp":"2030-03-17T09:10:00Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[]}}"#.to_owned(),
            token_count_line(RECORDED_AT, &current_limits(40, 7)),
            r#"{"timestamp":"2030-03-17T09:16:00Z","type":"event_msg","payload":{"type":"agent_message","message":"done"}}"#.to_owned(),
        ]);
        let parsed = parse_session_tail(&tail).expect("limits in tail");
        assert_eq!(
            parsed,
            SessionLimits {
                limits: CodexLimits {
                    limits: UsageLimits {
                        short: Some(window(40.0, 300, 1_900_070_000)),
                        weekly: Some(window(7.0, 10_080, 1_900_600_000)),
                    },
                    plan: Some(Plan::Plus),
                },
                recorded_at: Timestamp::from_unix_seconds(RECORDED_AT_SECONDS),
            }
        );
    }

    #[test]
    fn entries_of_another_limit_are_skipped() {
        let other =
            current_limits(90, 80).replace(r#""limit_id":"codex""#, r#""limit_id":"other""#);
        let tail = tail_of(&[
            token_count_line(RECORDED_AT, &current_limits(40, 7)),
            token_count_line("2030-03-17T09:16:00Z", &other),
        ]);
        let parsed = parse_session_tail(&tail).expect("limits in tail");
        assert_eq!(
            parsed.limits.limits.short,
            Some(window(40.0, 300, 1_900_070_000))
        );
    }

    #[test]
    fn seconds_until_reset_count_from_the_line_timestamp() {
        let older_format = r#"{"primary":{"used_percent":55.5,"window_minutes":300,"resets_in_seconds":1200},"secondary":{"used_percent":20,"window_minutes":10080,"resets_in_seconds":86400}}"#;
        let tail = tail_of(&[token_count_line(RECORDED_AT, older_format)]);
        let parsed = parse_session_tail(&tail).expect("limits in tail");
        assert_eq!(
            parsed.limits.limits,
            UsageLimits {
                short: Some(window(55.5, 300, RECORDED_AT_SECONDS + 1_200)),
                weekly: Some(window(20.0, 10_080, RECORDED_AT_SECONDS + 86_400)),
            }
        );
        assert_eq!(parsed.limits.plan, None);
    }

    #[test]
    fn a_cut_first_line_and_an_unfinished_last_line_are_skipped() {
        let complete = token_count_line(RECORDED_AT, &current_limits(33, 4));
        let unfinished = token_count_line("2030-03-17T09:20:00Z", &current_limits(90, 9));
        let mut tail = b"used_percent\":12,\"window_minutes\":300}}}\n".to_vec();
        tail.extend_from_slice(complete.as_bytes());
        tail.push(b'\n');
        tail.extend_from_slice(&unfinished.as_bytes()[..unfinished.len() / 2]);
        let parsed = parse_session_tail(&tail).expect("limits in tail");
        assert_eq!(
            parsed.limits.limits.short.map(|w| w.used.value()),
            Some(33.0)
        );
    }

    #[test]
    fn windows_line_endings_are_accepted() {
        let line = token_count_line(RECORDED_AT, &current_limits(12, 3));
        let tail = format!("{line}\r\n");
        assert!(parse_session_tail(tail.as_bytes()).is_ok());
    }

    #[test]
    fn token_count_events_without_rate_limits_are_skipped() {
        let tail = tail_of(&[
            token_count_line("2030-03-17T09:00:00Z", &current_limits(25, 5)),
            token_count_line(RECORDED_AT, "null"),
            token_count_line(RECORDED_AT, r#"{"primary":null,"secondary":null}"#),
        ]);
        let parsed = parse_session_tail(&tail).expect("limits in tail");
        assert_eq!(
            parsed.limits.limits.short.map(|w| w.used.value()),
            Some(25.0)
        );
    }

    #[test]
    fn rate_limits_outside_a_token_count_event_are_ignored() {
        let other_event = format!(
            r#"{{"timestamp":"{RECORDED_AT}","type":"event_msg","payload":{{"type":"agent_message","rate_limits":{}}}}}"#,
            current_limits(50, 5)
        );
        let tail = tail_of(&[other_event]);
        assert!(matches!(
            parse_session_tail(&tail),
            Err(CodexError::NoLimitsInSession)
        ));
    }

    #[test]
    fn a_line_without_a_timestamp_is_skipped() {
        let line = token_count_line(RECORDED_AT, &current_limits(50, 5))
            .replace(&format!(r#""timestamp":"{RECORDED_AT}","#), "");
        assert!(matches!(
            parse_session_tail(line.as_bytes()),
            Err(CodexError::NoLimitsInSession)
        ));
    }

    #[test]
    fn an_empty_or_unrelated_tail_has_no_limits() {
        assert!(matches!(
            parse_session_tail(b""),
            Err(CodexError::NoLimitsInSession)
        ));
        assert!(matches!(
            parse_session_tail(b"not json\n{\"type\":\"session_meta\"}\n"),
            Err(CodexError::NoLimitsInSession)
        ));
    }
}
