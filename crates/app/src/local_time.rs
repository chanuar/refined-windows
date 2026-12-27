use refined_windows_core::time::Timestamp;
use refined_windows_sources::github::CalendarDate;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTimeEx, TIME_ZONE_ID_INVALID, TzSpecificLocalTimeToSystemTimeEx,
};

const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;
const SECONDS_FROM_1601_TO_1970: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub(crate) const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    pub(crate) fn from_day_number(day_number: i64) -> Self {
        let days_since_a_monday = day_number.saturating_add(3).rem_euclid(7);
        match days_since_a_monday {
            0 => Self::Monday,
            1 => Self::Tuesday,
            2 => Self::Wednesday,
            3 => Self::Thursday,
            4 => Self::Friday,
            5 => Self::Saturday,
            _ => Self::Sunday,
        }
    }

    pub(crate) const fn days_after(self, first: Self) -> i64 {
        (self as i64 - first as i64).rem_euclid(7)
    }

    pub(crate) fn week_from(first: Self) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().cycle().skip(first as usize).take(7)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocalDateTime {
    year: i32,
    month: u8,
    day: u8,
    weekday: Weekday,
    hour: u8,
    minute: u8,
}

impl LocalDateTime {
    pub(crate) fn from_offset(at: Timestamp, offset_minutes: i32) -> Self {
        let offset_seconds = i64::from(offset_minutes) * SECONDS_PER_MINUTE;
        let local_seconds = at.unix_seconds().saturating_add(offset_seconds);
        let day_number = local_seconds.div_euclid(SECONDS_PER_DAY);
        let second_of_day = local_seconds.rem_euclid(SECONDS_PER_DAY);
        let (year, month, day) = civil_from_day_number(day_number);
        Self {
            year,
            month,
            day,
            weekday: Weekday::from_day_number(day_number),
            hour: small(second_of_day / SECONDS_PER_HOUR),
            minute: small(second_of_day % SECONDS_PER_HOUR / SECONDS_PER_MINUTE),
        }
    }

    #[cfg(test)]
    pub(crate) fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Self {
        let day_number = day_number_from_civil(i64::from(year), month, day);
        Self {
            year,
            month,
            day,
            weekday: Weekday::from_day_number(day_number),
            hour,
            minute,
        }
    }

    pub(crate) const fn year(self) -> i32 {
        self.year
    }

    pub(crate) const fn month(self) -> u8 {
        self.month
    }

    pub(crate) const fn day(self) -> u8 {
        self.day
    }

    pub(crate) const fn weekday(self) -> Weekday {
        self.weekday
    }

    pub(crate) const fn hour(self) -> u8 {
        self.hour
    }

    pub(crate) const fn minute(self) -> u8 {
        self.minute
    }

    pub(crate) fn days_until(self, later: Self) -> i64 {
        later.day_number() - self.day_number()
    }

    pub(crate) fn next_date(self) -> (i32, u8, u8) {
        civil_from_day_number(self.day_number() + 1)
    }

    pub(crate) fn day_number(self) -> i64 {
        day_number_from_civil(i64::from(self.year), self.month, self.day)
    }
}

pub(crate) fn to_local(at: Timestamp) -> Option<LocalDateTime> {
    let universal = system_time_from_timestamp(at)?;
    let local = universal_to_user_time_zone(&universal)?;
    let offset_seconds = seconds_since_epoch(&local) - at.unix_seconds();
    let offset_minutes = i32::try_from(offset_seconds.div_euclid(SECONDS_PER_MINUTE)).ok()?;
    Some(LocalDateTime::from_offset(at, offset_minutes))
}

pub(crate) fn calendar_date(at: Timestamp) -> CalendarDate {
    to_local(at)
        .and_then(|local| CalendarDate::new(i64::from(local.year), local.month, local.day))
        .unwrap_or_else(|| CalendarDate::containing_utc(at))
}

fn system_time_from_timestamp(at: Timestamp) -> Option<SYSTEMTIME> {
    let ticks = at
        .unix_seconds()
        .checked_add(SECONDS_FROM_1601_TO_1970)?
        .checked_mul(FILETIME_TICKS_PER_SECOND)?;
    let ticks = u64::try_from(ticks).ok()?;
    let file_time = FILETIME {
        dwLowDateTime: u32::try_from(ticks & u64::from(u32::MAX)).ok()?,
        dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
    };
    let mut system_time = SYSTEMTIME::default();
    // SAFETY: both pointers come from references to locals that outlive the call.
    unsafe { FileTimeToSystemTime(&raw const file_time, &raw mut system_time) }.ok()?;
    Some(system_time)
}

pub(crate) fn local_to_utc(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
) -> Option<Timestamp> {
    if !is_real_date(year, month, day) || hour > 23 || minute > 59 {
        return None;
    }
    let local = SYSTEMTIME {
        wYear: u16::try_from(year).ok()?,
        wMonth: month.into(),
        wDay: day.into(),
        wHour: hour.into(),
        wMinute: minute.into(),
        ..SYSTEMTIME::default()
    };
    let universal = user_time_zone_to_universal(&local)?;
    Some(Timestamp::from_unix_seconds(seconds_since_epoch(
        &universal,
    )))
}

fn is_real_date(year: i32, month: u8, day: u8) -> bool {
    civil_from_day_number(day_number_from_civil(i64::from(year), month, day)) == (year, month, day)
}

fn user_time_zone() -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: the pointer comes from a reference to a local that outlives the call.
    let zone_id = unsafe { GetDynamicTimeZoneInformation(&raw mut zone) };
    (zone_id != TIME_ZONE_ID_INVALID).then_some(zone)
}

fn user_time_zone_to_universal(local: &SYSTEMTIME) -> Option<SYSTEMTIME> {
    let zone = user_time_zone()?;
    let mut universal = SYSTEMTIME::default();
    // SAFETY: all three pointers come from references that outlive the call, and the zone was
    // filled in by GetDynamicTimeZoneInformation.
    unsafe { TzSpecificLocalTimeToSystemTimeEx(Some(&raw const zone), local, &raw mut universal) }
        .ok()?;
    Some(universal)
}

fn universal_to_user_time_zone(universal: &SYSTEMTIME) -> Option<SYSTEMTIME> {
    let zone = user_time_zone()?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: all three pointers come from references that outlive the call, and the zone was
    // filled in by GetDynamicTimeZoneInformation.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&raw const zone), universal, &raw mut local) }
        .ok()?;
    Some(local)
}

fn seconds_since_epoch(time: &SYSTEMTIME) -> i64 {
    let day_number = day_number_from_civil(
        i64::from(time.wYear),
        small(i64::from(time.wMonth)),
        small(i64::from(time.wDay)),
    );
    day_number * SECONDS_PER_DAY
        + i64::from(time.wHour) * SECONDS_PER_HOUR
        + i64::from(time.wMinute) * SECONDS_PER_MINUTE
        + i64::from(time.wSecond)
}

pub(crate) fn civil_from_day_number(day_number: i64) -> (i32, u8, u8) {
    let shifted = day_number + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let year = i32::try_from(year).unwrap_or(if year < 0 { i32::MIN } else { i32::MAX });
    (year, small(month), small(day))
}

pub(crate) fn day_number_from_civil(year: i64, month: u8, day: u8) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub(crate) fn small(value: i64) -> u8 {
    u8::try_from(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use refined_windows_core::time::{Clock, SystemClock};
    use windows::Win32::System::SystemInformation::GetLocalTime;

    use super::*;

    fn utc(seconds: i64) -> LocalDateTime {
        LocalDateTime::from_offset(Timestamp::from_unix_seconds(seconds), 0)
    }

    #[test]
    fn the_epoch_is_thursday_first_of_january_1970() {
        assert_eq!(utc(0), LocalDateTime::at(1970, 1, 1, 0, 0));
        assert_eq!(utc(0).weekday(), Weekday::Thursday);
    }

    #[test]
    fn reads_the_hour_and_minute_of_a_known_instant() {
        let moment = utc(1_798_225_380);
        assert_eq!(moment, LocalDateTime::at(2026, 12, 25, 19, 3));
        assert_eq!(moment.weekday(), Weekday::Friday);
        assert_eq!((moment.hour(), moment.minute()), (19, 3));
    }

    #[test]
    fn finds_leap_days() {
        let leap_day_2028 = utc(1_835_395_200);
        assert_eq!(leap_day_2028, LocalDateTime::at(2028, 2, 29, 0, 0));
        assert_eq!(leap_day_2028.weekday(), Weekday::Tuesday);
        assert_eq!(utc(951_782_400), LocalDateTime::at(2000, 2, 29, 0, 0));
    }

    #[test]
    fn skips_february_29_in_century_years_that_are_not_leap() {
        let after_february_28_2100 = utc(4_107_542_400);
        assert_eq!(after_february_28_2100, LocalDateTime::at(2100, 3, 1, 0, 0));
    }

    #[test]
    fn handles_the_last_minute_of_a_year() {
        let moment = utc(1_830_297_599);
        assert_eq!(moment, LocalDateTime::at(2027, 12, 31, 23, 59));
        assert_eq!(moment.weekday(), Weekday::Friday);
    }

    #[test]
    fn handles_dates_before_the_epoch() {
        let moment = utc(-1);
        assert_eq!(moment, LocalDateTime::at(1969, 12, 31, 23, 59));
        assert_eq!(moment.weekday(), Weekday::Wednesday);
    }

    #[test]
    fn a_positive_offset_can_move_to_the_next_day_and_year() {
        let new_year_in_madrid =
            LocalDateTime::from_offset(Timestamp::from_unix_seconds(1_830_297_600 - 30 * 60), 60);
        assert_eq!(new_year_in_madrid, LocalDateTime::at(2028, 1, 1, 0, 30));
        assert_eq!(new_year_in_madrid.weekday(), Weekday::Saturday);
    }

    #[test]
    fn a_negative_offset_can_move_to_the_previous_day() {
        let moment = LocalDateTime::from_offset(Timestamp::from_unix_seconds(1_798_156_800), -300);
        assert_eq!(moment, LocalDateTime::at(2026, 12, 24, 19, 0));
        assert_eq!(moment.weekday(), Weekday::Thursday);
    }

    #[test]
    fn half_hour_offsets_shift_the_minutes() {
        let moment = LocalDateTime::from_offset(Timestamp::from_unix_seconds(1_798_156_800), 330);
        assert_eq!(moment, LocalDateTime::at(2026, 12, 25, 5, 30));
    }

    #[test]
    fn each_weekday_follows_the_previous_one() {
        let monday = LocalDateTime::at(2026, 12, 21, 12, 0);
        let expected = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
            Weekday::Monday,
        ];
        for (days_later, weekday) in (0_u8..).zip(expected) {
            let day = LocalDateTime::at(2026, 12, 21 + days_later, 12, 0);
            assert_eq!(day.weekday(), weekday);
            assert_eq!(monday.days_until(day), i64::from(days_later));
        }
    }

    #[test]
    fn days_until_crosses_months_and_years() {
        let last_day = LocalDateTime::at(2026, 12, 31, 23, 59);
        let next_year = LocalDateTime::at(2027, 1, 1, 0, 0);
        assert_eq!(last_day.days_until(next_year), 1);
        assert_eq!(next_year.days_until(last_day), -1);
        let end_of_february = LocalDateTime::at(2028, 2, 28, 10, 0);
        let first_of_march = LocalDateTime::at(2028, 3, 1, 10, 0);
        assert_eq!(end_of_february.days_until(first_of_march), 2);
    }

    #[test]
    fn the_same_day_is_zero_days_away_whatever_the_time() {
        let morning = LocalDateTime::at(2026, 12, 25, 0, 0);
        let night = LocalDateTime::at(2026, 12, 25, 23, 59);
        let next_morning = LocalDateTime::at(2026, 12, 26, 0, 0);
        assert_eq!(morning.days_until(night), 0);
        assert_eq!(night.days_until(next_morning), 1);
        assert_eq!(morning.year(), 2026);
        assert_eq!((morning.month(), morning.day()), (12, 25));
    }

    #[test]
    fn extreme_timestamps_do_not_panic() {
        let far_future = utc(i64::MAX);
        let far_past = utc(i64::MIN);
        assert_eq!(far_future.year(), i32::MAX);
        assert_eq!(far_past.year(), i32::MIN);
        assert_eq!(to_local(Timestamp::from_unix_seconds(i64::MAX)), None);
        assert_eq!(to_local(Timestamp::from_unix_seconds(i64::MIN)), None);
    }

    #[test]
    fn the_calendar_date_is_the_local_day() {
        let noon = local_to_utc(2027, 1, 1, 12, 0).unwrap();
        for hours in [11, 23] {
            let date = calendar_date(noon.plus(std::time::Duration::from_hours(hours)));
            let day = if hours == 11 { 1 } else { 2 };
            assert_eq!(CalendarDate::new(2027, 1, day), Some(date));
        }
    }

    #[test]
    fn local_to_utc_reverses_to_local() {
        let now = SystemClock.now();
        let whole_minute = Timestamp::from_unix_seconds(now.unix_seconds() / 60 * 60);
        let local = to_local(whole_minute).unwrap();
        assert_eq!(
            local_to_utc(
                local.year(),
                local.month(),
                local.day(),
                local.hour(),
                local.minute()
            ),
            Some(whole_minute)
        );
    }

    #[test]
    fn local_to_utc_rejects_impossible_dates_and_times() {
        assert_eq!(local_to_utc(2027, 2, 29, 12, 0), None);
        assert_eq!(local_to_utc(2026, 13, 1, 12, 0), None);
        assert_eq!(local_to_utc(2026, 4, 31, 12, 0), None);
        assert_eq!(local_to_utc(2026, 4, 30, 24, 0), None);
        assert_eq!(local_to_utc(2026, 4, 30, 23, 60), None);
        assert!(local_to_utc(2028, 2, 29, 12, 0).is_some());
    }

    #[test]
    fn to_local_matches_the_windows_local_clock() {
        for _attempt in 0..3 {
            let converted = to_local(SystemClock.now()).unwrap();
            // SAFETY: GetLocalTime only fills and returns a SYSTEMTIME value.
            let windows_now = unsafe { GetLocalTime() };
            let reported = LocalDateTime::at(
                i32::from(windows_now.wYear),
                u8::try_from(windows_now.wMonth).unwrap(),
                u8::try_from(windows_now.wDay).unwrap(),
                u8::try_from(windows_now.wHour).unwrap(),
                u8::try_from(windows_now.wMinute).unwrap(),
            );
            if converted == reported {
                return;
            }
        }
        panic!("to_local disagreed with GetLocalTime three times in a row");
    }
}
