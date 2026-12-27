use crate::local_time::{
    LocalDateTime, Weekday, civil_from_day_number, day_number_from_civil, small,
};

const DAYS_PER_WEEK: usize = 7;
const WEEKS: usize = 6;
const MONTHS_PER_YEAR: i64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Day {
    pub(crate) number: u8,
    pub(crate) in_month: bool,
    pub(crate) is_today: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Month {
    pub(crate) year: i32,
    pub(crate) number: u8,
    pub(crate) weeks: Vec<Vec<Day>>,
}

impl Month {
    pub(crate) const WEEKS: usize = WEEKS;

    pub(crate) fn away_from(today: LocalDateTime, months: i32, first_day: Weekday) -> Self {
        let shown = i64::from(today.year()) * MONTHS_PER_YEAR + i64::from(today.month()) - 1
            + i64::from(months);
        let year = shown.div_euclid(MONTHS_PER_YEAR);
        let month = small(shown.rem_euclid(MONTHS_PER_YEAR) + 1);
        let first = day_number_from_civil(year, month, 1);
        let start = first - Weekday::from_day_number(first).days_after(first_day);
        let dates: Vec<Day> = (start..)
            .take(WEEKS * DAYS_PER_WEEK)
            .map(|day_number| {
                let (_, its_month, number) = civil_from_day_number(day_number);
                Day {
                    number,
                    in_month: its_month == month,
                    is_today: day_number == today.day_number(),
                }
            })
            .collect();
        Self {
            year: i32::try_from(year).unwrap_or_else(|_| today.year()),
            number: month,
            weeks: dates.chunks(DAYS_PER_WEEK).map(<[Day]>::to_vec).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(week: &[Day]) -> Vec<u8> {
        week.iter().map(|day| day.number).collect()
    }

    fn december() -> LocalDateTime {
        LocalDateTime::at(2026, 12, 27, 16, 3)
    }

    #[test]
    fn a_month_starts_on_the_first_day_of_the_week_of_the_user() {
        let from_monday = Month::away_from(december(), 0, Weekday::Monday);
        assert_eq!(numbers(&from_monday.weeks[0]), [30, 1, 2, 3, 4, 5, 6]);
        let from_sunday = Month::away_from(december(), 0, Weekday::Sunday);
        assert_eq!(numbers(&from_sunday.weeks[0]), [29, 30, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn only_today_is_marked_and_only_days_of_the_month_belong_to_it() {
        let shown = Month::away_from(december(), 0, Weekday::Monday);
        let days: Vec<Day> = shown.weeks.concat();
        let marked: Vec<u8> = days
            .iter()
            .filter(|day| day.is_today)
            .map(|day| day.number)
            .collect();
        assert_eq!(marked, [27]);
        assert_eq!(days.iter().filter(|day| day.in_month).count(), 31);
    }

    #[test]
    fn moving_crosses_the_year_both_ways() {
        let january = Month::away_from(december(), 1, Weekday::Monday);
        assert_eq!((january.year, january.number), (2027, 1));
        let last_year = Month::away_from(december(), -12, Weekday::Monday);
        assert_eq!((last_year.year, last_year.number), (2025, 12));
    }

    #[test]
    fn today_is_also_known_among_the_days_of_the_month_before() {
        let new_years_eve = LocalDateTime::at(2026, 12, 31, 12, 0);
        let january = Month::away_from(new_years_eve, 1, Weekday::Monday);
        let today = january.weeks[0][3];
        assert!(today.is_today && !today.in_month);
    }

    #[test]
    fn every_month_takes_six_weeks_so_the_panel_keeps_its_size() {
        for months in -14..=14 {
            let shown = Month::away_from(december(), months, Weekday::Monday);
            assert_eq!(shown.weeks.len(), Month::WEEKS);
            assert!(shown.weeks.iter().all(|week| week.len() == 7));
            assert!(shown.weeks[0].iter().any(|day| day.in_month));
        }
    }

    #[test]
    fn a_leap_february_has_29_days() {
        let shown = Month::away_from(LocalDateTime::at(2028, 2, 1, 0, 0), 0, Weekday::Monday);
        let days = shown.weeks.concat();
        assert_eq!(days.iter().filter(|day| day.in_month).count(), 29);
    }
}
