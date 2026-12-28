use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use refined_windows_core::freshness::Reading;
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow};
use serde::{Deserialize, Serialize};

use super::{ClaudeError, SHORT_WINDOW, WEEKLY_WINDOW};

pub const RECORD_FILE_NAME: &str = "claude-limits.json";
pub(super) const RECORD_VERSION: u32 = 1;

pub(super) fn encode_record(reading: &Reading<UsageLimits>) -> Result<Vec<u8>, ClaudeError> {
    let record = StoredRecord {
        version: RECORD_VERSION,
        read_at: reading.read_at.unix_seconds(),
        five_hour: reading.value.short.map(StoredWindow::from),
        seven_day: reading.value.weekly.map(StoredWindow::from),
    };
    let mut bytes = serde_json::to_vec_pretty(&record)
        .map_err(|error| ClaudeError::WriteRecord(error.into()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn decode_record(bytes: &[u8]) -> Option<Reading<UsageLimits>> {
    let record: StoredRecord = serde_json::from_slice(bytes).ok()?;
    if record.version != RECORD_VERSION {
        return None;
    }
    let limits = UsageLimits {
        short: StoredWindow::restore(record.five_hour, SHORT_WINDOW).ok()?,
        weekly: StoredWindow::restore(record.seven_day, WEEKLY_WINDOW).ok()?,
    };
    Some(Reading::new(
        limits,
        Timestamp::from_unix_seconds(record.read_at),
    ))
}

pub fn write_record(path: &Path, reading: &Reading<UsageLimits>) -> Result<(), ClaudeError> {
    let bytes = encode_record(reading)?;
    let temporary = temporary_path(path);
    let written = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written.map_err(ClaudeError::WriteRecord)
}

pub fn read_record(path: &Path) -> Option<Reading<UsageLimits>> {
    decode_record(&fs::read(path).ok()?)
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

#[derive(Serialize, Deserialize)]
struct StoredRecord {
    version: u32,
    read_at: i64,
    five_hour: Option<StoredWindow>,
    seven_day: Option<StoredWindow>,
}

#[derive(Serialize, Deserialize)]
struct StoredWindow {
    used_percentage: f64,
    resets_at: Option<i64>,
}

struct InvalidStoredWindow;

impl From<UsageWindow> for StoredWindow {
    fn from(window: UsageWindow) -> Self {
        Self {
            used_percentage: window.used.value(),
            resets_at: window.resets_at.map(Timestamp::unix_seconds),
        }
    }
}

impl StoredWindow {
    fn restore(
        stored: Option<Self>,
        length: Duration,
    ) -> Result<Option<UsageWindow>, InvalidStoredWindow> {
        stored
            .map(|window| window.into_usage_window(length))
            .transpose()
    }

    fn into_usage_window(self, length: Duration) -> Result<UsageWindow, InvalidStoredWindow> {
        Ok(UsageWindow {
            used: Percent::new(self.used_percentage).ok_or(InvalidStoredWindow)?,
            length,
            resets_at: self.resets_at.map(Timestamp::from_unix_seconds),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ_AT: i64 = 1_900_000_000;

    fn window(used: f64, length: Duration, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length,
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    fn full_reading() -> Reading<UsageLimits> {
        Reading::new(
            UsageLimits {
                short: Some(window(23.5, SHORT_WINDOW, 1_900_003_600)),
                weekly: Some(window(41.2, WEEKLY_WINDOW, 1_900_500_000)),
            },
            Timestamp::from_unix_seconds(READ_AT),
        )
    }

    fn test_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "refined-windows-claude-{name}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&folder).expect("create test folder");
        folder
    }

    #[test]
    fn a_record_survives_encoding_and_decoding() {
        let reading = full_reading();
        assert_eq!(
            decode_record(&encode_record(&reading).expect("encodable")),
            Some(reading)
        );
    }

    #[test]
    fn a_record_with_one_window_keeps_the_other_absent() {
        let reading = Reading::new(
            UsageLimits {
                short: None,
                weekly: Some(window(7.0, WEEKLY_WINDOW, 1_900_500_000)),
            },
            Timestamp::from_unix_seconds(READ_AT),
        );
        assert_eq!(
            decode_record(&encode_record(&reading).expect("encodable")),
            Some(reading)
        );
    }

    #[test]
    fn the_encoded_record_uses_the_documented_format() {
        let encoded: serde_json::Value =
            serde_json::from_slice(&encode_record(&full_reading()).expect("encodable"))
                .expect("valid json");
        let expected: serde_json::Value = serde_json::from_str(
            r#"{
                "version": 1,
                "read_at": 1900000000,
                "five_hour": { "used_percentage": 23.5, "resets_at": 1900003600 },
                "seven_day": { "used_percentage": 41.2, "resets_at": 1900500000 }
            }"#,
        )
        .expect("valid json");
        assert_eq!(encoded, expected);
    }

    #[test]
    fn a_record_with_another_version_is_ignored() {
        let json = br#"{"version":2,"read_at":1900000000,"five_hour":null,"seven_day":null}"#;
        assert_eq!(decode_record(json), None);
    }

    #[test]
    fn a_record_without_version_is_ignored() {
        let json = br#"{"read_at":1900000000,"five_hour":null,"seven_day":null}"#;
        assert_eq!(decode_record(json), None);
    }

    #[test]
    fn a_corrupt_record_is_ignored() {
        assert_eq!(decode_record(b""), None);
        assert_eq!(decode_record(b"{\"version\":1,\"read_at\":19"), None);
        assert_eq!(decode_record(&[0xff, 0xfe, 0x00]), None);
        assert_eq!(
            decode_record(br#"{"version":1,"read_at":"soon","five_hour":null,"seven_day":null}"#),
            None
        );
    }

    #[test]
    fn writing_then_reading_returns_the_same_reading() {
        let folder = test_folder("roundtrip");
        let path = folder.join(RECORD_FILE_NAME);
        write_record(&path, &full_reading()).expect("write record");
        assert_eq!(read_record(&path), Some(full_reading()));
        fs::remove_dir_all(&folder).expect("remove test folder");
    }

    #[test]
    fn writing_replaces_the_previous_record_and_leaves_no_temporary_file() {
        let folder = test_folder("replace");
        let path = folder.join(RECORD_FILE_NAME);
        fs::write(&path, b"old and corrupt").expect("seed old record");

        write_record(&path, &full_reading()).expect("write record");

        assert_eq!(read_record(&path), Some(full_reading()));
        let leftovers: Vec<_> = fs::read_dir(&folder)
            .expect("list folder")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| name != RECORD_FILE_NAME)
            .collect();
        assert!(leftovers.is_empty(), "unexpected files: {leftovers:?}");
        fs::remove_dir_all(&folder).expect("remove test folder");
    }

    #[test]
    fn writing_into_a_missing_folder_fails_without_panicking() {
        let folder = test_folder("missing");
        let path = folder.join("does-not-exist").join(RECORD_FILE_NAME);
        let error = write_record(&path, &full_reading()).expect_err("missing folder");
        assert!(matches!(error, ClaudeError::WriteRecord(_)));
        fs::remove_dir_all(&folder).expect("remove test folder");
    }

    #[test]
    fn reading_a_missing_file_returns_none() {
        let folder = test_folder("absent");
        assert_eq!(read_record(&folder.join(RECORD_FILE_NAME)), None);
        fs::remove_dir_all(&folder).expect("remove test folder");
    }
}
