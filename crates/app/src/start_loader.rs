use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use refined_windows_core::media::Artwork;
use refined_windows_shell::start_com_thread;
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

use crate::app_icons;
use crate::app_search::sort_by_name;
use crate::error_log::{ErrorLog, Incidents};
use crate::file_search;
use crate::installed_apps::{self, InstalledApp};
use crate::open_windows::AppSource;
use crate::recent_files::{RecentFile, RecentFiles};
use crate::start_pins;

const LOG_NAME: &str = "Start menu";
const SEARCH_LOG_NAME: &str = "File search";
pub(crate) const MOST_RECENT: usize = 6;
pub(crate) const MOST_FILES: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum IconKey {
    App(String),
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartRequest {
    Apps,
    ImportPins,
    Recent,
    ForgetRecent,
    Icons(Vec<(IconKey, AppSource)>),
}

pub(crate) enum StartLoaded {
    Apps(Vec<InstalledApp>),
    ImportedPins(Vec<String>),
    Recent(Vec<RecentFile>),
    Files(String, Vec<PathBuf>),
    Icons(Vec<(IconKey, Option<Artwork>)>),
}

/// A search has its own thread, so it never waits for the list of apps or for the icons.
pub(crate) struct StartLoader {
    requests: Sender<StartRequest>,
    searches: Sender<String>,
    loaded: Receiver<StartLoaded>,
}

impl StartLoader {
    pub(crate) fn start(
        log: &ErrorLog,
        on_loaded: impl Fn() + Clone + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let (searches, texts) = mpsc::channel();
        let (outbox, loaded) = mpsc::channel();
        let answers = Answers { outbox, on_loaded };
        let found = answers.clone();
        let mut load_incidents = Incidents::new(log.clone());
        let mut search_incidents = Incidents::new(log.clone());
        start_com_thread("start-loader", COINIT_APARTMENTTHREADED, move || {
            load_all(&inbox, &answers, &mut load_incidents);
        })
        .ok()?;
        start_com_thread("start-search", COINIT_APARTMENTTHREADED, move || {
            search_all(&texts, &found, &mut search_incidents);
        })
        .ok()?;
        Some(Self {
            requests,
            searches,
            loaded,
        })
    }

    pub(crate) fn request(&self, request: StartRequest) {
        let _sent = self.requests.send(request);
    }

    pub(crate) fn search(&self, text: String) {
        let _sent = self.searches.send(text);
    }

    pub(crate) fn take_loaded(&self) -> Vec<StartLoaded> {
        self.loaded.try_iter().collect()
    }
}

#[derive(Clone)]
struct Answers<F> {
    outbox: Sender<StartLoaded>,
    on_loaded: F,
}

impl<F: Fn()> Answers<F> {
    /// Whether anybody still wants answers.
    fn give(&self, loaded: StartLoaded) -> bool {
        let sent = self.outbox.send(loaded).is_ok();
        if sent {
            (self.on_loaded)();
        }
        sent
    }
}

fn load_all(
    inbox: &Receiver<StartRequest>,
    answers: &Answers<impl Fn()>,
    incidents: &mut Incidents,
) {
    let mut recent = RecentFiles::default();
    while let Ok(request) = inbox.recv() {
        let needs_apps = matches!(request, StartRequest::Apps | StartRequest::ImportPins);
        let loaded = load(request, &mut recent);
        if needs_apps && loaded.is_none() {
            incidents.failed(LOG_NAME, "the apps of Windows could not be read");
        }
        if loaded.is_some_and(|loaded| !answers.give(loaded)) {
            return;
        }
    }
}

/// Only the last text the user wrote is worth looking for.
fn search_all(texts: &Receiver<String>, answers: &Answers<impl Fn()>, incidents: &mut Incidents) {
    while let Ok(first) = texts.recv() {
        let text = texts.try_iter().last().unwrap_or(first);
        let files = match file_search::find(&text, MOST_FILES) {
            Ok(files) => {
                incidents.worked(SEARCH_LOG_NAME);
                files
            }
            Err(error) => {
                incidents.failed(SEARCH_LOG_NAME, error.code());
                Vec::new()
            }
        };
        if !answers.give(StartLoaded::Files(text, files)) {
            return;
        }
    }
}

fn load(request: StartRequest, recent: &mut RecentFiles) -> Option<StartLoaded> {
    match request {
        StartRequest::Apps => {
            let mut apps = installed_apps::list()?;
            sort_by_name(&mut apps);
            Some(StartLoaded::Apps(apps))
        }
        StartRequest::ImportPins => {
            start_pins::import(&installed_apps::list()?).map(StartLoaded::ImportedPins)
        }
        StartRequest::Recent => Some(StartLoaded::Recent(recent.newest(MOST_RECENT))),
        StartRequest::ForgetRecent => {
            *recent = RecentFiles::default();
            None
        }
        StartRequest::Icons(wanted) => Some(StartLoaded::Icons(
            wanted
                .into_iter()
                .map(|(key, source)| {
                    let icon = match &key {
                        IconKey::App(_) => app_icons::load(&source),
                        IconKey::File(path) => app_icons::load_file(path),
                    };
                    (key, icon)
                })
                .collect(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_of_the_waiting_searches_is_answered() {
        let (searches, texts) = mpsc::channel();
        let (outbox, loaded) = mpsc::channel();
        for text in ["'", "\"", "''"] {
            searches.send(text.to_owned()).expect("sent");
        }
        drop(searches);
        let answers = Answers {
            outbox,
            on_loaded: || {},
        };
        search_all(&texts, &answers, &mut Incidents::default());
        drop(answers);
        let answered: Vec<String> = loaded
            .iter()
            .filter_map(|loaded| match loaded {
                StartLoaded::Files(text, _) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(answered, ["''"]);
    }
}

#[cfg(test)]
mod on_this_computer {
    use super::*;
    use std::time::Instant;
    use windows::Win32::System::Com::CoInitializeEx;

    #[test]
    #[ignore = "reads the apps and the files of this computer"]
    fn the_start_menu_finds_what_is_installed() {
        // SAFETY: COM is initialized once for this thread, which ends with the test.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .expect("COM");
        let timed = |name: &str, count: usize, started: Instant| {
            println!("{name}: {count} in {} ms", started.elapsed().as_millis());
        };
        let started = Instant::now();
        let apps = installed_apps::list().expect("apps");
        timed("apps", apps.len(), started);
        let started = Instant::now();
        let pins = start_pins::import(&apps).expect("pins");
        timed("pins", pins.len(), started);
        let mut recent = RecentFiles::default();
        for round in ["recent", "recent again"] {
            let started = Instant::now();
            timed(round, recent.newest(MOST_RECENT).len(), started);
        }
        for text in ["readme", "a", "main rs", "it's\"; x"] {
            let started = Instant::now();
            let files = file_search::find(text, MOST_FILES).expect("answer");
            timed(text, files.len(), started);
        }
        let started = Instant::now();
        let icons = apps
            .iter()
            .filter(|app| app_icons::load(&app.icon_source()).is_some())
            .count();
        timed("icons", icons, started);
        assert!(apps.len() > 20 && icons * 10 > apps.len() * 9);
    }
}
