use std::path::{Path, PathBuf};

use refined_windows_core::alerts::{Alert, AlertMemory, Notified, Service, WindowKind};
use refined_windows_core::usage::Level;
use serde::{Deserialize, Serialize};

use crate::format;
use crate::local_time::to_local;
use crate::toast;

pub(crate) const FILE_NAME: &str = "alerts.json";

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    service: String,
    window: String,
    resets_at: i64,
    critical: bool,
}

pub(crate) fn load(path: &Path) -> AlertMemory {
    let records: Vec<Record> = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    AlertMemory::from_records(records.iter().filter_map(from_record))
}

pub(crate) fn notify(alert: Alert, memory: &AlertMemory, path: PathBuf) {
    let (title, body) = message(alert);
    let records: Vec<Record> = memory.records().iter().map(to_record).collect();
    let _sender = std::thread::Builder::new()
        .name("usage alert".to_owned())
        .spawn(move || {
            let _shown = toast::show(&title, &body);
            if let Ok(bytes) = serde_json::to_vec(&records) {
                let _saved = std::fs::write(path, bytes);
            }
        });
}

pub(crate) fn message(alert: Alert) -> (String, String) {
    let service = match alert.service {
        Service::Codex => "Codex",
        Service::Claude => "Claude",
    };
    let window = match alert.window {
        WindowKind::Short => "Ventana corta",
        WindowKind::Weekly => "Semana",
    };
    let title = format!("{service} al {}", format::percent(alert.percent.value()));
    let body = match to_local(alert.resets_at) {
        Some(reset) => format!(
            "{window}: se reinicia el {} a las {}.",
            format::date(reset),
            format::clock(reset)
        ),
        None => format!("{window}."),
    };
    (title, body)
}

fn to_record(notified: &Notified) -> Record {
    Record {
        service: match notified.service {
            Service::Codex => "codex",
            Service::Claude => "claude",
        }
        .to_owned(),
        window: match notified.window {
            WindowKind::Short => "short",
            WindowKind::Weekly => "weekly",
        }
        .to_owned(),
        resets_at: notified.resets_at.unix_seconds(),
        critical: notified.level == Level::Critical,
    }
}

fn from_record(record: &Record) -> Option<Notified> {
    Some(Notified {
        service: match record.service.as_str() {
            "codex" => Service::Codex,
            "claude" => Service::Claude,
            _ => return None,
        },
        window: match record.window.as_str() {
            "short" => WindowKind::Short,
            "weekly" => WindowKind::Weekly,
            _ => return None,
        },
        resets_at: refined_windows_core::time::Timestamp::from_unix_seconds(record.resets_at),
        level: if record.critical {
            Level::Critical
        } else {
            Level::Warning
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use refined_windows_core::time::Timestamp;
    use refined_windows_core::usage::Percent;

    #[test]
    fn records_survive_a_round_trip() {
        let notified = Notified {
            service: Service::Claude,
            window: WindowKind::Weekly,
            resets_at: Timestamp::from_unix_seconds(1_900_000_000),
            level: Level::Critical,
        };
        assert_eq!(from_record(&to_record(&notified)), Some(notified));
    }

    #[test]
    fn unknown_records_are_dropped() {
        let record = Record {
            service: "other".to_owned(),
            window: "short".to_owned(),
            resets_at: 0,
            critical: false,
        };
        assert_eq!(from_record(&record), None);
    }

    #[test]
    fn the_title_names_the_service_and_the_percent() {
        let alert = Alert {
            service: Service::Codex,
            window: WindowKind::Short,
            level: Level::Warning,
            percent: Percent::new(83.4).expect("valid"),
            resets_at: Timestamp::from_unix_seconds(1_900_000_000),
        };
        let (title, body) = message(alert);
        assert_eq!(title, "Codex al 83%");
        assert!(body.starts_with("Ventana corta: se reinicia el "));
    }
}
