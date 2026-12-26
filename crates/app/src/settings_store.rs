use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use crate::autostart;
use crate::settings::Settings;

pub(crate) struct SettingsStore {
    sender: Option<Sender<Settings>>,
    worker: Option<JoinHandle<()>>,
}

impl SettingsStore {
    pub(crate) fn start(path: PathBuf) -> std::io::Result<Self> {
        let (sender, changes) = mpsc::channel::<Settings>();
        let worker = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                while let Ok(first) = changes.recv() {
                    let latest = changes.try_iter().last().unwrap_or(first);
                    let _saved = latest.save(&path);
                    let _applied = autostart::apply(latest.start_with_windows);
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
