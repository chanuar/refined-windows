use refined_windows_core::time::Timestamp;
use serde_json::json;

use super::date::{CalendarDate, iso_date_time_utc};

const QUERY: &str = include_str!("query.graphql");
const CALENDAR_DAYS_BEFORE_TODAY: i64 = 364;
const WORKFLOW_RUN_LOOKBACK_SECONDS: i64 = 7 * 86_400;
const GITHUB_ACTIONS_APP_ID: i64 = 15_368;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryWindow {
    calendar_from: Timestamp,
    month_from: Timestamp,
    runs_from: Timestamp,
    to: Timestamp,
}

impl QueryWindow {
    pub fn ending_at(now: Timestamp) -> Self {
        let today = CalendarDate::containing_utc(now);
        Self {
            calendar_from: today.days_before(CALENDAR_DAYS_BEFORE_TODAY).start_utc(),
            month_from: today.first_of_month().start_utc(),
            runs_from: Timestamp::from_unix_seconds(
                now.unix_seconds()
                    .saturating_sub(WORKFLOW_RUN_LOOKBACK_SECONDS),
            ),
            to: now,
        }
    }

    pub const fn calendar_from(self) -> Timestamp {
        self.calendar_from
    }

    pub const fn month_from(self) -> Timestamp {
        self.month_from
    }

    pub const fn runs_from(self) -> Timestamp {
        self.runs_from
    }

    pub const fn to(self) -> Timestamp {
        self.to
    }
}

pub fn request_body(window: QueryWindow) -> String {
    json!({
        "query": QUERY,
        "variables": {
            "calendarFrom": iso_date_time_utc(window.calendar_from),
            "monthFrom": iso_date_time_utc(window.month_from),
            "to": iso_date_time_utc(window.to),
            "actionsAppId": GITHUB_ACTIONS_APP_ID,
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const CHRISTMAS_2026_AT_13_02_03_UTC: i64 = 1_798_203_723;

    fn window() -> QueryWindow {
        QueryWindow::ending_at(Timestamp::from_unix_seconds(CHRISTMAS_2026_AT_13_02_03_UTC))
    }

    #[test]
    fn the_month_starts_at_midnight_utc_on_the_first() {
        assert_eq!(
            window().month_from(),
            CalendarDate::new(2026, 12, 1).unwrap().start_utc()
        );
    }

    #[test]
    fn the_calendar_covers_365_days_ending_today() {
        assert_eq!(
            window().calendar_from(),
            CalendarDate::new(2025, 12, 26).unwrap().start_utc()
        );
    }

    #[test]
    fn the_calendar_span_stays_under_a_year_across_a_leap_day() {
        let leap_year_now = CalendarDate::new(2028, 12, 31).unwrap().start_utc();
        let window =
            QueryWindow::ending_at(leap_year_now.plus(std::time::Duration::from_secs(86_399)));
        let span_days = window.to().elapsed_since(window.calendar_from()).as_secs() / 86_400;
        assert!(span_days < 365);
    }

    #[test]
    fn on_the_first_of_the_month_the_month_starts_today() {
        let first = CalendarDate::new(2027, 1, 1).unwrap().start_utc();
        assert_eq!(QueryWindow::ending_at(first).month_from(), first);
    }

    #[test]
    fn workflow_runs_cover_the_last_seven_days() {
        assert_eq!(
            window().runs_from(),
            Timestamp::from_unix_seconds(CHRISTMAS_2026_AT_13_02_03_UTC - 7 * 86_400)
        );
    }

    #[test]
    fn the_window_ends_now() {
        assert_eq!(
            window().to(),
            Timestamp::from_unix_seconds(CHRISTMAS_2026_AT_13_02_03_UTC)
        );
    }

    #[test]
    fn the_body_carries_the_query_and_utc_variables() {
        let body: Value = serde_json::from_str(&request_body(window())).unwrap();
        assert_eq!(body["query"], QUERY);
        assert_eq!(body["variables"]["calendarFrom"], "2025-12-26T00:00:00Z");
        assert_eq!(body["variables"]["monthFrom"], "2026-12-01T00:00:00Z");
        assert_eq!(body["variables"]["to"], "2026-12-25T13:02:03Z");
        assert_eq!(body["variables"]["actionsAppId"], 15_368);
    }

    #[test]
    fn the_query_declares_every_variable_the_body_sends() {
        for variable in ["$calendarFrom", "$monthFrom", "$to"] {
            assert!(QUERY.contains(&format!("{variable}: DateTime!")));
        }
        assert!(QUERY.contains("$actionsAppId: Int!"));
    }
}
