use std::io::{self, Read, Write};
use std::process::ExitCode;

use refined_windows_core::freshness::Reading;
use refined_windows_core::time::{Clock, SystemClock};
use refined_windows_core::usage::{UsageLimits, UsageWindow};
use refined_windows_sources::claude;

use crate::paths;

const MAX_INPUT_BYTES: u64 = 1024 * 1024;

pub(crate) fn run() -> ExitCode {
    if let Some(limits) = read_limits(io::stdin().lock()) {
        save(limits);
        let _ = write_line(&mut io::stdout().lock(), &status_text(&limits));
    }
    ExitCode::SUCCESS
}

fn read_limits(input: impl Read) -> Option<UsageLimits> {
    let bytes = read_capped(input)?;
    let limits = claude::parse_status_line(&bytes).ok()?;
    (!limits.is_empty()).then_some(limits)
}

fn read_capped(input: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    u64::try_from(bytes.len())
        .is_ok_and(|length| length <= MAX_INPUT_BYTES)
        .then_some(bytes)
}

fn save(limits: UsageLimits) {
    let Ok(folder) = paths::data_folder() else {
        return;
    };
    let reading = Reading::new(limits, SystemClock.now());
    let _ = claude::write_record(&folder.join(claude::RECORD_FILE_NAME), &reading);
}

fn write_line(output: &mut impl Write, text: &str) -> io::Result<()> {
    writeln!(output, "{text}")?;
    output.flush()
}

fn status_text(limits: &UsageLimits) -> String {
    [("5h", limits.short), ("7d", limits.weekly)]
        .into_iter()
        .filter_map(|(label, window)| window.map(|window| window_text(label, &window)))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn window_text(label: &str, window: &UsageWindow) -> String {
    format!("{label} {:.0}%", window.used.value().round())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use refined_windows_core::time::Timestamp;
    use refined_windows_core::usage::Percent;

    use super::*;

    fn window(used: f64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_hours(5),
            resets_at: Timestamp::from_unix_seconds(1_900_003_600),
        }
    }

    #[test]
    fn both_windows_are_shown_short_first() {
        let limits = UsageLimits {
            short: Some(window(23.0)),
            weekly: Some(window(41.0)),
        };
        assert_eq!(status_text(&limits), "5h 23% · 7d 41%");
    }

    #[test]
    fn only_the_windows_present_are_shown() {
        let only_weekly = UsageLimits {
            short: None,
            weekly: Some(window(8.0)),
        };
        assert_eq!(status_text(&only_weekly), "7d 8%");
        let only_short = UsageLimits {
            short: Some(window(64.0)),
            weekly: None,
        };
        assert_eq!(status_text(&only_short), "5h 64%");
    }

    #[test]
    fn percentages_round_to_the_nearest_whole_number() {
        let limits = UsageLimits {
            short: Some(window(23.5)),
            weekly: Some(window(41.2)),
        };
        assert_eq!(status_text(&limits), "5h 24% · 7d 41%");
    }

    #[test]
    fn input_with_limits_is_read() {
        let json = br#"{"model":{"display_name":"Fixture"},"rate_limits":{"seven_day":{"used_percentage":12,"resets_at":1900500000}}}"#;
        let limits = read_limits(&json[..]).expect("limits");
        assert_eq!(limits.short, None);
        assert_eq!(limits.weekly.map(|window| window.used.value()), Some(12.0));
    }

    #[test]
    fn input_without_limits_reads_as_none() {
        assert_eq!(
            read_limits(&br#"{"session_id":"session-fixture"}"#[..]),
            None
        );
        assert_eq!(read_limits(&br#"{"rate_limits":{}}"#[..]), None);
    }

    #[test]
    fn input_that_is_not_json_reads_as_none() {
        assert_eq!(read_limits(&b"not json"[..]), None);
        assert_eq!(read_limits(&b""[..]), None);
    }

    #[test]
    fn input_up_to_the_cap_is_accepted() {
        let input = vec![b' '; usize::try_from(MAX_INPUT_BYTES).expect("small cap")];
        assert_eq!(
            read_capped(&input[..]).map(|bytes| bytes.len()),
            Some(input.len())
        );
    }

    #[test]
    fn input_over_the_cap_is_rejected() {
        let input = vec![b' '; usize::try_from(MAX_INPUT_BYTES + 1).expect("small cap")];
        assert_eq!(read_capped(&input[..]), None);
    }

    #[test]
    fn the_line_ends_with_a_newline() {
        let mut output = Vec::new();
        write_line(&mut output, "5h 1%").expect("write to memory");
        assert_eq!(output, "5h 1%\n".as_bytes());
    }
}
