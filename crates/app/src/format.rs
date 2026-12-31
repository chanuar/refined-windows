use std::time::Duration;

use refined_windows_core::hotkey::Hotkey;
use refined_windows_sources::github::CalendarDate;

use crate::language::{Hours, Language, Locale};
use crate::local_time::{LocalDateTime, Weekday};

const SPANISH_MONTHS: [&str; 12] = [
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

const SPANISH_SHORT_MONTHS: [&str; 12] = [
    "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.", "dic.",
];

const SPANISH_MONTH_LABELS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];

const ENGLISH_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const ENGLISH_SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const MINUTES_PER_HOUR: u64 = 60;
const MINUTES_PER_DAY: u64 = 24 * MINUTES_PER_HOUR;
const LAST_WEEKDAY_NAMED_RESET: i64 = 6;

pub(crate) fn clock(local: LocalDateTime, locale: Locale) -> String {
    let (hour, minute) = (local.hour(), local.minute());
    match locale.hours {
        Hours::TwentyFour => format!("{hour:02}:{minute:02}"),
        Hours::Twelve => {
            let half = if hour < 12 {
                locale.pick("a. m.", "AM")
            } else {
                locale.pick("p. m.", "PM")
            };
            let hour = match hour % 12 {
                0 => 12,
                hour => hour,
            };
            format!("{hour}:{minute:02} {half}")
        }
    }
}

fn at_time(time: &str) -> String {
    format!("a {}", the_time(time))
}

fn the_time(time: &str) -> String {
    let hour = time.split(':').next();
    let is_one = hour.is_some_and(|hour| matches!(hour, "1" | "01"));
    let article = if is_one { "la" } else { "las" };
    format!("{article} {time}")
}

pub(crate) fn hotkey(hotkey: Hotkey, locale: Locale) -> String {
    let text = hotkey.to_string();
    match text.strip_suffix("Space") {
        Some(modifiers) => format!("{modifiers}{}", locale.pick("Espacio", "Space")),
        None => text,
    }
}

pub(crate) fn moment(today: LocalDateTime, at: LocalDateTime, locale: Locale) -> String {
    if at.days_until(today) == 0 {
        clock(at, locale)
    } else {
        short_date(at, locale)
    }
}

pub(crate) fn on_moment(today: LocalDateTime, at: LocalDateTime, locale: Locale) -> String {
    let moment = moment(today, at, locale);
    let is_today = at.days_until(today) == 0;
    match (locale.language, is_today) {
        (Language::Spanish, true) => at_time(&moment),
        (Language::Spanish, false) => format!("el {moment}"),
        (Language::English, true) => format!("at {moment}"),
        (Language::English, false) => format!("on {moment}"),
    }
}

pub(crate) fn short_date(local: LocalDateTime, locale: Locale) -> String {
    let weekday = weekday_short_name(local.weekday(), locale);
    let day = local.day();
    let month = month_label(local.month(), locale);
    match locale.language {
        Language::Spanish => format!("{weekday} {day} {month}"),
        Language::English => format!("{weekday}, {month} {day}"),
    }
}

pub(crate) fn ago(elapsed: Duration, locale: Locale) -> String {
    let span = span(elapsed, locale);
    match locale.language {
        Language::Spanish => format!("hace {span}"),
        Language::English => format!("{span} ago"),
    }
}

pub(crate) fn within(left: Duration, locale: Locale) -> String {
    format!("{} {}", locale.pick("dentro de", "in"), span(left, locale))
}

pub(crate) fn reset_text(
    now: LocalDateTime,
    reset: LocalDateTime,
    left: Duration,
    locale: Locale,
) -> String {
    let time = clock(reset, locale);
    let day = match now.days_until(reset) {
        0 => {
            let within = within(left, locale);
            return match locale.language {
                Language::Spanish => format!("Se reinicia {}, {within}", at_time(&time)),
                Language::English => format!("Resets at {time}, {within}"),
            };
        }
        1 => locale.pick("mañana", "tomorrow").to_owned(),
        2..=LAST_WEEKDAY_NAMED_RESET => format!(
            "{} {}",
            locale.pick("el", "on"),
            weekday_name(reset.weekday(), locale)
        ),
        _ => on_date(reset, locale),
    };
    match locale.language {
        Language::Spanish => format!("Se reinicia {day} {}", at_time(&time)),
        Language::English => format!("Resets {day} at {time}"),
    }
}

pub(crate) fn updated_text(
    now: LocalDateTime,
    read_at: LocalDateTime,
    elapsed: Duration,
    fresh: bool,
    locale: Locale,
) -> String {
    let time = clock(read_at, locale);
    let ago = ago(elapsed, locale);
    let day = day_before_time(now, read_at, locale);
    match locale.language {
        Language::Spanish => match (fresh, day) {
            (true, None) => format!("Actualizado {} ({ago})", at_time(&time)),
            (true, Some(day)) => format!("Actualizado {day} {} ({ago})", at_time(&time)),
            (false, None) => {
                format!("Sin datos nuevos desde {} ({ago})", the_time(&time))
            }
            (false, Some(day)) => {
                format!("Sin datos nuevos desde {day} {}", at_time(&time))
            }
        },
        Language::English => match (fresh, day) {
            (true, None) => format!("Updated at {time} ({ago})"),
            (true, Some(day)) => format!("Updated {day} at {time} ({ago})"),
            (false, None) => format!("No new data since {time} ({ago})"),
            (false, Some(day)) => format!("Last updated {day} at {time} ({ago})"),
        },
    }
}

pub(crate) fn checked_text(now: LocalDateTime, at: LocalDateTime, locale: Locale) -> String {
    let time = clock(at, locale);
    match (locale.language, day_before_time(now, at, locale)) {
        (Language::Spanish, None) => format!("Comprobado {}.", at_time(&time)),
        (Language::Spanish, Some(day)) => format!("Comprobado {day} {}.", at_time(&time)),
        (Language::English, None) => format!("Checked at {time}."),
        (Language::English, Some(day)) => format!("Checked {day} at {time}."),
    }
}

pub(crate) fn last_read(
    now: LocalDateTime,
    read_at: LocalDateTime,
    elapsed: Duration,
    failure: Option<&str>,
    locale: Locale,
) -> String {
    if let Some(failure) = failure {
        return format!("{failure}, {}", data_age(elapsed, locale));
    }
    let time = clock(read_at, locale);
    match (locale.language, day_before_time(now, read_at, locale)) {
        (Language::Spanish, None) => format!("actualizado {}", at_time(&time)),
        (Language::Spanish, Some(day)) => format!("actualizado {day} {}", at_time(&time)),
        (Language::English, None) => format!("updated at {time}"),
        (Language::English, Some(day)) => format!("updated {day} at {time}"),
    }
}

pub(crate) fn data_age(elapsed: Duration, locale: Locale) -> String {
    format!(
        "{} {}",
        locale.pick("dato de", "data from"),
        ago(elapsed, locale)
    )
}

pub(crate) fn percent(value: f64) -> String {
    if value.is_nan() || value < 0.5 {
        return "0%".to_owned();
    }
    format!("{:.0}%", value.round())
}

pub(crate) fn month_name(month: u8, locale: Locale) -> &'static str {
    by_month(locale.pick(&SPANISH_MONTHS, &ENGLISH_MONTHS), month)
}

pub(crate) fn month_short(month: u8, locale: Locale) -> &'static str {
    by_month(
        locale.pick(&SPANISH_SHORT_MONTHS, &ENGLISH_SHORT_MONTHS),
        month,
    )
}

pub(crate) fn month_label(month: u8, locale: Locale) -> &'static str {
    by_month(
        locale.pick(&SPANISH_MONTH_LABELS, &ENGLISH_SHORT_MONTHS),
        month,
    )
}

pub(crate) const fn weekday_short_name(weekday: Weekday, locale: Locale) -> &'static str {
    match weekday {
        Weekday::Monday => locale.pick("lun", "Mon"),
        Weekday::Tuesday => locale.pick("mar", "Tue"),
        Weekday::Wednesday => locale.pick("mié", "Wed"),
        Weekday::Thursday => locale.pick("jue", "Thu"),
        Weekday::Friday => locale.pick("vie", "Fri"),
        Weekday::Saturday => locale.pick("sáb", "Sat"),
        Weekday::Sunday => locale.pick("dom", "Sun"),
    }
}

pub(crate) const fn weekday_initial(weekday: Weekday, locale: Locale) -> &'static str {
    match weekday {
        Weekday::Monday => locale.pick("L", "Mo"),
        Weekday::Tuesday => locale.pick("M", "Tu"),
        Weekday::Wednesday => locale.pick("X", "We"),
        Weekday::Thursday => locale.pick("J", "Th"),
        Weekday::Friday => locale.pick("V", "Fr"),
        Weekday::Saturday => locale.pick("S", "Sa"),
        Weekday::Sunday => locale.pick("D", "Su"),
    }
}

pub(crate) fn long_date(local: LocalDateTime, locale: Locale) -> String {
    let weekday = weekday_name(local.weekday(), locale);
    let day = local.day();
    let month = month_name(local.month(), locale);
    match locale.language {
        Language::Spanish => format!("{}, {day} de {month}", capitalized(weekday)),
        Language::English => format!("{weekday}, {month} {day}"),
    }
}

pub(crate) fn month_and_year(month: u8, year: i32, locale: Locale) -> String {
    let month = month_name(month, locale);
    match locale.language {
        Language::Spanish => format!("{} de {year}", capitalized(month)),
        Language::English => format!("{month} {year}"),
    }
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map_or_default(|first| first.to_uppercase().chain(characters).collect())
}

pub(crate) fn weekday_name(weekday: Weekday, locale: Locale) -> &'static str {
    match weekday {
        Weekday::Monday => locale.pick("lunes", "Monday"),
        Weekday::Tuesday => locale.pick("martes", "Tuesday"),
        Weekday::Wednesday => locale.pick("miércoles", "Wednesday"),
        Weekday::Thursday => locale.pick("jueves", "Thursday"),
        Weekday::Friday => locale.pick("viernes", "Friday"),
        Weekday::Saturday => locale.pick("sábado", "Saturday"),
        Weekday::Sunday => locale.pick("domingo", "Sunday"),
    }
}

pub(crate) fn commits_this_month(count: u32, month: u8, locale: Locale) -> String {
    format!(
        "{} {} {}",
        commits(count),
        locale.pick("en", "in"),
        month_name(month, locale)
    )
}

pub(crate) fn commits_this_month_short(count: u32, month: u8, locale: Locale) -> String {
    format!(
        "{} {} {}",
        commits(count),
        locale.pick("en", "in"),
        month_short(month, locale)
    )
}

pub(crate) fn repositories_with_most_commits(month: u8, locale: Locale) -> String {
    format!(
        "{} {}",
        locale.pick("Repos con más", "Repositories with the most"),
        commits_this_month(0, month, locale)
    )
}

pub(crate) fn no_commits(month: u8, locale: Locale) -> String {
    format!(
        "{} {}",
        locale.pick("Sin", "No"),
        commits_this_month(0, month, locale)
    )
}

pub(crate) fn contributions_this_month(count: u32, month: u8, locale: Locale) -> String {
    let name = month_name(month, locale);
    match (locale.language, count) {
        (Language::Spanish, 1) => format!("contribución en {name}"),
        (Language::Spanish, _) => format!("contribuciones en {name}"),
        (Language::English, 1) => format!("contribution in {name}"),
        (Language::English, _) => format!("contributions in {name}"),
    }
}

/// The names of the long months do not fit in a tile.
pub(crate) fn contributions_in_tile(count: u32, month: u8, locale: Locale) -> String {
    let month = month_short(month, locale);
    match (locale.language, count) {
        (Language::Spanish, 1) => format!("contribución en {month}"),
        (Language::Spanish, _) => format!("contribuciones en {month}"),
        (Language::English, 1) => format!("contribution in {month}"),
        (Language::English, _) => format!("contributions in {month}"),
    }
}

pub(crate) const fn contributions_in_a_year(count: u32, locale: Locale) -> &'static str {
    if count == 1 {
        locale.pick("contribución en un año", "contribution in a year")
    } else {
        locale.pick("contribuciones en un año", "contributions in a year")
    }
}

pub(crate) fn contributions_this_month_short(month: u8, locale: Locale) -> String {
    format!(
        "contrib. {} {}",
        locale.pick("en", "in"),
        month_short(month, locale)
    )
}

pub(crate) fn no_contributions(month: u8, locale: Locale) -> String {
    format!(
        "{} {}",
        locale.pick("Sin", "No"),
        contributions_this_month(0, month, locale)
    )
}

pub(crate) fn most_active_projects(month: u8, locale: Locale) -> String {
    format!(
        "{} {}",
        locale.pick(
            "Proyectos con más actividad en",
            "Projects with the most activity in"
        ),
        month_name(month, locale)
    )
}

pub(crate) fn contributions_since(count: u32, day: CalendarDate, locale: Locale) -> String {
    let month = month_label(day.month(), locale);
    match (locale.language, count) {
        (Language::Spanish, 1) => format!("contrib. desde el {} {month}", day.day()),
        (Language::Spanish, _) => format!("contribs. desde el {} {month}", day.day()),
        (Language::English, 1) => format!("contribution since {month} {}", day.day()),
        (Language::English, _) => format!("contributions since {month} {}", day.day()),
    }
}

pub(crate) fn open_merge_requests(count: u32, locale: Locale) -> String {
    if count == 1 {
        locale.pick("MR tuya abierta", "open MR of yours")
    } else {
        locale.pick("MRs tuyas abiertas", "your open MRs")
    }
    .to_owned()
}

pub(crate) fn open_pull_requests(count: u32, locale: Locale) -> String {
    if count == 1 {
        locale.pick("PR tuya abierta", "open PR of yours")
    } else {
        locale.pick("PRs tuyas abiertas", "your open PRs")
    }
    .to_owned()
}

pub(crate) fn pending_reviews(count: u32, locale: Locale) -> String {
    let spanish = if count == 1 {
        "pendiente de tu revisión"
    } else {
        "pendientes de tu revisión"
    };
    locale.pick(spanish, "waiting for your review").to_owned()
}

const fn commits(count: u32) -> &'static str {
    if count == 1 { "commit" } else { "commits" }
}

fn span(duration: Duration, locale: Locale) -> String {
    let minutes = duration.as_secs() / 60;
    if minutes == 0 {
        return locale.pick("menos de 1 min", "less than 1 min").to_owned();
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
        1 => locale.pick("1 día", "1 day").to_owned(),
        days => format!("{days} {}", locale.pick("días", "days")),
    }
}

fn day_before_time(now: LocalDateTime, at: LocalDateTime, locale: Locale) -> Option<String> {
    match at.days_until(now) {
        ..=0 => None,
        1 => Some(locale.pick("ayer", "yesterday").to_owned()),
        _ => Some(on_date(at, locale)),
    }
}

fn on_date(local: LocalDateTime, locale: Locale) -> String {
    let day = local.day();
    let month = month_name(local.month(), locale);
    match locale.language {
        Language::Spanish => format!("el {day} de {month}"),
        Language::English => format!("on {month} {day}"),
    }
}

fn by_month(names: &[&'static str; 12], month: u8) -> &'static str {
    usize::from(month)
        .checked_sub(1)
        .and_then(|index| names.get(index))
        .copied()
        .unwrap_or_default()
}

const BYTES_PER_GIGABYTE: u64 = 1024 * 1024 * 1024;

pub(crate) fn gigabytes(bytes: u64, locale: Locale) -> String {
    let tenths = bytes
        .saturating_mul(10)
        .saturating_add(BYTES_PER_GIGABYTE / 2)
        / BYTES_PER_GIGABYTE;
    format!("{}{}{}", tenths / 10, locale.pick(',', '.'), tenths % 10)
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
    use crate::language::tests::{ENGLISH, SPANISH};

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
        assert_eq!(clock(at(2026, 12, 25, 19, 23), SPANISH), "19:23");
        assert_eq!(clock(at(2026, 12, 25, 9, 5), SPANISH), "09:05");
        assert_eq!(clock(at(2026, 12, 25, 0, 0), SPANISH), "00:00");
        assert_eq!(clock(at(2026, 12, 25, 23, 59), SPANISH), "23:59");
    }

    #[test]
    fn ago_under_a_minute_says_less_than_one_minute() {
        assert_eq!(ago(Duration::ZERO, SPANISH), "hace menos de 1 min");
        assert_eq!(ago(Duration::from_secs(59), SPANISH), "hace menos de 1 min");
    }

    #[test]
    fn ago_counts_whole_minutes() {
        assert_eq!(ago(Duration::from_secs(60), SPANISH), "hace 1 min");
        assert_eq!(ago(Duration::from_secs(119), SPANISH), "hace 1 min");
        assert_eq!(ago(minutes(12), SPANISH), "hace 12 min");
        assert_eq!(ago(minutes(59), SPANISH), "hace 59 min");
        assert_eq!(
            ago(Duration::from_secs(60 * 60 - 1), SPANISH),
            "hace 59 min"
        );
    }

    #[test]
    fn ago_switches_to_hours_at_sixty_minutes() {
        assert_eq!(ago(minutes(60), SPANISH), "hace 1 h");
        assert_eq!(ago(minutes(61), SPANISH), "hace 1 h 1 min");
        assert_eq!(ago(hours_and_minutes(2, 21), SPANISH), "hace 2 h 21 min");
        assert_eq!(ago(Duration::from_hours(2), SPANISH), "hace 2 h");
        assert_eq!(ago(hours_and_minutes(23, 59), SPANISH), "hace 23 h 59 min");
    }

    #[test]
    fn ago_switches_to_days_at_twenty_four_hours() {
        assert_eq!(ago(Duration::from_hours(24), SPANISH), "hace 1 día");
        assert_eq!(ago(hours_and_minutes(47, 59), SPANISH), "hace 1 día");
        assert_eq!(ago(Duration::from_hours(48), SPANISH), "hace 2 días");
        assert_eq!(ago(Duration::from_hours(72), SPANISH), "hace 3 días");
    }

    #[test]
    fn within_uses_the_same_units_as_ago() {
        assert_eq!(
            within(Duration::from_secs(30), SPANISH),
            "dentro de menos de 1 min"
        );
        assert_eq!(within(minutes(1), SPANISH), "dentro de 1 min");
        assert_eq!(within(minutes(45), SPANISH), "dentro de 45 min");
        assert_eq!(within(minutes(59), SPANISH), "dentro de 59 min");
        assert_eq!(within(minutes(60), SPANISH), "dentro de 1 h");
        assert_eq!(
            within(hours_and_minutes(1, 11), SPANISH),
            "dentro de 1 h 11 min"
        );
        assert_eq!(within(Duration::from_hours(2), SPANISH), "dentro de 2 h");
        assert_eq!(
            within(hours_and_minutes(23, 59), SPANISH),
            "dentro de 23 h 59 min"
        );
        assert_eq!(within(Duration::from_hours(24), SPANISH), "dentro de 1 día");
        assert_eq!(
            within(Duration::from_hours(48), SPANISH),
            "dentro de 2 días"
        );
    }

    #[test]
    fn reset_today_gives_the_time_and_the_wait() {
        let now = at(2026, 12, 25, 19, 23);
        let reset = at(2026, 12, 25, 20, 34);
        assert_eq!(
            reset_text(now, reset, hours_and_minutes(1, 11), SPANISH),
            "Se reinicia a las 20:34, dentro de 1 h 11 min"
        );
    }

    #[test]
    fn reset_just_before_midnight_is_still_today() {
        let now = at(2026, 12, 25, 23, 50);
        let reset = at(2026, 12, 25, 23, 59);
        assert_eq!(
            reset_text(now, reset, minutes(9), SPANISH),
            "Se reinicia a las 23:59, dentro de 9 min"
        );
    }

    #[test]
    fn reset_on_the_next_day_says_tomorrow() {
        let now = at(2026, 12, 25, 23, 59);
        let reset = at(2026, 12, 26, 0, 1);
        assert_eq!(
            reset_text(now, reset, minutes(2), SPANISH),
            "Se reinicia mañana a las 00:01"
        );
        let reset = at(2026, 12, 26, 9, 0);
        assert_eq!(
            reset_text(now, reset, hours_and_minutes(9, 1), SPANISH),
            "Se reinicia mañana a las 09:00"
        );
    }

    #[test]
    fn reset_tomorrow_works_across_the_new_year() {
        let now = at(2026, 12, 31, 22, 0);
        let reset = at(2027, 1, 1, 9, 0);
        assert_eq!(
            reset_text(now, reset, Duration::from_hours(11), SPANISH),
            "Se reinicia mañana a las 09:00"
        );
    }

    #[test]
    fn reset_within_six_days_names_the_weekday() {
        let friday = at(2026, 12, 25, 19, 23);
        let sunday = at(2026, 12, 27, 0, 35);
        assert_eq!(
            reset_text(friday, sunday, hours_and_minutes(29, 12), SPANISH),
            "Se reinicia el domingo a las 00:35"
        );
        let thursday = at(2026, 12, 31, 8, 0);
        assert_eq!(
            reset_text(friday, thursday, Duration::from_hours(132), SPANISH),
            "Se reinicia el jueves a las 08:00"
        );
    }

    #[test]
    fn reset_a_week_or_more_away_gives_the_date() {
        let friday = at(2026, 12, 25, 19, 23);
        let next_friday = at(2027, 1, 1, 9, 0);
        assert_eq!(
            reset_text(friday, next_friday, Duration::from_hours(158), SPANISH),
            "Se reinicia el 1 de enero a las 09:00"
        );
        let later = at(2027, 1, 3, 9, 0);
        assert_eq!(
            reset_text(friday, later, Duration::from_hours(206), SPANISH),
            "Se reinicia el 3 de enero a las 09:00"
        );
    }

    #[test]
    fn fresh_reading_from_today() {
        let now = at(2026, 12, 25, 19, 24);
        let read_at = at(2026, 12, 25, 19, 23);
        assert_eq!(
            updated_text(now, read_at, minutes(1), true, SPANISH),
            "Actualizado a las 19:23 (hace 1 min)"
        );
        assert_eq!(
            updated_text(now, read_at, Duration::from_secs(20), true, SPANISH),
            "Actualizado a las 19:23 (hace menos de 1 min)"
        );
    }

    #[test]
    fn stale_reading_from_today() {
        let now = at(2026, 12, 25, 19, 23);
        let read_at = at(2026, 12, 25, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(2, 21), false, SPANISH),
            "Sin datos nuevos desde las 17:02 (hace 2 h 21 min)"
        );
    }

    #[test]
    fn reading_from_yesterday_says_yesterday() {
        let now = at(2026, 12, 26, 13, 5);
        let read_at = at(2026, 12, 25, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(20, 3), false, SPANISH),
            "Sin datos nuevos desde ayer a las 17:02"
        );
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(20, 3), true, SPANISH),
            "Actualizado ayer a las 17:02 (hace 20 h 3 min)"
        );
    }

    #[test]
    fn reading_from_yesterday_works_across_the_new_year() {
        let now = at(2027, 1, 1, 0, 10);
        let read_at = at(2026, 12, 31, 23, 55);
        assert_eq!(
            updated_text(now, read_at, minutes(15), true, SPANISH),
            "Actualizado ayer a las 23:55 (hace 15 min)"
        );
    }

    #[test]
    fn older_reading_gives_the_date() {
        let now = at(2027, 1, 7, 18, 0);
        let read_at = at(2027, 1, 3, 17, 2);
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(96, 58), false, SPANISH),
            "Sin datos nuevos desde el 3 de enero a las 17:02"
        );
        assert_eq!(
            updated_text(now, read_at, hours_and_minutes(96, 58), true, SPANISH),
            "Actualizado el 3 de enero a las 17:02 (hace 4 días)"
        );
    }

    #[test]
    fn reading_stamped_after_now_reads_as_today() {
        let now = at(2026, 12, 25, 23, 59);
        let read_at = at(2026, 12, 26, 0, 1);
        assert_eq!(
            updated_text(now, read_at, Duration::ZERO, true, SPANISH),
            "Actualizado a las 00:01 (hace menos de 1 min)"
        );
    }

    #[test]
    fn github_online_gives_the_read_time() {
        let now = at(2026, 12, 25, 19, 23);
        assert_eq!(
            last_read(now, at(2026, 12, 25, 19, 20), minutes(3), None, SPANISH),
            "actualizado a las 19:20"
        );
        assert_eq!(
            last_read(
                now,
                at(2026, 12, 24, 22, 10),
                hours_and_minutes(21, 13),
                None,
                SPANISH
            ),
            "actualizado ayer a las 22:10"
        );
        assert_eq!(
            last_read(
                now,
                at(2026, 12, 20, 9, 0),
                Duration::from_hours(130),
                None,
                SPANISH
            ),
            "actualizado el 20 de diciembre a las 09:00"
        );
    }

    #[test]
    fn a_github_failure_gives_its_cause_and_the_age_of_the_data() {
        let now = at(2026, 12, 25, 19, 23);
        let read_at = at(2026, 12, 25, 17, 23);
        assert_eq!(
            last_read(
                now,
                read_at,
                Duration::from_hours(2),
                Some("sin conexión"),
                SPANISH
            ),
            "sin conexión, dato de hace 2 h"
        );
        assert_eq!(
            last_read(
                now,
                read_at,
                Duration::from_secs(10),
                Some("sin conexión"),
                SPANISH
            ),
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
            assert_eq!(month_name(month, SPANISH), name);
            assert_eq!(month_short(month, SPANISH), short);
            assert_eq!(month_label(month, SPANISH), label);
        }
    }

    #[test]
    fn invalid_months_have_no_name() {
        for month in [0, 13, u8::MAX] {
            assert_eq!(month_name(month, SPANISH), "");
            assert_eq!(month_short(month, SPANISH), "");
            assert_eq!(month_label(month, SPANISH), "");
        }
    }

    #[test]
    fn short_dates_name_the_weekday_day_and_month() {
        assert_eq!(short_date(at(2026, 12, 26, 18, 13), SPANISH), "sáb 26 dic");
        assert_eq!(short_date(at(2026, 3, 4, 9, 0), SPANISH), "mié 4 mar");
    }

    #[test]
    fn weekday_names_are_lowercase_spanish() {
        let names: Vec<&str> = (21..=27)
            .map(|day| weekday_name(at(2026, 12, day, 12, 0).weekday(), SPANISH))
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
    fn the_calendar_is_titled_in_each_language() {
        let local = at(2026, 12, 27, 16, 3);
        assert_eq!(long_date(local, SPANISH), "Domingo, 27 de diciembre");
        assert_eq!(long_date(local, ENGLISH), "Sunday, December 27");
        assert_eq!(month_and_year(1, 2027, SPANISH), "Enero de 2027");
        assert_eq!(month_and_year(1, 2027, ENGLISH), "January 2027");
    }

    #[test]
    fn commits_this_month_in_long_and_short_form() {
        assert_eq!(commits_this_month(0, 12, SPANISH), "commits en diciembre");
        assert_eq!(commits_this_month_short(2, 12, SPANISH), "commits en dic.");
        assert_eq!(commits_this_month(1, 5, SPANISH), "commit en mayo");
        assert_eq!(commits_this_month_short(1, 5, SPANISH), "commit en may.");
    }

    #[test]
    fn one_o_clock_is_singular_in_spanish() {
        assert_eq!(at_time("01:20"), "a la 01:20");
        assert_eq!(at_time("1:20 p. m."), "a la 1:20 p. m.");
        assert_eq!(at_time("13:20"), "a las 13:20");
        assert_eq!(the_time("10:01"), "las 10:01");
    }

    #[test]
    fn the_space_bar_has_a_name_in_each_language() {
        let space = Hotkey::parse("Ctrl+Alt+Space").expect("valid");
        assert_eq!(hotkey(space, SPANISH), "Ctrl+Alt+Espacio");
        assert_eq!(hotkey(space, ENGLISH), "Ctrl+Alt+Space");
        assert_eq!(hotkey(Hotkey::DEFAULT, SPANISH), "Ctrl+Alt+B");
    }

    #[test]
    fn sizes_use_one_decimal_with_a_comma() {
        assert_eq!(gigabytes(14_818_667_315, SPANISH), "13,8");
        assert_eq!(gigabytes(0, SPANISH), "0,0");
        assert_eq!(gigabytes(34_359_738_368, SPANISH), "32,0");
    }

    #[test]
    fn english_dates_put_the_month_first() {
        assert_eq!(short_date(at(2026, 12, 26, 18, 13), ENGLISH), "Sat, Dec 26");
        assert_eq!(on_date(at(2027, 1, 3, 9, 0), ENGLISH), "on January 3");
    }

    #[test]
    fn a_clock_of_twelve_hours_names_the_half_of_the_day() {
        let shown = [(0, 5), (9, 5), (12, 0), (23, 59)]
            .map(|(hour, minute)| clock(at(2026, 12, 25, hour, minute), ENGLISH));
        assert_eq!(shown, ["12:05 AM", "9:05 AM", "12:00 PM", "11:59 PM"]);
        let spanish = Locale {
            hours: Hours::Twelve,
            ..SPANISH
        };
        assert_eq!(clock(at(2026, 12, 25, 15, 54), spanish), "3:54 p. m.");
    }

    #[test]
    fn resets_in_english() {
        let now = at(2026, 12, 25, 19, 23);
        let text = |reset, left| reset_text(now, reset, left, ENGLISH);
        assert_eq!(
            text(at(2026, 12, 25, 20, 34), hours_and_minutes(1, 11)),
            "Resets at 8:34 PM, in 1 h 11 min"
        );
        assert_eq!(
            text(at(2026, 12, 26, 9, 0), Duration::from_hours(14)),
            "Resets tomorrow at 9:00 AM"
        );
        assert_eq!(
            text(at(2026, 12, 27, 0, 35), Duration::from_hours(29)),
            "Resets on Sunday at 12:35 AM"
        );
        assert_eq!(
            text(at(2027, 1, 3, 9, 0), Duration::from_hours(206)),
            "Resets on January 3 at 9:00 AM"
        );
    }

    #[test]
    fn the_age_of_a_reading_in_english() {
        let now = at(2027, 1, 7, 18, 0);
        let text = |read_at, elapsed, fresh| updated_text(now, read_at, elapsed, fresh, ENGLISH);
        let today = at(2027, 1, 7, 17, 48);
        assert_eq!(
            text(today, minutes(12), true),
            "Updated at 5:48 PM (12 min ago)"
        );
        assert_eq!(
            text(today, minutes(12), false),
            "No new data since 5:48 PM (12 min ago)"
        );
        let yesterday = at(2027, 1, 6, 17, 2);
        assert_eq!(
            text(yesterday, Duration::from_hours(24), true),
            "Updated yesterday at 5:02 PM (1 day ago)"
        );
        let older = at(2027, 1, 3, 17, 2);
        assert_eq!(
            text(older, hours_and_minutes(96, 58), false),
            "Last updated on January 3 at 5:02 PM (4 days ago)"
        );
        assert_eq!(
            last_read(now, today, Duration::from_secs(9), Some("offline"), ENGLISH),
            "offline, data from less than 1 min ago"
        );
    }

    #[test]
    fn english_sizes_use_a_point() {
        assert_eq!(gigabytes(14_818_667_315, ENGLISH), "13.8");
    }

    #[test]
    fn track_times_read_like_a_player() {
        assert_eq!(track_time(Duration::from_secs(83)), "1:23");
        assert_eq!(track_time(Duration::from_secs(7)), "0:07");
        assert_eq!(track_time(Duration::from_secs(3723)), "1:02:03");
    }
}
