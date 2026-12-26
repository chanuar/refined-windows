use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use refined_windows_core::alerts::{Alert, AlertMemory, Notified, Service, WindowKind};
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::Level;
use serde::{Deserialize, Serialize};

use crate::format;
use crate::local_time::to_local;
use crate::toast::{self, UsageToast};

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

struct Notice {
    toast: UsageToast,
    records: Vec<Record>,
}

pub(crate) struct AlertSender(Sender<Notice>);

impl AlertSender {
    pub(crate) fn start(path: PathBuf) -> io::Result<Self> {
        let (sender, notices) = mpsc::channel();
        std::thread::Builder::new()
            .name("usage alerts".to_owned())
            .spawn(move || {
                deliver(&notices, &path, |toast| {
                    if let Some(folder) = path.parent() {
                        let _shown = toast::show_usage(folder, toast);
                    }
                });
            })?;
        Ok(Self(sender))
    }

    pub(crate) fn notify(
        &self,
        alert: Alert,
        window_label: &str,
        now: Timestamp,
        memory: &AlertMemory,
    ) {
        let _sent = self.0.send(Notice {
            toast: message(alert, window_label, now),
            records: memory.records().iter().map(to_record).collect(),
        });
    }
}

fn deliver(notices: &Receiver<Notice>, path: &Path, show: impl Fn(&UsageToast)) {
    while let Ok(notice) = notices.recv() {
        let _saved = save(path, &notice.records);
        show(&notice.toast);
    }
}

fn save(path: &Path, records: &[Record]) -> io::Result<()> {
    let draft = path.with_extension("json.new");
    std::fs::write(&draft, serde_json::to_vec(records)?)?;
    std::fs::rename(&draft, path)
}

pub(crate) fn message(alert: Alert, window_label: &str, now: Timestamp) -> UsageToast {
    let service = match alert.service {
        Service::Codex => "Codex",
        Service::Claude => "Claude",
    };
    let percent = format::percent(alert.percent.value());
    let reset = match (to_local(now), to_local(alert.resets_at)) {
        (Some(local_now), Some(reset)) => {
            format::reset_text(local_now, reset, alert.resets_at.elapsed_since(now))
        }
        _ => String::new(),
    };
    UsageToast {
        title: format!("{service} al {percent}"),
        window_label: window_label.to_owned(),
        fraction: alert.percent.value() / 100.0,
        used: format!("{percent} usado"),
        reset,
        critical: alert.level == Level::Critical,
    }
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
        resets_at: Timestamp::from_unix_seconds(record.resets_at),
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
    fn the_last_alert_is_the_one_kept_on_disk() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-alerts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(FILE_NAME);
        let (sender, notices) = mpsc::channel();
        let alert_sender = AlertSender(sender);
        let now = Timestamp::from_unix_seconds(1_900_000_000);
        let mut kept = Vec::new();
        for service in [Service::Codex, Service::Claude] {
            kept.push(Notified {
                service,
                window: WindowKind::Short,
                resets_at: now,
                level: Level::Warning,
            });
            let alert = Alert {
                service,
                window: WindowKind::Short,
                level: Level::Warning,
                percent: Percent::new(83.0).expect("valid"),
                resets_at: now,
            };
            let memory = AlertMemory::from_records(kept.iter().copied());
            alert_sender.notify(alert, "Ventana de 5 horas", now, &memory);
        }
        drop(alert_sender);
        let shown = std::cell::Cell::new(0);
        deliver(&notices, &path, |_| shown.set(shown.get() + 1));
        let saved = load(&path);
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(shown.get(), 2);
        assert_eq!(saved.records(), kept);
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
        let now = Timestamp::from_unix_seconds(1_900_000_000 - 2 * 3600 - 600);
        let toast = message(alert, "Ventana de 5 horas", now);
        assert_eq!(toast.title, "Codex al 83%");
        assert_eq!(toast.window_label, "Ventana de 5 horas");
        assert_eq!(toast.used, "83% usado");
        assert!((toast.fraction - 0.834).abs() < 1e-9);
        assert!(!toast.critical);
        assert!(
            toast.reset.ends_with("dentro de 2 h 10 min"),
            "{}",
            toast.reset
        );
    }
}

#[cfg(test)]
mod desktop {
    use super::*;
    use refined_windows_core::time::{Clock, SystemClock};
    use refined_windows_core::usage::Percent;

    #[test]
    #[ignore = "shows real usage alerts on the desktop"]
    fn shows_sample_usage_alerts() {
        let folder = std::env::temp_dir().join("refined-windows-toast-sample");
        std::fs::create_dir_all(&folder).expect("sample folder");
        let now = SystemClock.now();
        let alerts = [
            (Level::Warning, 83.0, "Ventana de 5 horas", 130),
            (Level::Critical, 94.0, "Semana", 3 * 24 * 60),
        ];
        for (level, percent, label, minutes_left) in alerts {
            let alert = Alert {
                service: Service::Codex,
                window: WindowKind::Short,
                level,
                percent: Percent::new(percent).expect("valid"),
                resets_at: now.plus(std::time::Duration::from_mins(minutes_left)),
            };
            toast::show_usage(&folder, &message(alert, label, now)).expect("toast shown");
        }
    }
}
