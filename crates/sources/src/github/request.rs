use std::time::Duration;

use refined_windows_core::time::Timestamp;
use serde_json::json;

use super::date::{CalendarDate, iso_date_time_utc};

const QUERY: &str = include_str!("query.graphql");
const CALENDAR_DAYS_BEFORE_TODAY: i64 = 364;
const LAST_SECOND_OF_DAY: Duration = Duration::from_secs(86_399);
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
    pub fn until_the_end_of(today: CalendarDate, now: Timestamp) -> Self {
        Self {
            calendar_from: today.days_before(CALENDAR_DAYS_BEFORE_TODAY).start_utc(),
            month_from: today.first_of_month().start_utc(),
            runs_from: Timestamp::from_unix_seconds(
                now.unix_seconds()
                    .saturating_sub(WORKFLOW_RUN_LOOKBACK_SECONDS),
            ),
            to: today.start_utc().plus(LAST_SECOND_OF_DAY),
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
        QueryWindow::until_the_end_of(
            CalendarDate::new(2026, 12, 25).unwrap(),
            Timestamp::from_unix_seconds(CHRISTMAS_2026_AT_13_02_03_UTC),
        )
    }

    #[test]
    fn the_month_starts_on_its_first_day() {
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
        let last_day = CalendarDate::new(2028, 12, 31).unwrap();
        let window = QueryWindow::until_the_end_of(last_day, last_day.start_utc());
        let span_days = window.to().elapsed_since(window.calendar_from()).as_secs() / 86_400;
        assert!(span_days < 365);
    }

    #[test]
    fn on_the_first_of_the_month_the_month_starts_today() {
        let first = CalendarDate::new(2027, 1, 1).unwrap();
        let window = QueryWindow::until_the_end_of(first, first.start_utc());
        assert_eq!(window.month_from(), first.start_utc());
    }

    #[test]
    fn the_month_follows_the_given_day_and_not_the_utc_one() {
        let new_year = CalendarDate::new(2027, 1, 1).unwrap();
        let still_december_in_utc =
            Timestamp::from_unix_seconds(new_year.start_utc().unix_seconds() - 1_800);
        let window = QueryWindow::until_the_end_of(new_year, still_december_in_utc);
        assert_eq!(window.month_from(), new_year.start_utc());
        assert!(window.to() > window.month_from());
    }

    #[test]
    fn workflow_runs_cover_the_last_seven_days() {
        assert_eq!(
            window().runs_from(),
            Timestamp::from_unix_seconds(CHRISTMAS_2026_AT_13_02_03_UTC - 7 * 86_400)
        );
    }

    #[test]
    fn the_window_ends_with_the_day() {
        let tomorrow = CalendarDate::new(2026, 12, 26).unwrap().start_utc();
        assert_eq!(window().to().plus(Duration::from_secs(1)), tomorrow);
    }

    #[test]
    fn the_body_carries_the_query_and_utc_variables() {
        let body: Value = serde_json::from_str(&request_body(window())).unwrap();
        assert_eq!(body["query"], QUERY);
        assert_eq!(body["variables"]["calendarFrom"], "2025-12-26T00:00:00Z");
        assert_eq!(body["variables"]["monthFrom"], "2026-12-01T00:00:00Z");
        assert_eq!(body["variables"]["to"], "2026-12-25T23:59:59Z");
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
