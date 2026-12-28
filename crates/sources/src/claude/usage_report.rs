use std::cmp::Ordering;

use refined_windows_core::usage::Percent;
use serde::Deserialize;

use super::ClaudeError;

const MIDDLE_DOT: char = '\u{b7}';
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthDay {
    pub month: u8,
    pub day: u8,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalReset {
    pub date: Option<MonthDay>,
    pub hour: u8,
    pub minute: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReportedWindow {
    pub used: Percent,
    pub resets: Option<LocalReset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UsageReport {
    pub session: Option<ReportedWindow>,
    pub week: Option<ReportedWindow>,
}

impl UsageReport {
    pub const fn is_empty(&self) -> bool {
        self.session.is_none() && self.week.is_none()
    }
}

pub(super) fn parse_usage_output(json: &[u8]) -> Result<UsageReport, ClaudeError> {
    let output: CommandOutput =
        serde_json::from_slice(json).map_err(ClaudeError::MalformedUsageOutput)?;
    if !output.answered_locally() {
        return Err(ClaudeError::UsageNotLocal);
    }
    Ok(parse_usage_text(
        output.result.as_deref().unwrap_or_default(),
    ))
}

pub(super) fn parse_usage_text(text: &str) -> UsageReport {
    let mut report = UsageReport::default();
    for line in text.lines() {
        let Some((label, details)) = line.split_once(':') else {
            continue;
        };
        let label = label
            .trim_start_matches(|character: char| !character.is_alphanumeric())
            .trim_end()
            .to_ascii_lowercase();
        let slot = match label.as_str() {
            "current session" => &mut report.session,
            "current week (all models)" | "current week" => &mut report.week,
            _ => continue,
        };
        if slot.is_none() {
            *slot = parse_window(details);
        }
    }
    report
}

#[derive(Deserialize)]
struct CommandOutput {
    num_turns: Option<u64>,
    total_cost_usd: Option<f64>,
    result: Option<String>,
}

impl CommandOutput {
    fn answered_locally(&self) -> bool {
        let no_turns = self.num_turns == Some(0);
        let no_cost = self
            .total_cost_usd
            .is_some_and(|cost| cost.partial_cmp(&0.0) == Some(Ordering::Equal));
        no_turns && no_cost
    }
}

fn parse_window(details: &str) -> Option<ReportedWindow> {
    let mut parts = details.split(MIDDLE_DOT).map(str::trim);
    let used = parse_used(parts.next()?)?;
    let resets = parts.find_map(|part| strip_prefix_ignoring_case(part, "resets "));
    Some(ReportedWindow {
        used,
        resets: resets.and_then(parse_reset),
    })
}

fn parse_used(part: &str) -> Option<Percent> {
    let (number, _) = part.split_once('%')?;
    Percent::new(number.trim().parse().ok()?)
}

fn parse_reset(text: &str) -> Option<LocalReset> {
    let without_zone = text.split('(').next()?.trim();
    let (date, time) = match without_zone.rsplit_once(',') {
        Some((date, time)) => (Some(parse_date(date)?), time),
        None => (None, without_zone),
    };
    let (hour, minute) = parse_clock(time)?;
    Some(LocalReset { date, hour, minute })
}

fn parse_date(text: &str) -> Option<MonthDay> {
    let mut words = text
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|word| !word.is_empty());
    let month_name = words.next()?.to_ascii_lowercase();
    let day: u8 = words.next()?.parse().ok()?;
    let year = match words.next() {
        Some(year) => Some(year.parse().ok()?),
        None => None,
    };
    if words.next().is_some() || !(1..=31).contains(&day) {
        return None;
    }
    let abbreviation = month_name.get(..3)?;
    let index = MONTHS.iter().position(|month| *month == abbreviation)?;
    Some(MonthDay {
        month: u8::try_from(index + 1).ok()?,
        day,
        year,
    })
}

fn parse_clock(text: &str) -> Option<(u8, u8)> {
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let (digits, afternoon) = if let Some(digits) = compact.strip_suffix("am") {
        (digits, Some(false))
    } else if let Some(digits) = compact.strip_suffix("pm") {
        (digits, Some(true))
    } else {
        (compact.as_str(), None)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour.parse().ok()?, minute.parse().ok()?),
        None => (digits.parse().ok()?, 0),
    };
    if minute > 59 {
        return None;
    }
    let hour = match afternoon {
        None => (hour <= 23).then_some(hour)?,
        Some(afternoon) => twenty_four_hour(hour, afternoon)?,
    };
    Some((hour, minute))
}

fn twenty_four_hour(hour: u8, afternoon: bool) -> Option<u8> {
    if !(1..=12).contains(&hour) {
        return None;
    }
    Some(match (hour, afternoon) {
        (12, false) => 0,
        (12, true) => 12,
        (_, false) => hour,
        (_, true) => hour + 12,
    })
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBSCRIPTION_TEXT: &str = "You are currently using your subscription to power your Claude Code usage\n\nCurrent session: 37% used \u{b7} 3h 50m of 5h \u{b7} resets Dec 26, 4pm (Europe/Paris)\nCurrent week (all models): 12% used \u{b7} day 6 of 7 \u{b7} resets Dec 27, 4:30pm (Europe/Paris)\nCurrent week (Sonnet only): 3% used \u{b7} resets Dec 27, 4:30pm (Europe/Paris)\n";

    fn window(used: f64, month: u8, day: u8, hour: u8, minute: u8) -> ReportedWindow {
        ReportedWindow {
            used: Percent::new(used).expect("finite test value"),
            resets: Some(LocalReset {
                date: Some(MonthDay {
                    month,
                    day,
                    year: None,
                }),
                hour,
                minute,
            }),
        }
    }

    fn session_line(reset: &str) -> String {
        format!("Current session: 5% used \u{b7} 1h of 5h \u{b7} resets {reset} (Europe/Madrid)")
    }

    fn session_reset(reset: &str) -> Option<LocalReset> {
        parse_usage_text(&session_line(reset))
            .session
            .and_then(|window| window.resets)
    }

    fn output(num_turns: &str, cost: &str, result: &str) -> Vec<u8> {
        format!(
            r#"{{"type":"result","is_error":false,"num_turns":{num_turns},"total_cost_usd":{cost},"local_command":"usage","result":{}}}"#,
            serde_json::to_string(result).expect("serializable")
        )
        .into_bytes()
    }

    #[test]
    fn reads_the_session_and_the_all_models_week() {
        assert_eq!(
            parse_usage_text(SUBSCRIPTION_TEXT),
            UsageReport {
                session: Some(window(37.0, 12, 26, 16, 0)),
                week: Some(window(12.0, 12, 27, 16, 30)),
            }
        );
    }

    #[test]
    fn reads_hours_with_and_without_minutes() {
        let at = |hour, minute| {
            Some(LocalReset {
                date: Some(MonthDay {
                    month: 1,
                    day: 3,
                    year: None,
                }),
                hour,
                minute,
            })
        };
        assert_eq!(session_reset("Jan 3, 4pm"), at(16, 0));
        assert_eq!(session_reset("Jan 3, 4:30pm"), at(16, 30));
        assert_eq!(session_reset("Jan 3, 9:05am"), at(9, 5));
        assert_eq!(session_reset("Jan 3, 4 PM"), at(16, 0));
        assert_eq!(session_reset("Jan 3, 16:45"), at(16, 45));
    }

    #[test]
    fn a_reset_next_year_may_carry_the_year() {
        let next_year = Some(LocalReset {
            date: Some(MonthDay {
                month: 1,
                day: 2,
                year: Some(2027),
            }),
            hour: 16,
            minute: 0,
        });
        assert_eq!(session_reset("Jan 2, 2027, 4pm"), next_year);
        assert_eq!(session_reset("Jan 2 2027, 4pm"), next_year);
        assert_eq!(session_reset("Jan 2, soon, 4pm"), None);
    }

    #[test]
    fn midnight_and_noon_follow_the_twelve_hour_clock() {
        let hour_of = |reset| session_reset(reset).map(|reset| reset.hour);
        assert_eq!(hour_of("Mar 1, 12am"), Some(0));
        assert_eq!(hour_of("Mar 1, 12:15am"), Some(0));
        assert_eq!(hour_of("Mar 1, 12pm"), Some(12));
        assert_eq!(hour_of("Mar 1, 11pm"), Some(23));
    }

    #[test]
    fn a_reset_without_a_date_keeps_only_the_time() {
        assert_eq!(
            session_reset("9pm"),
            Some(LocalReset {
                date: None,
                hour: 21,
                minute: 0
            })
        );
    }

    #[test]
    fn full_month_names_are_accepted() {
        assert_eq!(
            session_reset("September 30, 1am").and_then(|reset| reset.date),
            Some(MonthDay {
                month: 9,
                day: 30,
                year: None
            })
        );
    }

    #[test]
    fn impossible_times_and_dates_leave_the_window_without_a_reset() {
        for reset in [
            "Dec 26, 13pm",
            "Dec 26, 0am",
            "Dec 26, 4:75pm",
            "Dec 26, 24:00",
            "Dec 32, 4pm",
            "Dec 0, 4pm",
            "Foo 3, 4pm",
            "Dec, 4pm",
            "Dec 26, soon",
        ] {
            assert_eq!(session_reset(reset), None, "{reset}");
        }
    }

    #[test]
    fn a_missing_week_line_leaves_only_the_session() {
        let report = parse_usage_text(&session_line("Dec 26, 4pm"));
        assert!(report.session.is_some());
        assert_eq!(report.week, None);
    }

    #[test]
    fn a_line_without_a_reset_keeps_its_percentage() {
        let report =
            parse_usage_text("Current session: 0% used\nCurrent week (all models): 4% used");
        let undated = |used| {
            Some(ReportedWindow {
                used: Percent::new(used).expect("finite test value"),
                resets: None,
            })
        };
        assert_eq!((report.session, report.week), (undated(0.0), undated(4.0)));
    }

    #[test]
    fn api_key_text_has_no_limits() {
        let text = "You are currently using an API key to power your Claude Code usage\n\nTotal cost: $0.00";
        assert!(parse_usage_text(text).is_empty());
    }

    #[test]
    fn unrelated_text_has_no_limits() {
        assert!(parse_usage_text("").is_empty());
        assert!(parse_usage_text("Unknown command: /usage").is_empty());
        assert!(parse_usage_text("Current session: lots \u{b7} resets later").is_empty());
    }

    #[test]
    fn labels_ignore_case_and_leading_marks() {
        let text = "  - current SESSION: 8% used \u{b7} resets Dec 26, 4pm";
        assert_eq!(
            parse_usage_text(text)
                .session
                .map(|window| window.used.value()),
            Some(8.0)
        );
    }

    #[test]
    fn local_output_without_turns_or_cost_is_read() {
        let report = parse_usage_output(&output("0", "0", SUBSCRIPTION_TEXT)).expect("local");
        assert_eq!(report.session, Some(window(37.0, 12, 26, 16, 0)));
    }

    #[test]
    fn output_that_used_turns_or_cost_is_not_local() {
        for (turns, cost) in [("1", "0"), ("0", "0.0004"), ("2", "0.01"), ("0", "-1")] {
            let error = parse_usage_output(&output(turns, cost, SUBSCRIPTION_TEXT))
                .expect_err("model was used");
            assert!(
                matches!(error, ClaudeError::UsageNotLocal),
                "{turns} {cost}"
            );
        }
    }

    #[test]
    fn output_without_turns_or_cost_is_not_local() {
        let without_cost = br#"{"num_turns":0,"result":"Current session: 5% used"}"#;
        let without_turns = br#"{"total_cost_usd":0,"result":"Current session: 5% used"}"#;
        for json in [&without_cost[..], &without_turns[..]] {
            assert!(matches!(
                parse_usage_output(json),
                Err(ClaudeError::UsageNotLocal)
            ));
        }
    }

    #[test]
    fn output_that_is_not_json_is_malformed() {
        let error = parse_usage_output(b"Error: not logged in").expect_err("not json");
        assert!(matches!(error, ClaudeError::MalformedUsageOutput(_)));
    }

    #[test]
    fn local_output_without_a_result_has_no_limits() {
        let report = parse_usage_output(br#"{"num_turns":0,"total_cost_usd":0}"#).expect("local");
        assert!(report.is_empty());
    }
}
