use std::fmt;

use serde::{Deserialize, Serialize};

use refined_windows_core::time::Timestamp;

const SECONDS_PER_DAY: i64 = 86_400;
const DAYS_FROM_YEAR_ZERO_TO_UNIX_EPOCH: i64 = 719_468;
const DAYS_PER_400_YEARS: i64 = 146_097;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CalendarDate {
    year: i64,
    month: u8,
    day: u8,
}

impl CalendarDate {
    pub fn new(year: i64, month: u8, day: u8) -> Option<Self> {
        let valid = (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month);
        valid.then_some(Self { year, month, day })
    }

    pub const fn year(self) -> i64 {
        self.year
    }

    pub const fn month(self) -> u8 {
        self.month
    }

    pub const fn day(self) -> u8 {
        self.day
    }

    pub fn containing_utc(moment: Timestamp) -> Self {
        Self::from_days_since_unix_epoch(moment.unix_seconds().div_euclid(SECONDS_PER_DAY))
    }

    pub fn start_utc(self) -> Timestamp {
        Timestamp::from_unix_seconds(self.days_since_unix_epoch().saturating_mul(SECONDS_PER_DAY))
    }

    #[must_use]
    pub fn first_of_month(self) -> Self {
        Self { day: 1, ..self }
    }

    #[must_use]
    pub fn days_before(self, days: i64) -> Self {
        Self::from_days_since_unix_epoch(self.days_since_unix_epoch().saturating_sub(days))
    }

    pub(crate) fn parse_iso(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        let year = parts.next()?.parse().ok()?;
        let month = parts.next()?.parse().ok()?;
        let day = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Self::new(year, month, day)
    }

    fn days_since_unix_epoch(self) -> i64 {
        let march_based_year = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let era = march_based_year.div_euclid(400);
        let year_of_era = march_based_year.rem_euclid(400);
        let march_based_month = (i64::from(self.month) + 9) % 12;
        let day_of_year = (153 * march_based_month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * DAYS_PER_400_YEARS + day_of_era - DAYS_FROM_YEAR_ZERO_TO_UNIX_EPOCH
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "month is always in 1..=12 and day in 1..=31"
    )]
    fn from_days_since_unix_epoch(days: i64) -> Self {
        let shifted = days.saturating_add(DAYS_FROM_YEAR_ZERO_TO_UNIX_EPOCH);
        let era = shifted.div_euclid(DAYS_PER_400_YEARS);
        let day_of_era = shifted.rem_euclid(DAYS_PER_400_YEARS);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let march_based_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * march_based_month + 2) / 5 + 1;
        let month = if march_based_month < 10 {
            march_based_month + 3
        } else {
            march_based_month - 9
        };
        let year = era * 400 + year_of_era + i64::from(month <= 2);
        Self {
            year,
            month: month as u8,
            day: day as u8,
        }
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

pub(crate) fn iso_date_time_utc(moment: Timestamp) -> String {
    let date = CalendarDate::containing_utc(moment);
    let second_of_day = moment.unix_seconds().rem_euclid(SECONDS_PER_DAY);
    let hours = second_of_day / 3600;
    let minutes = second_of_day % 3600 / 60;
    let seconds = second_of_day % 60;
    format!("{date}T{hours:02}:{minutes:02}:{seconds:02}Z")
}

const fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

const fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i64, month: u8, day: u8) -> CalendarDate {
        CalendarDate::new(year, month, day).unwrap()
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(seconds)
    }

    #[test]
    fn the_unix_epoch_is_the_first_of_january_1970() {
        assert_eq!(CalendarDate::containing_utc(at(0)), date(1970, 1, 1));
        assert_eq!(date(1970, 1, 1).start_utc(), at(0));
    }

    #[test]
    fn a_moment_belongs_to_its_utc_day() {
        let christmas_noon_2026 = at(1_798_200_000);
        assert_eq!(
            CalendarDate::containing_utc(christmas_noon_2026),
            date(2026, 12, 25)
        );
        assert_eq!(date(2026, 12, 25).start_utc(), at(1_798_156_800));
    }

    #[test]
    fn the_last_second_before_midnight_is_still_the_same_day() {
        assert_eq!(
            CalendarDate::containing_utc(at(1_798_156_800 - 1)),
            date(2026, 12, 24)
        );
    }

    #[test]
    fn moments_before_1970_map_to_earlier_days() {
        assert_eq!(CalendarDate::containing_utc(at(-1)), date(1969, 12, 31));
    }

    #[test]
    fn days_round_trip_across_four_centuries() {
        let mut expected = date(1900, 1, 1);
        let start = expected.days_since_unix_epoch();
        for offset in 0..DAYS_PER_400_YEARS {
            let day = CalendarDate::from_days_since_unix_epoch(start + offset);
            assert_eq!(day.days_since_unix_epoch(), start + offset);
            assert!(offset == 0 || day > expected);
            expected = day;
        }
        assert_eq!(expected, date(2299, 12, 31));
    }

    #[test]
    fn leap_days_exist_only_in_leap_years() {
        assert!(CalendarDate::new(2028, 2, 29).is_some());
        assert!(CalendarDate::new(2000, 2, 29).is_some());
        assert!(CalendarDate::new(2027, 2, 29).is_none());
        assert!(CalendarDate::new(2100, 2, 29).is_none());
    }

    #[test]
    fn invalid_months_and_days_are_rejected() {
        assert!(CalendarDate::new(2026, 0, 1).is_none());
        assert!(CalendarDate::new(2026, 13, 1).is_none());
        assert!(CalendarDate::new(2026, 4, 31).is_none());
        assert!(CalendarDate::new(2026, 4, 0).is_none());
    }

    #[test]
    fn days_before_crosses_month_and_year_boundaries() {
        assert_eq!(date(2026, 1, 3).days_before(5), date(2025, 12, 29));
        assert_eq!(date(2028, 3, 1).days_before(1), date(2028, 2, 29));
    }

    #[test]
    fn first_of_month_keeps_year_and_month() {
        assert_eq!(date(2026, 12, 25).first_of_month(), date(2026, 12, 1));
    }

    #[test]
    fn parses_iso_dates() {
        assert_eq!(
            CalendarDate::parse_iso("2026-03-07"),
            Some(date(2026, 3, 7))
        );
        assert_eq!(CalendarDate::parse_iso("2026-02-30"), None);
        assert_eq!(CalendarDate::parse_iso("2026-03"), None);
        assert_eq!(CalendarDate::parse_iso("2026-03-07-01"), None);
        assert_eq!(CalendarDate::parse_iso("March 7"), None);
    }

    #[test]
    fn displays_as_iso() {
        assert_eq!(date(2026, 3, 7).to_string(), "2026-03-07");
    }

    #[test]
    fn formats_date_times_in_utc() {
        assert_eq!(iso_date_time_utc(at(0)), "1970-01-01T00:00:00Z");
        assert_eq!(
            iso_date_time_utc(at(1_798_200_000 + 3_723)),
            "2026-12-25T13:02:03Z"
        );
    }
}
