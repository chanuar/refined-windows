use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use refined_windows_core::alerts::{Alert, AlertMemory, Notified, Service, WindowKind};
use refined_windows_core::time::{Clock, SystemClock, Timestamp};
use refined_windows_core::usage::Level;
use serde::{Deserialize, Serialize};

use crate::card_scenes::{CardContent, UsageAlert};
use crate::durable_file;
use crate::format;
use crate::language::Locale;
use crate::local_time::to_local;
use crate::toast::{self, Popup};

pub(crate) const FILE_NAME: &str = "alerts.json";
const RETRY_AFTER: Duration = Duration::from_secs(30);
const MAX_ATTEMPTS: u32 = 5;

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
    content: CardContent,
    alert: Option<Notified>,
}

impl Notice {
    fn is_replaced_by(&self, newer: &Self) -> bool {
        let window = |alert: Notified| (alert.service, alert.window);
        self.alert.is_some() && self.alert.map(window) == newer.alert.map(window)
    }

    fn is_over(&self, now: Timestamp) -> bool {
        self.alert.is_some_and(|alert| alert.resets_at <= now)
    }
}

struct Unshown {
    notice: Notice,
    attempts: u32,
}

pub(crate) struct AlertSender {
    notices: Sender<Notice>,
    cards: Receiver<CardContent>,
}

impl AlertSender {
    pub(crate) fn start(path: PathBuf, on_card: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (notices, inbox) = mpsc::channel();
        let (outbox, cards) = mpsc::channel();
        std::thread::Builder::new()
            .name("usage alerts".to_owned())
            .spawn(move || {
                deliver(&inbox, &path, RETRY_AFTER, |content| {
                    if toast::popups_are_welcome() && outbox.send(content.clone()).is_ok() {
                        on_card();
                        let _in_history = show_toast(&path, content, Popup::OnlyInHistory);
                        true
                    } else {
                        show_toast(&path, content, Popup::Shown).is_ok()
                    }
                });
            })?;
        Ok(Self { notices, cards })
    }

    pub(crate) fn notify(&self, alert: Alert, window_label: &str, now: Timestamp, locale: Locale) {
        let _sent = self.notices.send(Notice {
            content: CardContent::Usage(message(alert, window_label, now, locale)),
            alert: Some(alert.notified()),
        });
    }

    pub(crate) fn tell(&self, title: String, body: String) {
        let _sent = self.notices.send(Notice {
            content: CardContent::Message { title, body },
            alert: None,
        });
    }

    pub(crate) fn take_cards(&self) -> Vec<CardContent> {
        self.cards.try_iter().collect()
    }
}

fn show_toast(alerts: &Path, content: &CardContent, popup: Popup) -> windows::core::Result<()> {
    match content {
        CardContent::Usage(alert) => match alerts.parent() {
            Some(folder) => toast::show_usage(folder, alert, popup),
            None => Ok(()),
        },
        CardContent::Message { title, body } => toast::show_message(title, body, popup),
    }
}

fn deliver(
    notices: &Receiver<Notice>,
    path: &Path,
    retry_after: Duration,
    show: impl Fn(&CardContent) -> bool,
) {
    let mut shown = load(path);
    let mut tell = |notice: &Notice| {
        let is_shown = show(&notice.content);
        if is_shown && let Some(alert) = notice.alert {
            shown.remember(alert);
            let _saved = save(path, &shown);
        }
        is_shown
    };
    let mut unshown: Vec<Unshown> = Vec::new();
    loop {
        let received = if unshown.is_empty() {
            notices.recv().map_err(RecvTimeoutError::from)
        } else {
            notices.recv_timeout(retry_after)
        };
        match received {
            Ok(notice) => {
                unshown.retain(|older| !older.notice.is_replaced_by(&notice));
                if !tell(&notice) {
                    unshown.push(Unshown {
                        notice,
                        attempts: 1,
                    });
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = SystemClock.now();
                unshown.retain_mut(|Unshown { notice, attempts }| {
                    *attempts += 1;
                    !notice.is_over(now) && !tell(notice) && *attempts < MAX_ATTEMPTS
                });
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn save(path: &Path, shown: &AlertMemory) -> io::Result<()> {
    let records: Vec<Record> = shown.records().iter().map(to_record).collect();
    durable_file::replace(path, &serde_json::to_vec(&records)?)
}

pub(crate) fn message(
    alert: Alert,
    window_label: &str,
    now: Timestamp,
    locale: Locale,
) -> UsageAlert {
    let service = match alert.service {
        Service::Codex => "Codex",
        Service::Claude => "Claude",
    };
    let percent = format::percent(alert.percent.value());
    let reset = match (to_local(now), to_local(alert.resets_at)) {
        (Some(local_now), Some(reset)) => {
            format::reset_text(local_now, reset, alert.resets_at.elapsed_since(now), locale)
        }
        _ => String::new(),
    };
    UsageAlert {
        service: alert.service,
        title: format!("{service} {} {percent}", locale.pick("al", "at")),
        window_label: window_label.to_owned(),
        fraction: alert.percent.value() / 100.0,
        used: format!("{percent} {}", locale.pick("usado", "used")),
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
    use crate::language::tests::SPANISH;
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
        let folder = temp_folder("kept");
        let path = folder.join(FILE_NAME);
        let (sender, notices) = mpsc::channel();
        let (_outbox, cards) = mpsc::channel();
        let alert_sender = AlertSender {
            notices: sender,
            cards,
        };
        let now = Timestamp::from_unix_seconds(1_900_000_000);
        let mut kept = Vec::new();
        for service in [Service::Codex, Service::Claude] {
            let alert = Alert {
                service,
                window: WindowKind::Short,
                level: Level::Warning,
                percent: Percent::new(83.0).expect("valid"),
                resets_at: now,
            };
            kept.push(alert.notified());
            alert_sender.notify(alert, "Ventana de 5 horas", now, SPANISH);
        }
        drop(alert_sender);
        let shown = std::cell::Cell::new(0);
        deliver(&notices, &path, RETRY_AFTER, |_| {
            shown.set(shown.get() + 1);
            true
        });
        let saved = load(&path);
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(shown.get(), 2);
        assert_eq!(saved.records(), kept);
    }

    fn temp_folder(name: &str) -> PathBuf {
        let name = format!("refined-windows-alerts-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("temp folder");
        folder
    }

    fn about(service: Service, level: Level, resets_in: Duration) -> Notice {
        Notice {
            content: CardContent::Message {
                title: format!("{service:?} {level:?}"),
                body: String::new(),
            },
            alert: Some(Notified {
                service,
                window: WindowKind::Short,
                resets_at: SystemClock.now().plus(resets_in),
                level,
            }),
        }
    }

    /// The titles shown, when none can be at first, and what is kept on disk.
    fn delivered(name: &str, notices: Vec<Notice>, failures: usize) -> (Vec<String>, AlertMemory) {
        let folder = temp_folder(name);
        let path = folder.join(FILE_NAME);
        let (sender, inbox) = mpsc::channel();
        for notice in notices {
            sender.send(notice).expect("open");
        }
        let sender = std::cell::Cell::new(Some(sender));
        let attempts = std::cell::Cell::new(0);
        let titles = std::cell::RefCell::new(Vec::new());
        deliver(&inbox, &path, Duration::from_millis(1), |content| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == MAX_ATTEMPTS as usize {
                drop(sender.take());
            }
            let CardContent::Message { title, .. } = content else {
                return false;
            };
            let is_shown = attempts.get() > failures;
            if is_shown {
                titles.borrow_mut().push(title.clone());
                drop(sender.take());
            }
            is_shown
        });
        let saved = load(&path);
        std::fs::remove_dir_all(&folder).expect("cleanup");
        (titles.into_inner(), saved)
    }

    const HOUR: Duration = Duration::from_hours(1);

    #[test]
    fn an_alert_that_was_never_shown_is_told_again_after_a_restart() {
        let alert = || vec![about(Service::Claude, Level::Critical, HOUR)];
        let (titles, saved) = delivered("never", alert(), usize::MAX);
        assert_eq!(titles, Vec::<String>::new());
        assert_eq!(saved, AlertMemory::default());

        let (titles, saved) = delivered("later", alert(), 2);
        assert_eq!(titles, ["Claude Critical"]);
        assert_eq!(saved.records().len(), 1);
    }

    #[test]
    fn a_retry_ends_when_a_newer_alert_of_its_window_comes() {
        let alerts = vec![
            about(Service::Claude, Level::Warning, HOUR),
            about(Service::Claude, Level::Critical, HOUR),
        ];
        let (titles, saved) = delivered("replaced", alerts, 1);
        assert_eq!(titles, ["Claude Critical"]);
        assert_eq!(saved.records()[0].level, Level::Critical);
    }

    #[test]
    fn an_alert_is_not_tried_again_once_its_window_is_over() {
        let now = SystemClock.now();
        let alert = about(Service::Codex, Level::Warning, HOUR);
        assert!(!alert.is_over(now));
        assert!(alert.is_over(now.plus(HOUR + HOUR)));
    }

    fn attempts_until_shown_on(successful_attempt: u32) -> u32 {
        let (sender, notices) = mpsc::channel();
        let message = Notice {
            content: CardContent::Message {
                title: "Aviso".to_owned(),
                body: String::new(),
            },
            alert: None,
        };
        sender.send(message).expect("open");
        let sender = std::cell::Cell::new(Some(sender));
        let attempts = std::cell::Cell::new(0);
        deliver(&notices, Path::new(""), Duration::from_millis(1), |_| {
            attempts.set(attempts.get() + 1);
            let shown = attempts.get() == successful_attempt;
            if shown || attempts.get() == MAX_ATTEMPTS {
                drop(sender.take());
            }
            shown
        });
        attempts.get()
    }

    #[test]
    fn an_alert_that_could_not_be_shown_is_tried_again() {
        assert_eq!(attempts_until_shown_on(1), 1);
        assert_eq!(attempts_until_shown_on(3), 3);
    }

    #[test]
    fn an_alert_that_never_shows_is_given_up() {
        assert_eq!(attempts_until_shown_on(u32::MAX), MAX_ATTEMPTS);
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
        let toast = message(alert, "Ventana de 5 horas", now, SPANISH);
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
    use crate::language::tests::SPANISH;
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
                resets_at: now.plus(Duration::from_mins(minutes_left)),
            };
            toast::show_usage(&folder, &message(alert, label, now, SPANISH), Popup::Shown)
                .expect("toast shown");
        }
    }
}
