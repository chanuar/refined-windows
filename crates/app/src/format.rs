use std::time::Duration;

use crate::local_time::{LocalDateTime, Weekday};

const MONTH_NAMES: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

const MONTH_SHORT_NAMES: [&str; 12] = [
    "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.", "dic.",
];

const MONTH_LABELS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];

const MINUTES_PER_HOUR: u64 = 60;
const MINUTES_PER_DAY: u64 = 24 * MINUTES_PER_HOUR;
const LAST_WEEKDAY_NAMED_RESET: i64 = 6;

pub(crate) fn clock(local: LocalDateTime) -> String {
    format!("{:02}:{:02}", local.hour(), local.minute())
}

pub(crate) fn short_date(local: LocalDateTime) -> String {
    format!(
        "{} {} {}",
        weekday_short_name(local.weekday()),
        local.day(),
        month_label(local.month())
    )
}

pub(crate) fn ago(elapsed: Duration) -> String {
    format!("hace {}", span(elapsed))
}

pub(crate) fn within(left: Duration) -> String {
    format!("dentro de {}", span(left))
}

pub(crate) fn reset_text(now: LocalDateTime, reset: LocalDateTime, left: Duration) -> String {
    let time = clock(reset);
    match now.days_until(reset) {
        0 => format!("Se reinicia a las {time}, {}", within(left)),
        1 => format!("Se reinicia mañana a las {time}"),
        2..=LAST_WEEKDAY_NAMED_RESET => format!(
            "Se reinicia el {} a las {time}",
            weekday_name(reset.weekday())
        ),
        _ => format!("Se reinicia el {} a las {time}", date(reset)),
    }
}

pub(crate) fn updated_text(
    now: LocalDateTime,
    read_at: LocalDateTime,
    elapsed: Duration,
    fresh: bool,
) -> String {
    let time = clock(read_at);
    let ago = ago(elapsed);
    match (fresh, day_before_time(now, read_at)) {
        (true, None) => format!("Actualizado a las {time} ({ago})"),
        (true, Some(day)) => format!("Actualizado {day} a las {time} ({ago})"),
        (false, None) => format!("Sin datos nuevos desde las {time} ({ago})"),
        (false, Some(day)) => format!("Sin datos nuevos desde {day} a las {time} ({ago})"),
    }
}

pub(crate) fn waiting_for_claude_code(now: LocalDateTime, read_at: LocalDateTime) -> String {
    let time = clock(read_at);
    match day_before_time(now, read_at) {
        None => format!(
            "Sin datos desde las {time}. Llegan desde Claude Code o la app de escritorio de Claude."
        ),
        Some(day) => format!(
            "Sin datos desde {day} a las {time}. Llegan desde Claude Code o la app de escritorio de Claude."
        ),
    }
}

pub(crate) fn last_read_github(
    now: LocalDateTime,
    read_at: LocalDateTime,
    elapsed: Duration,
    online: bool,
) -> String {
    if !online {
        return format!("sin conexión, dato de {}", ago(elapsed));
    }
    let time = clock(read_at);
    match day_before_time(now, read_at) {
        None => format!("actualizado a las {time}"),
        Some(day) => format!("actualizado {day} a las {time}"),
    }
}

pub(crate) fn percent(value: f64) -> String {
    if value.is_nan() || value < 0.5 {
        return "0%".to_owned();
    }
    format!("{:.0}%", value.round())
}

pub(crate) fn month_name(month: u8) -> &'static str {
    by_month(&MONTH_NAMES, month)
}

pub(crate) fn month_short(month: u8) -> &'static str {
    by_month(&MONTH_SHORT_NAMES, month)
}

pub(crate) fn month_label(month: u8) -> &'static str {
    by_month(&MONTH_LABELS, month)
}

const fn weekday_short_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "lun",
        Weekday::Tuesday => "mar",
        Weekday::Wednesday => "mié",
        Weekday::Thursday => "jue",
        Weekday::Friday => "vie",
        Weekday::Saturday => "sáb",
        Weekday::Sunday => "dom",
    }
}

pub(crate) fn weekday_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "lunes",
        Weekday::Tuesday => "martes",
        Weekday::Wednesday => "miércoles",
        Weekday::Thursday => "jueves",
        Weekday::Friday => "viernes",
        Weekday::Saturday => "sábado",
        Weekday::Sunday => "domingo",
    }
}

pub(crate) fn commits_this_month(month: u8) -> String {
    format!("commits en {}", month_name(month))
}

pub(crate) fn commits_this_month_short(month: u8) -> String {
    format!("commits en {}", month_short(month))
}

fn span(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    if minutes == 0 {
        return "menos de 1 min".to_owned();
    }
    if minutes < MINUTES_PER_HOUR {
        return format!("{minutes} min");
    }
    if minutes < MINUTES_PER_DAY {
        let hours = minutes / MINUTES_PER_HOUR;
        return match minutes % MINUTES_PER_HOUR {
            0 => format!("{hours} h"),
            rest => format!("{hours} h {rest} min"),
        };
    }
    match minutes / MINUTES_PER_DAY {
        1 => "1 día".to_owned(),
        days => format!("{days} días"),
    }
}

fn day_before_time(now: LocalDateTime, at: LocalDateTime) -> Option<String> {
    match at.days_until(now) {
        ..=0 => None,
        1 => Some("ayer".to_owned()),
        _ => Some(format!("el {}", date(at))),
    }
}

pub(crate) fn date(local: LocalDateTime) -> String {
    format!("{} de {}", local.day(), month_name(local.month()))
}

fn by_month(names: &[&'static str; 12], month: u8) -> &'static str {
    usize::from(month)
        .checked_sub(1)
        .and_then(|index| names.get(index))
        .copied()
        .unwrap_or_default()
}

const BYTES_PER_GIGABYTE: u64 = 1024 * 1024 * 1024;

pub(crate) fn gigabytes(bytes: u64) -> String {
    let tenths = bytes
        .saturating_mul(10)
        .saturating_add(BYTES_PER_GIGABYTE / 2)
        / BYTES_PER_GIGABYTE;
    format!("{},{}", tenths / 10, tenths % 10)
}

pub(crate) fn track_time(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime::at(year, month, day, hour, minute)
    }

    fn minutes(count: u64) -> Duration {
        Duration::from_mins(count)
    }

    fn hours_and_minutes(hours: u64, extra_minutes: u64) -> Duration {
        Duration::from_hours(hours) + Duration::from_mins(extra_minutes)
    }

    #[test]
    fn clock_pads_hours_and_minutes_to_two_digits() {
        assert_eq!(clock(at(2026, 12, 25, 19, 23)), "19:23");
        assert_eq!(clock(at(2026, 12, 25, 9, 5)), "09:05");
        assert_eq!(clock(at(2026, 12, 25, 0, 0)), "00:00");
        assert_eq!(clock(at(2026, 12, 25, 23, 59)), "23:59");
    }

    #[test]
    fn ago_under_a_minute_says_less_than_one_minute() {
        assert_eq!(ago(Duration::ZERO), "hace menos de 1 min");
        assert_eq!(ago(Duration::from_secs(59)), "hace menos de 1 min");
    }

    #[test]
    fn ago_counts_whole_minutes() {
        assert_eq!(ago(Duration::from_secs(60)), "hace 1 min");
        assert_eq!(ago(Duration::from_secs(119)), "hace 1 min");
        assert_eq!(ago(minutes(12)), "hace 12 min");
        assert_eq!(ago(minutes(59)), "hace 59 min");
        assert_eq!(ago(Duration::from_secs(60 * 60 - 1)), "hace 59 min");
    }

    #[test]
    fn ago_switches_to_hours_at_sixty_minutes() {
        assert_eq!(ago(minutes(60)), "hace 1 h");
        assert_eq!(ago(minutes(61)), "hace 1 h 1 min");
        assert_eq!(ago(hours_and_minutes(2, 21)), "hace 2 h 21 min");
        assert_eq!(ago(Duration::from_hours(2)), "hace 2 h");
        assert_eq!(ago(hours_and_minutes(23, 59)), "hace 23 h 59 min");
    }

    #[test]
    fn ago_switches_to_days_at_twenty_four_hours() {
        assert_eq!(ago(Duration::from_hours(24)), "hace 1 día");
        assert_eq!(ago(hours_and_minutes(47, 59)), "hace 1 día");
        assert_eq!(ago(Duration::from_hours(48)), "hace 2 días");
        assert_eq!(ago(Duration::from_hours(72)), "hace 3 días");
    }

    #[test]
    fn within_uses_the_same_units_as_ago() {
        assert_eq!(within(Duration::from_secs(30)), "dentro de menos de 1 min");
        assert_eq!(within(minutes(1)), "dentro de 1 min");
        assert_eq!(within(minutes(45)), "dentro de 45 min");
        assert_eq!(within(minutes(59)), "dentro de 59 min");
        assert_eq!(within(minutes(60)), "dentro de 1 h");
        assert_eq!(within(hours_and_minutes(1, 11)), "dentro de 1 h 11 min");
        assert_eq!(within(Duration::from_hours(2)), "dentro de 2 h");
        assert_eq!(within(hours_and_minutes(23, 59)), "dentro de 23 h 59 min");
        assert_eq!(within(Duration::from_hours(24)), "dentro de 1 día");
        assert_eq!(within(Duration::from_hours(48)), "dentro de 2 días");
    }

    #[test]
    fn reset_today_gives_the_time_and_the_wait() {
        let now = at(2026, 12, 25, 19, 23);
        let reset = at(2026, 12, 25, 20, 34);
        assert_eq!(
            reset_text(now, reset, hours_and_minutes(1, 11)),
            "Se reinicia a las 20:34, dentro de 1 h 11 min"
        );
    }

    #[test]
    fn reset_just_before_midnight_is_still_today() {
        let now = at(2026, 12, 25, 23, 50);
        let reset = at(2026, 12, 25, 23, 59);
        assert_eq!(
            reset_text(now, reset, minutes(9)),
            "Se reinicia a las 23:59, dentro de 9 min"
        );
    }

    #[test]
    fn reset_on_the_next_day_says_tomorrow() {
        let now = at(2026, 12, 25, 23, 59);
        let reset = at(2026, 12, 26, 0, 1);
        assert_eq!(
            reset_text(now, reset, minutes(2)),
            "Se reinicia mañana a las 00:01"
        );
        let reset = at(2026, 12, 26, 9, 0);
        assert_eq!(
            reset_text(now, reset, hours_and_minutes(9, 1)),
            "Se reinicia mañana a las 09:00"
        );
    }

    #[test]
    fn reset_tomorrow_works_across_the_new_year() {
        let now = at(2026, 12, 31, 22, 0);
        let reset = at(2027, 1, 1, 9, 0);
        assert_eq!(
            reset_text(now, reset, Duration::from_hours(11)),
            "Se reinicia mañana a las 09:00"
        );
    }

    #[test]
    fn reset_within_six_days_names_the_weekday() {
        let friday = at(2026, 12, 25, 19, 23);
        let sunday = at(2026, 12, 27, 0, 35);
        assert_eq!(
            reset_text(friday, sunday, hours_and_minutes(29, 12)),
            "Se reinicia el domingo a las 00:35"
        );
        let thursday = at(2026, 12, 31, 8, 0);
        assert_eq!(
            reset_text(friday, thursday, Duration::from_hours(132)),
            "Se reinicia el jueves a las 08:00"
        );
    }

    #[test]
    fn reset_a_week_or_more_away_gives_the_date() {
        let friday = at(2026, 12, 25, 19, 23);
        let next_friday = at(2027, 1, 1, 9, 0);
        assert_eq!(
            reset_text(friday, next_friday, Duration::from_hours(158)),
            "Se reinicia el 1 de enero a las 09:00"
        );
        let later = at(2027, 1, 3, 9, 0);
        assert_eq!(
            reset_text(friday, later, Duration::from_hours(206)),
            "Se reinicia el 3 de enero a las 09:00"
        );
    }

    #[test]
    fn fresh_reading_from_today() {
        let now = at(2026, 12, 25, 19, 24);
        let read_at = at(2026, 12, 25, 19, 23);
        assert_eq!(
            updated_text(now, read_at, minutes(1), true),
            "Actualizado a las 19:23 (hace 1 min)"
        );
        assert_eq!(
            updated_text(now, read_at, Duration::from_secs(20), true),
            "Actualizado a las 19:23 (hace menos de 1 min)"
        );
    }

    #[test]
    fn stale_reading_from_today() {
        let now = at(2026, 12, 25, 19, 23);
        let read_at = at(2026, 12, 25, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(2, 21), false),
            "Sin datos nuevos desde las 17:02 (hace 2 h 21 min)"
        );
    }

    #[test]
    fn reading_from_yesterday_says_yesterday() {
        let now = at(2026, 12, 26, 13, 5);
        let read_at = at(2026, 12, 25, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(20, 3), false),
            "Sin datos nuevos desde ayer a las 17:02 (hace 20 h 3 min)"
        );
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(20, 3), true),
            "Actualizado ayer a las 17:02 (hace 20 h 3 min)"
        );
    }

    #[test]
    fn reading_from_yesterday_works_across_the_new_year() {
        let now = at(2027, 1, 1, 0, 10);
        let read_at = at(2026, 12, 31, 23, 55);
        assert_eq!(
            updated_text(now, read_at, minutes(15), true),
            "Actualizado ayer a las 23:55 (hace 15 min)"
        );
    }

    #[test]
    fn older_reading_gives_the_date() {
        let now = at(2027, 1, 7, 18, 0);
        let read_at = at(2027, 1, 3, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(96, 58), false),
            "Sin datos nuevos desde el 3 de enero a las 17:02 (hace 4 días)"
        );
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(96, 58), true),
            "Actualizado el 3 de enero a las 17:02 (hace 4 días)"
        );
    }

    #[test]
    fn reading_stamped_after_now_reads_as_today() {
        let now = at(2026, 12, 25, 23, 59);
        let read_at = at(2026, 12, 26, 0, 1);
        assert_eq!(
            updated_text(now, read_at, Duration::ZERO, true),
            "Actualizado a las 00:01 (hace menos de 1 min)"
        );
    }

    #[test]
    fn github_online_gives_the_read_time() {
        let now = at(2026, 12, 25, 19, 23);
        assert_eq!(
            last_read_github(now, at(2026, 12, 25, 19, 20), minutes(3), true),
            "actualizado a las 19:20"
        );
        assert_eq!(
            last_read_github(
                now,
                at(2026, 12, 24, 22, 10),
                hours_and_minutes(21, 13),
                true
            ),
            "actualizado ayer a las 22:10"
        );
        assert_eq!(
            last_read_github(now, at(2026, 12, 20, 9, 0), Duration::from_hours(130), true),
            "actualizado el 20 de diciembre a las 09:00"
        );
    }

    #[test]
    fn github_offline_gives_the_age_of_the_data() {
        let now = at(2026, 12, 25, 19, 23);
        let read_at = at(2026, 12, 25, 17, 23);
        assert_eq!(
            last_read_github(now, read_at, Duration::from_hours(2), false),
            "sin conexión, dato de hace 2 h"
        );
        assert_eq!(
            last_read_github(now, read_at, Duration::from_secs(10), false),
            "sin conexión, dato de hace menos de 1 min"
        );
    }

    #[test]
    fn percent_rounds_to_whole_numbers() {
        assert_eq!(percent(94.0), "94%");
        assert_eq!(percent(94.4), "94%");
        assert_eq!(percent(94.5), "95%");
        assert_eq!(percent(99.6), "100%");
        assert_eq!(percent(100.0), "100%");
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.5), "1%");
    }

    #[test]
    fn percent_never_shows_negative_or_invalid_values() {
        assert_eq!(percent(0.4), "0%");
        assert_eq!(percent(-0.0), "0%");
        assert_eq!(percent(-3.0), "0%");
        assert_eq!(percent(f64::NAN), "0%");
    }

    #[test]
    fn month_names_in_every_form() {
        let expected = [
            ("enero", "ene.", "ene"),
            ("febrero", "feb.", "feb"),
            ("marzo", "mar.", "mar"),
            ("abril", "abr.", "abr"),
            ("mayo", "may.", "may"),
            ("junio", "jun.", "jun"),
            ("julio", "jul.", "jul"),
            ("agosto", "ago.", "ago"),
            ("septiembre", "sep.", "sep"),
            ("octubre", "oct.", "oct"),
            ("noviembre", "nov.", "nov"),
            ("diciembre", "dic.", "dic"),
        ];
        for (month, (name, short, label)) in (1_u8..).zip(expected) {
            assert_eq!(month_name(month), name);
            assert_eq!(month_short(month), short);
            assert_eq!(month_label(month), label);
        }
    }

    #[test]
    fn invalid_months_have_no_name() {
        for month in [0, 13, u8::MAX] {
            assert_eq!(month_name(month), "");
            assert_eq!(month_short(month), "");
            assert_eq!(month_label(month), "");
        }
    }

    #[test]
    fn short_dates_name_the_weekday_day_and_month() {
        assert_eq!(short_date(at(2026, 12, 26, 18, 13)), "sáb 26 dic");
        assert_eq!(short_date(at(2026, 3, 4, 9, 0)), "mié 4 mar");
    }

    #[test]
    fn weekday_names_are_lowercase_spanish() {
        let names: Vec<&str> = (21..=27)
            .map(|day| weekday_name(at(2026, 12, day, 12, 0).weekday()))
            .collect();
        assert_eq!(
            names,
            [
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
                "domingo"
            ]
        );
    }

    #[test]
    fn commits_this_month_in_long_and_short_form() {
        assert_eq!(commits_this_month(12), "commits en diciembre");
        assert_eq!(commits_this_month_short(12), "commits en dic.");
        assert_eq!(commits_this_month(5), "commits en mayo");
        assert_eq!(commits_this_month_short(5), "commits en may.");
    }

    #[test]
    fn sizes_use_one_decimal_with_a_comma() {
        assert_eq!(gigabytes(14_818_667_315), "13,8");
        assert_eq!(gigabytes(0), "0,0");
        assert_eq!(gigabytes(34_359_738_368), "32,0");
    }

    #[test]
    fn track_times_read_like_a_player() {
        assert_eq!(track_time(Duration::from_secs(83)), "1:23");
        assert_eq!(track_time(Duration::from_secs(7)), "0:07");
        assert_eq!(track_time(Duration::from_secs(3723)), "1:02:03");
    }
}
