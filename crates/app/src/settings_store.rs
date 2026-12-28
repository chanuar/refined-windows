use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use crate::error_log::ErrorLog;
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SaveReport {
    pub(crate) saved: bool,
    pub(crate) startup_applied: bool,
}

pub(crate) struct SettingsStore {
    sender: Option<Sender<Settings>>,
    worker: Option<JoinHandle<()>>,
}

impl SettingsStore {
    pub(crate) fn start(
        path: PathBuf,
        log: ErrorLog,
        start_with_windows: impl Fn(bool) -> io::Result<()> + Send + 'static,
        on_saved: impl Fn(SaveReport) + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, changes) = mpsc::channel::<Settings>();
        let worker = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                while let Ok(first) = changes.recv() {
                    let latest = changes.try_iter().last().unwrap_or(first);
                    let saved = latest.save(&path);
                    let started = start_with_windows(latest.start_with_windows);
                    if let Err(error) = &saved {
                        log.write("Settings", error);
                    }
                    if let Err(error) = &started {
                        log.write("Start with Windows", error);
                    }
                    on_saved(SaveReport {
                        saved: saved.is_ok(),
                        startup_applied: started.is_ok(),
                    });
                }
            })?;
        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
        })
    }

    pub(crate) fn sender(&self) -> Option<Sender<Settings>> {
        self.sender.clone()
    }
}

impl Drop for SettingsStore {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(worker) = self.worker.take() {
            let _joined = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::error_log::tests::logged;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "refined-windows-store-{name}-{}",
                std::process::id()
            ));
            std::fs::create_dir_all(&folder).expect("temp folder");
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join(Settings::FILE_NAME)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _removed = std::fs::remove_dir_all(&self.0);
        }
    }

    fn settings(start_with_windows: bool) -> Settings {
        Settings {
            start_with_windows,
            ..Settings::default()
        }
    }

    fn save_all(
        folder: &Folder,
        startup: impl Fn(bool) -> io::Result<()> + Send + 'static,
        changes: Vec<Settings>,
    ) -> Vec<SaveReport> {
        let (report, reports): (_, Receiver<SaveReport>) = mpsc::channel();
        let log = ErrorLog::in_folder(&folder.0);
        let store = SettingsStore::start(folder.file(), log, startup, move |outcome| {
            report.send(outcome).expect("the test listens");
        })
        .expect("started");
        let sender = store.sender().expect("running");
        for change in changes {
            sender.send(change).expect("the store listens");
        }
        drop(sender);
        drop(store);
        reports.iter().collect()
    }

    fn saved(path: &Path) -> Settings {
        Settings::load_or_create(path).expect("read").settings
    }

    #[test]
    fn closing_waits_until_the_last_change_is_saved() {
        let folder = Folder::new("last");
        let (applied, startups) = mpsc::channel();
        let reports = save_all(
            &folder,
            move |wanted| {
                applied.send(wanted).expect("the test listens");
                Ok(())
            },
            vec![settings(true), settings(false), settings(true)],
        );
        assert!(saved(&folder.file()).start_with_windows);
        assert_eq!(startups.iter().last(), Some(true));
        assert_eq!(
            reports.last(),
            Some(&SaveReport {
                saved: true,
                startup_applied: true
            })
        );
    }

    #[test]
    fn a_startup_that_windows_refuses_does_not_lose_the_settings() {
        let folder = Folder::new("refused");
        let reports = save_all(
            &folder,
            |_| Err(io::ErrorKind::PermissionDenied.into()),
            vec![settings(true)],
        );
        assert!(saved(&folder.file()).start_with_windows);
        let logged = logged(&folder.0);
        assert_eq!(logged.len(), 1);
        assert!(logged[0].starts_with("Start with Windows: "));
        assert_eq!(
            reports,
            [SaveReport {
                saved: true,
                startup_applied: false
            }]
        );
    }

    #[test]
    fn a_file_that_cannot_be_written_is_reported() {
        let folder = Folder::new("unwritable");
        std::fs::create_dir_all(folder.file().join("inside")).expect("temp folder");
        let reports = save_all(&folder, |_| Ok(()), vec![settings(false)]);
        assert!(logged(&folder.0)[0].starts_with("Settings: "));
        assert_eq!(
            reports,
            [SaveReport {
                saved: false,
                startup_applied: true
            }]
        );
    }
}
