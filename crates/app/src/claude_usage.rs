use std::time::Duration;

use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{UsageLimits, UsageWindow};
use refined_windows_sources::claude::{
    LocalReset, ReportedWindow, SHORT_WINDOW, UsageReport, WEEKLY_WINDOW,
};

use crate::local_time::{self, LocalDateTime};

const DATED_RESET_GRACE: Duration = Duration::from_hours(24);
const UNDATED_SHORT_GRACE: Duration = Duration::from_hours(1);
/// The next weekly reset may be almost a day away and still come without a date.
const UNDATED_WEEKLY_GRACE: Duration = Duration::from_mins(5);

type LocalToUtc = dyn Fn(i32, u8, u8, u8, u8) -> Option<Timestamp>;

pub(crate) fn usage_limits(report: &UsageReport, now: Timestamp) -> UsageLimits {
    let Some(today) = local_time::to_local(now) else {
        return UsageLimits::default();
    };
    limits_with(report, now, today, &local_time::local_to_utc)
}

fn limits_with(
    report: &UsageReport,
    now: Timestamp,
    today: LocalDateTime,
    to_utc: &LocalToUtc,
) -> UsageLimits {
    let window = |reported: Option<ReportedWindow>, length: Duration, grace: Duration| {
        let reported = reported?;
        Some(UsageWindow {
            used: reported.used,
            length,
            resets_at: reported
                .resets
                .and_then(|reset| reset_instant(reset, grace, now, today, to_utc)),
        })
    };
    UsageLimits {
        short: window(report.session, SHORT_WINDOW, UNDATED_SHORT_GRACE),
        weekly: window(report.week, WEEKLY_WINDOW, UNDATED_WEEKLY_GRACE),
    }
}

fn reset_instant(
    reset: LocalReset,
    undated_grace: Duration,
    now: Timestamp,
    today: LocalDateTime,
    to_utc: &LocalToUtc,
) -> Option<Timestamp> {
    let LocalReset { date, hour, minute } = reset;
    if let Some(date) = date {
        let earliest = before(now, DATED_RESET_GRACE);
        if let Some(year) = date.year {
            return to_utc(year, date.month, date.day, hour, minute);
        }
        let years = today.year().saturating_sub(1)..=today.year().saturating_add(1);
        return years
            .filter_map(|year| to_utc(year, date.month, date.day, hour, minute))
            .find(|at| *at >= earliest);
    }
    let today_at = to_utc(today.year(), today.month(), today.day(), hour, minute)?;
    if today_at >= before(now, undated_grace) {
        return Some(today_at);
    }
    let (year, month, day) = today.next_date();
    to_utc(year, month, day, hour, minute)
}

fn before(at: Timestamp, duration: Duration) -> Timestamp {
    let seconds = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
    Timestamp::from_unix_seconds(at.unix_seconds().saturating_sub(seconds))
}

#[cfg(test)]
mod tests {
    use refined_windows_core::usage::Percent;
    use refined_windows_sources::claude::MonthDay;

    use super::*;

    const OFFSET_MINUTES: i32 = 60;

    fn local_to_utc_plus_one(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
    ) -> Option<Timestamp> {
        let epoch = LocalDateTime::at(1970, 1, 1, 0, 0);
        let days = epoch.days_until(LocalDateTime::at(year, month, day, 0, 0));
        let local_seconds = days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60;
        let at = Timestamp::from_unix_seconds(local_seconds - i64::from(OFFSET_MINUTES) * 60);
        (LocalDateTime::from_offset(at, OFFSET_MINUTES)
            == LocalDateTime::at(year, month, day, hour, minute))
        .then_some(at)
    }

    fn local(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> (Timestamp, LocalDateTime) {
        let at = local_to_utc_plus_one(year, month, day, hour, minute).expect("real date");
        (at, LocalDateTime::at(year, month, day, hour, minute))
    }

    fn dated(month: u8, day: u8, hour: u8, minute: u8) -> LocalReset {
        LocalReset {
            date: Some(MonthDay {
                month,
                day,
                year: None,
            }),
            hour,
            minute,
        }
    }

    fn undated(hour: u8, minute: u8) -> LocalReset {
        LocalReset {
            date: None,
            hour,
            minute,
        }
    }

    fn resolve(reset: LocalReset, now: (Timestamp, LocalDateTime)) -> Option<Timestamp> {
        reset_instant(
            reset,
            UNDATED_SHORT_GRACE,
            now.0,
            now.1,
            &local_to_utc_plus_one,
        )
    }

    fn expected(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Option<Timestamp> {
        local_to_utc_plus_one(year, month, day, hour, minute)
    }

    #[test]
    fn a_reset_with_its_year_is_taken_as_written() {
        let reset = LocalReset {
            date: Some(MonthDay {
                month: 1,
                day: 2,
                year: Some(2027),
            }),
            hour: 16,
            minute: 0,
        };
        assert_eq!(
            resolve(reset, local(2026, 12, 27, 10, 0)),
            expected(2027, 1, 2, 16, 0)
        );
    }

    #[test]
    fn a_reset_later_this_year_stays_in_this_year() {
        let now = local(2026, 12, 26, 10, 0);
        assert_eq!(
            resolve(dated(12, 26, 16, 30), now),
            expected(2026, 12, 26, 16, 30)
        );
    }

    #[test]
    fn a_january_reset_seen_in_december_is_next_year() {
        let now = local(2026, 12, 30, 22, 0);
        assert_eq!(resolve(dated(1, 2, 4, 0), now), expected(2027, 1, 2, 4, 0));
    }

    #[test]
    fn a_december_reset_just_passed_in_january_stays_last_year() {
        let now = local(2027, 1, 1, 0, 30);
        assert_eq!(
            resolve(dated(12, 31, 23, 0), now),
            expected(2026, 12, 31, 23, 0)
        );
    }

    #[test]
    fn a_reset_more_than_a_day_ago_moves_to_next_year() {
        let now = local(2026, 12, 26, 10, 0);
        assert_eq!(
            resolve(dated(12, 20, 16, 0), now),
            expected(2027, 12, 20, 16, 0)
        );
    }

    #[test]
    fn a_leap_day_reset_skips_years_without_one() {
        let now = local(2027, 3, 5, 10, 0);
        assert_eq!(
            resolve(dated(2, 29, 9, 0), now),
            expected(2028, 2, 29, 9, 0)
        );
    }

    #[test]
    fn an_undated_reset_later_today_is_today() {
        let now = local(2026, 12, 26, 13, 0);
        assert_eq!(resolve(undated(16, 0), now), expected(2026, 12, 26, 16, 0));
    }

    #[test]
    fn an_undated_reset_that_just_passed_stays_today() {
        let now = local(2026, 12, 26, 16, 1);
        assert_eq!(resolve(undated(16, 0), now), expected(2026, 12, 26, 16, 0));
    }

    #[test]
    fn an_undated_weekly_reset_that_passed_a_while_ago_is_tomorrow() {
        let weekly = |now: (Timestamp, LocalDateTime)| {
            reset_instant(
                undated(16, 0),
                UNDATED_WEEKLY_GRACE,
                now.0,
                now.1,
                &local_to_utc_plus_one,
            )
        };
        assert_eq!(
            weekly(local(2026, 12, 26, 16, 30)),
            expected(2026, 12, 27, 16, 0)
        );
        assert_eq!(
            weekly(local(2026, 12, 26, 16, 1)),
            expected(2026, 12, 26, 16, 0)
        );
    }

    #[test]
    fn an_undated_reset_earlier_in_the_day_is_tomorrow() {
        let now = local(2026, 12, 31, 23, 0);
        assert_eq!(resolve(undated(2, 0), now), expected(2027, 1, 1, 2, 0));
    }

    #[test]
    fn an_undated_reset_tomorrow_follows_the_clock_change() {
        let to_utc = |year, month, day, hour, minute| {
            let at = local_to_utc_plus_one(year, month, day, hour, minute)?;
            let in_summer = (month, day, hour) >= (3, 28, 2);
            Some(if in_summer {
                before(at, Duration::from_hours(1))
            } else {
                at
            })
        };
        let now = local(2027, 3, 27, 23, 0);
        let reset = reset_instant(undated(4, 0), UNDATED_SHORT_GRACE, now.0, now.1, &to_utc);
        assert_eq!(reset, Some(now.0.plus(Duration::from_hours(4))));
    }

    #[test]
    fn an_undated_reset_on_new_years_eve_is_next_year() {
        let now = local(2026, 12, 31, 22, 0);
        assert_eq!(resolve(undated(3, 0), now), expected(2027, 1, 1, 3, 0));
    }

    #[test]
    fn windows_get_their_lengths_and_keep_the_percentages() {
        let now = local(2026, 12, 26, 10, 0);
        let report = UsageReport {
            session: Some(ReportedWindow {
                used: Percent::new(37.0).expect("finite"),
                resets: Some(dated(12, 26, 14, 0)),
            }),
            week: Some(ReportedWindow {
                used: Percent::new(12.0).expect("finite"),
                resets: Some(dated(12, 30, 9, 0)),
            }),
        };
        let limits = limits_with(&report, now.0, now.1, &local_to_utc_plus_one);
        let short = limits.short.expect("session window");
        let weekly = limits.weekly.expect("week window");
        assert_eq!(
            (short.used.value(), short.length, short.resets_at),
            (37.0, SHORT_WINDOW, expected(2026, 12, 26, 14, 0))
        );
        assert_eq!(
            (weekly.used.value(), weekly.length, weekly.resets_at),
            (12.0, WEEKLY_WINDOW, expected(2026, 12, 30, 9, 0))
        );
    }

    #[test]
    fn a_window_without_a_reset_keeps_its_percentage() {
        let now = local(2026, 12, 26, 10, 0);
        let report = UsageReport {
            session: Some(ReportedWindow {
                used: Percent::ZERO,
                resets: None,
            }),
            week: None,
        };
        let limits = limits_with(&report, now.0, now.1, &local_to_utc_plus_one);
        let short = limits.short.expect("session window");
        assert_eq!((short.used, short.resets_at), (Percent::ZERO, None));
    }

    #[test]
    fn an_empty_report_gives_no_limits() {
        let now = local(2026, 12, 26, 10, 0);
        let limits = limits_with(
            &UsageReport::default(),
            now.0,
            now.1,
            &local_to_utc_plus_one,
        );
        assert!(limits.is_empty());
    }
}
