use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use crate::autostart;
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
        on_saved: impl Fn(SaveReport) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, changes) = mpsc::channel::<Settings>();
        let worker = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                while let Ok(first) = changes.recv() {
                    let latest = changes.try_iter().last().unwrap_or(first);
                    on_saved(SaveReport {
                        saved: latest.save(&path).is_ok(),
                        startup_applied: autostart::apply(latest.start_with_windows).is_ok(),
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
