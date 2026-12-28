use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use refined_windows_core::media::Artwork;
use refined_windows_core::slider::{Level, stepped};
use refined_windows_core::sound::SoundCommand;
use refined_windows_shell::start_com_thread;
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

use crate::audio::{
    AudioDevices, Change, Device, MainVolume, OnSoundChange, OutputKind, Session, Volume,
};
use crate::default_output;
use crate::error_log::Incidents;
use crate::open_windows::{AppSource, window_process};
use crate::own_process;
use crate::taskbar_dock::SOUND_SETTINGS;
use crate::{app_icons, app_names};

const LOG_NAME: &str = "Sound";
const APPS_EVERY: Duration = Duration::from_secs(1);
const OPEN_AGAIN_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SoundReading {
    pub(crate) main: Option<Volume>,
    pub(crate) outputs: Vec<Output>,
    pub(crate) apps: Vec<AppVolume>,
    /// The apps are only read once the panel has been opened.
    pub(crate) apps_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Output {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: OutputKind,
    pub(crate) in_use: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AppVolume {
    pub(crate) key: String,
    pub(crate) program: String,
    pub(crate) name: String,
    /// Only when it is not the output in use.
    pub(crate) other_output: Option<String>,
    pub(crate) icon: Option<Artwork>,
    pub(crate) volume: Volume,
    pub(crate) is_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    SetLevel(Level, u8),
    SetMuted(bool),
    UseOutput(String),
    WatchApps(bool),
    Changed(Change),
    Stop,
}

struct Numbered {
    number: u64,
    request: Request,
}

#[derive(Default)]
struct Published {
    /// The last request that the reading already includes.
    applied: u64,
    reading: Arc<SoundReading>,
}

type Shared = Arc<Mutex<Published>>;

/// What the user just asked for, shown at once and until Windows confirms it.
#[derive(Default)]
struct Asked {
    levels: HashMap<Level, (u64, u8)>,
    muted: Option<(u64, bool)>,
}

impl Asked {
    fn forget_applied(&mut self, applied: u64) {
        self.levels.retain(|_, (number, _)| *number > applied);
        self.muted = self.muted.filter(|(number, _)| *number > applied);
    }

    fn put_on(&self, reading: &mut SoundReading) {
        for (level, &(_, percent)) in &self.levels {
            let volume = match level {
                Level::MainVolume => reading.main.as_mut(),
                Level::AppVolume(key) => reading
                    .apps
                    .iter_mut()
                    .find(|app| app.key == *key)
                    .map(|app| &mut app.volume),
                Level::Brightness(_) => None,
            };
            if let Some(volume) = volume {
                volume.percent = percent;
                volume.muted &= percent == 0;
            }
        }
        if let (Some(main), Some((_, muted))) = (reading.main.as_mut(), self.muted) {
            main.muted = muted;
        }
    }
}

pub(crate) struct SoundMixer {
    requests: Sender<Numbered>,
    published: Shared,
    asked: Asked,
    sent: u64,
    outputs_open: bool,
    watching_apps: bool,
}

impl SoundMixer {
    pub(crate) fn start(
        incidents: Incidents,
        on_change: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let published = Shared::default();
        let shared = Arc::clone(&published);
        let changes = requests.clone();
        start_com_thread("sound", COINIT_APARTMENTTHREADED, move || {
            let on_sound_change: OnSoundChange = Arc::new(move |change| {
                let _sent = changes.send(Numbered {
                    number: 0,
                    request: Request::Changed(change),
                });
            });
            Worker::new(on_sound_change, shared, incidents, on_change).run(&inbox);
        })
        .ok()?;
        Some(Self {
            requests,
            published,
            asked: Asked::default(),
            sent: 0,
            outputs_open: false,
            watching_apps: false,
        })
    }

    pub(crate) fn reading(&mut self) -> SoundReading {
        let mut reading = {
            let published = lock(&self.published);
            self.asked.forget_applied(published.applied);
            SoundReading::clone(&published.reading)
        };
        self.asked.put_on(&mut reading);
        reading
    }

    pub(crate) fn main_volume(&mut self) -> Option<Volume> {
        self.reading().main
    }

    pub(crate) fn set_level(&mut self, level: &Level, percent: u8) {
        let number = self.send(Request::SetLevel(level.clone(), percent));
        self.asked.levels.insert(level.clone(), (number, percent));
        if *level == Level::MainVolume && percent > 0 {
            self.asked.muted = None;
        }
    }

    pub(crate) fn step_level(&mut self, level: &Level, step: i8) {
        let reading = self.reading();
        let volume = match level {
            Level::MainVolume => reading.main,
            Level::AppVolume(key) => reading
                .apps
                .iter()
                .find(|app| app.key == *key)
                .map(|app| app.volume),
            Level::Brightness(_) => None,
        };
        if let Some(volume) = volume {
            self.set_level(level, stepped(volume.percent, step));
        }
    }

    pub(crate) fn run(&mut self, command: &SoundCommand) {
        match command {
            SoundCommand::ToggleMute => {
                if let Some(volume) = self.main_volume() {
                    let muted = !volume.muted;
                    let number = self.send(Request::SetMuted(muted));
                    self.asked.muted = Some((number, muted));
                }
            }
            SoundCommand::ToggleOutputs => self.outputs_open = !self.outputs_open,
            SoundCommand::UseOutput(id) => {
                self.outputs_open = false;
                self.send(Request::UseOutput(id.clone()));
            }
        }
    }

    pub(crate) const fn outputs_open(&self) -> bool {
        self.outputs_open
    }

    pub(crate) fn panel_shown(&mut self, watch: bool) {
        self.outputs_open = false;
        if std::mem::replace(&mut self.watching_apps, watch) != watch {
            self.send(Request::WatchApps(watch));
        }
    }

    fn send(&mut self, request: Request) -> u64 {
        self.sent += 1;
        let _sent = self.requests.send(Numbered {
            number: self.sent,
            request,
        });
        self.sent
    }
}

/// The worker holds a sender for what Windows reports, so its inbox never closes by itself.
impl Drop for SoundMixer {
    fn drop(&mut self) {
        self.send(Request::Stop);
    }
}

fn lock(published: &Mutex<Published>) -> std::sync::MutexGuard<'_, Published> {
    published.lock().unwrap_or_else(PoisonError::into_inner)
}

struct KnownApp {
    name: String,
    icon: Option<Artwork>,
}

struct Worker<F> {
    devices: Option<AudioDevices>,
    /// The sound service of Windows restarts at times, and what was open stops answering.
    unanswered: bool,
    on_sound_change: OnSoundChange,
    in_use: Option<(String, MainVolume)>,
    outputs: Vec<Device>,
    known_apps: HashMap<String, KnownApp>,
    watching_apps: bool,
    reading: SoundReading,
    applied: u64,
    shared: Shared,
    incidents: Incidents,
    on_change: F,
}

impl<F: Fn()> Worker<F> {
    fn new(
        on_sound_change: OnSoundChange,
        shared: Shared,
        incidents: Incidents,
        on_change: F,
    ) -> Self {
        Self {
            devices: None,
            unanswered: true,
            on_sound_change,
            in_use: None,
            outputs: Vec::new(),
            known_apps: HashMap::new(),
            watching_apps: false,
            reading: SoundReading::default(),
            applied: 0,
            shared,
            incidents,
            on_change,
        }
    }

    fn open(&mut self) {
        self.in_use = None;
        self.devices = AudioDevices::new(Arc::clone(&self.on_sound_change))
            .inspect_err(|error| self.incidents.failed(LOG_NAME, error.code()))
            .ok();
        self.read_devices();
        self.read_volume();
    }

    const fn read_every(&self) -> Option<Duration> {
        if self.watching_apps {
            Some(APPS_EVERY)
        } else if self.unanswered {
            Some(OPEN_AGAIN_EVERY)
        } else {
            None
        }
    }

    fn run(mut self, inbox: &Receiver<Numbered>) {
        self.open();
        self.publish(0);
        loop {
            let first = if let Some(wait) = self.read_every() {
                match inbox.recv_timeout(wait) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match inbox.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            };
            if !self.answer(first.into_iter().chain(inbox.try_iter()).collect()) {
                return;
            }
        }
    }

    fn answer(&mut self, batch: Vec<Numbered>) -> bool {
        let applied = batch
            .iter()
            .map(|request| request.number)
            .fold(self.applied, u64::max);
        if self.unanswered && batch.is_empty() {
            self.open();
        }
        let mut read_apps = batch.is_empty() && self.watching_apps;
        for request in without_repeated_levels(batch) {
            match request {
                Request::SetLevel(Level::MainVolume, percent) => {
                    if let Some((_, volume)) = &self.in_use {
                        volume.set_percent(percent);
                    }
                }
                Request::SetLevel(Level::AppVolume(key), percent) => {
                    self.set_app_percent(&key, percent);
                    read_apps = true;
                }
                Request::SetMuted(muted) => {
                    if let Some((_, volume)) = &self.in_use {
                        volume.set_muted(muted);
                    }
                }
                Request::UseOutput(id) => self.use_output(&id),
                Request::WatchApps(watch) => {
                    self.watching_apps = watch;
                    read_apps |= watch;
                }
                Request::Changed(Change::Devices) => {
                    self.read_devices();
                    read_apps |= self.watching_apps;
                }
                Request::Changed(Change::Volume) | Request::SetLevel(Level::Brightness(_), _) => {}
                Request::Stop => return false,
            }
        }
        self.read_volume();
        if read_apps {
            self.read_apps();
        }
        self.publish(applied);
        true
    }

    fn use_output(&mut self, id: &str) {
        let chosen = own_process::succeeds([default_output::COMMAND, id]);
        if !chosen {
            self.incidents
                .write(LOG_NAME, "the output could not be changed");
        }
        self.read_devices();
        let in_use = self.in_use.as_ref().is_some_and(|(used, _)| used == id);
        if !(chosen && in_use) {
            refined_windows_shell::launch(|| Some(SOUND_SETTINGS.to_owned()));
        }
    }

    fn read_devices(&mut self) {
        let used = self.devices.as_ref().map(AudioDevices::default_output);
        match &used {
            Some(Ok(_)) => self.incidents.worked(LOG_NAME),
            Some(Err(error)) => self.incidents.failed(LOG_NAME, error.code()),
            None => {}
        }
        let answered = matches!(used, Some(Ok(_)));
        let used = used.and_then(Result::ok).flatten();
        let used_id = used.as_ref().map(|device| device.id.clone());
        let still_open = self
            .in_use
            .as_ref()
            .is_some_and(|(id, volume)| Some(id) == used_id.as_ref() && volume.read().is_some());
        if !still_open {
            self.in_use = used.and_then(|device| {
                let volume = device.main_volume(Arc::clone(&self.on_sound_change)).ok()?;
                Some((device.id, volume))
            });
        }
        self.unanswered = !answered || (used_id.is_some() && self.in_use.is_none());
        self.outputs = self
            .devices
            .as_ref()
            .map_or_else(Vec::new, AudioDevices::outputs);
        self.reading.outputs = self
            .outputs
            .iter()
            .filter_map(|device| {
                Some(Output {
                    name: device.name()?,
                    kind: device.kind(),
                    in_use: used_id.as_ref() == Some(&device.id),
                    id: device.id.clone(),
                })
            })
            .collect();
    }

    fn read_volume(&mut self) {
        self.reading.main = self.in_use.as_ref().and_then(|(_, volume)| volume.read());
        self.unanswered |= self.in_use.is_some() && self.reading.main.is_none();
    }

    fn sessions(&self) -> impl Iterator<Item = AppSession> {
        self.outputs.iter().flat_map(|output| {
            output.sessions().into_iter().filter_map(|session| {
                let process = window_process(session.process);
                let source = AppSource {
                    user_model_id: process.package_app,
                    executable: Some(process.executable?),
                };
                Some(AppSession {
                    program: program_of(&source)?,
                    output: output.id.clone(),
                    source,
                    session,
                })
            })
        })
    }

    fn set_app_percent(&self, key: &str, percent: u8) {
        for found in self.sessions() {
            if found.key() == key {
                found.session.set_percent(percent);
            }
        }
    }

    fn name_of_other_output(&self, id: &str) -> Option<String> {
        self.reading
            .outputs
            .iter()
            .find(|output| output.id == id && !output.in_use)
            .map(|output| output.name.clone())
    }

    fn read_apps(&mut self) {
        let found: Vec<AppSession> = self.sessions().collect();
        let mut apps: Vec<AppVolume> = Vec::new();
        for found in found {
            let key = found.key();
            let session = &found.session;
            let Some(volume) = session.volume() else {
                continue;
            };
            if let Some(app) = apps.iter_mut().find(|app| app.key == key) {
                if session.is_playing && !app.is_playing {
                    app.is_playing = true;
                    app.volume = volume;
                }
                continue;
            }
            let other_output = self.name_of_other_output(&found.output);
            let known = self
                .known_apps
                .entry(found.program.clone())
                .or_insert_with(|| look_up(&found.source));
            apps.push(AppVolume {
                key,
                name: known.name.clone(),
                other_output,
                icon: known.icon.clone(),
                volume,
                is_playing: session.is_playing,
                program: found.program,
            });
        }
        let running: HashSet<&str> = apps.iter().map(|app| app.program.as_str()).collect();
        self.known_apps
            .retain(|key, _| running.contains(key.as_str()));
        self.reading.apps = in_order(without_idle_twins(apps, &self.reading.apps));
        self.reading.apps_known = true;
    }

    fn publish(&mut self, applied: u64) {
        let mut published = lock(&self.shared);
        let changed = *published.reading != self.reading;
        if !changed && published.applied == applied {
            return;
        }
        if changed {
            published.reading = Arc::new(self.reading.clone());
        }
        published.applied = applied;
        drop(published);
        self.applied = applied;
        (self.on_change)();
    }
}

struct AppSession {
    program: String,
    output: String,
    source: AppSource,
    session: Session,
}

impl AppSession {
    fn key(&self) -> String {
        format!("{}|{}", self.program, self.output)
    }
}

/// Programs leave silent sessions behind in the outputs they used before. Of two silent ones the
/// one on screen stays, so its slider never changes hands while it is held.
fn without_idle_twins(apps: Vec<AppVolume>, shown: &[AppVolume]) -> Vec<AppVolume> {
    let is_shown = |app: &AppVolume| shown.iter().any(|shown| shown.key == app.key);
    let mut kept: Vec<AppVolume> = Vec::new();
    for app in apps {
        let twin = kept.iter().position(|other| other.program == app.program);
        match twin.map(|place| (place, &kept[place])) {
            Some((_, other)) if other.is_playing && !app.is_playing => {}
            Some((place, other)) if app.is_playing && !other.is_playing => kept[place] = app,
            Some((_, other)) if app.is_playing && other.is_playing => kept.push(app),
            Some((_, other)) if is_shown(other) => {}
            Some((place, _)) if is_shown(&app) || app.other_output.is_none() => kept[place] = app,
            Some(_) => {}
            None => kept.push(app),
        }
    }
    kept
}

/// Apps from the store may share one program, so they go by their own name for Windows.
fn program_of(source: &AppSource) -> Option<String> {
    let program = match &source.user_model_id {
        Some(id) => id,
        None => source.executable.as_deref()?.to_str()?,
    };
    Some(program.to_lowercase())
}

fn look_up(source: &AppSource) -> KnownApp {
    let file_name = || {
        let stem = source.executable.as_deref()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    };
    KnownApp {
        name: app_names::load(source)
            .or_else(file_name)
            .unwrap_or_default(),
        icon: app_icons::load(source),
    }
}

/// By name, so that rows stay in place while an app starts and stops playing.
fn in_order(mut apps: Vec<AppVolume>) -> Vec<AppVolume> {
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.key.clone()));
    apps
}

fn without_repeated_levels(batch: Vec<Numbered>) -> Vec<Request> {
    let mut requests: Vec<Request> = Vec::new();
    for Numbered { request, .. } in batch {
        if let Request::SetLevel(level, percent) = &request
            && let Some(Request::SetLevel(last, waiting)) = requests.last_mut()
            && last == level
        {
            *waiting = *percent;
            continue;
        }
        if !matches!(request, Request::Changed(_)) || !requests.contains(&request) {
            requests.push(request);
        }
    }
    requests
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn app(name: &str, percent: u8) -> AppVolume {
        AppVolume {
            key: format!(r"c:\apps\{}.exe|speakers", name.to_lowercase()),
            program: format!(r"c:\apps\{}.exe", name.to_lowercase()),
            other_output: None,
            name: name.to_owned(),
            icon: None,
            volume: Volume {
                percent,
                muted: false,
            },
            is_playing: true,
        }
    }

    fn mixer(reading: SoundReading) -> (SoundMixer, Receiver<Numbered>) {
        let (requests, inbox) = mpsc::channel();
        let mixer = SoundMixer {
            requests,
            published: Arc::new(Mutex::new(Published {
                applied: 0,
                reading: Arc::new(reading),
            })),
            asked: Asked::default(),
            sent: 0,
            outputs_open: false,
            watching_apps: false,
        };
        (mixer, inbox)
    }

    fn at(percent: u8, muted: bool) -> SoundReading {
        SoundReading {
            main: Some(Volume { percent, muted }),
            apps: vec![app("Music", 80)],
            ..SoundReading::default()
        }
    }

    #[test]
    fn a_new_level_shows_at_once_and_windows_has_the_last_word() {
        let (mut mixer, _inbox) = mixer(at(40, false));
        mixer.set_level(&Level::MainVolume, 70);
        assert_eq!(mixer.main_volume().map(|main| main.percent), Some(70));
        *lock(&mixer.published) = Published {
            applied: 0,
            reading: Arc::new(at(55, false)),
        };
        assert_eq!(mixer.main_volume().map(|main| main.percent), Some(70));
        lock(&mixer.published).applied = 1;
        assert_eq!(mixer.main_volume().map(|main| main.percent), Some(55));
    }

    #[test]
    fn quick_steps_add_up_before_windows_answers() {
        let (mut mixer, inbox) = mixer(at(40, false));
        for _ in 0..3 {
            mixer.step_level(&Level::MainVolume, 2);
        }
        assert_eq!(mixer.main_volume().map(|main| main.percent), Some(46));
        let requests = without_repeated_levels(inbox.try_iter().collect());
        assert_eq!(requests, [Request::SetLevel(Level::MainVolume, 46)]);
    }

    #[test]
    fn raising_the_volume_brings_the_sound_back() {
        let (mut mixer, _inbox) = mixer(at(40, false));
        mixer.run(&SoundCommand::ToggleMute);
        assert!(mixer.main_volume().is_some_and(|main| main.muted));
        mixer.step_level(&Level::MainVolume, 2);
        assert_eq!(
            mixer.main_volume(),
            Some(Volume {
                percent: 42,
                muted: false
            })
        );
    }

    #[test]
    fn each_app_has_its_own_level() {
        let (mut mixer, _inbox) = mixer(at(40, false));
        let music = Level::AppVolume(app("Music", 0).key);
        mixer.step_level(&music, -10);
        let reading = mixer.reading();
        assert_eq!(reading.apps[0].volume.percent, 70);
        assert_eq!(reading.main.map(|main| main.percent), Some(40));
        mixer.step_level(&Level::AppVolume("gone".to_owned()), -10);
        assert_eq!(mixer.sent, 1);
    }

    #[test]
    fn apps_keep_their_place_when_they_stop_playing() {
        let names = |apps: Vec<AppVolume>| -> Vec<String> {
            in_order(apps).into_iter().map(|app| app.name).collect()
        };
        let quiet = AppVolume {
            is_playing: false,
            ..app("browser", 50)
        };
        assert_eq!(names(vec![app("Music", 1), quiet]), ["browser", "Music"]);
    }

    #[test]
    fn an_app_appears_once_unless_it_sounds_in_two_outputs() {
        let on_screen = |is_playing| AppVolume {
            key: "music|screen".to_owned(),
            other_output: Some("Screen".to_owned()),
            is_playing,
            ..app("Music", 30)
        };
        let here = |is_playing| AppVolume {
            is_playing,
            ..app("Music", 80)
        };
        let shown = |apps: Vec<AppVolume>| -> Vec<u8> {
            without_idle_twins(apps, &[])
                .iter()
                .map(|app| app.volume.percent)
                .collect()
        };
        assert_eq!(shown(vec![on_screen(true), here(true)]), [30, 80]);
        assert_eq!(shown(vec![on_screen(true), here(false)]), [30]);
        assert_eq!(shown(vec![on_screen(false), here(true)]), [80]);
        assert_eq!(shown(vec![on_screen(false), here(false)]), [80]);
        assert_eq!(shown(vec![here(false), on_screen(false)]), [80]);
        assert_eq!(shown(vec![on_screen(false)]), [30]);
        let held = without_idle_twins(vec![on_screen(false), here(false)], &[on_screen(true)]);
        assert_eq!(held[0].volume.percent, 30);
        let held = without_idle_twins(vec![here(false), on_screen(false)], &[on_screen(true)]);
        assert_eq!(held[0].volume.percent, 30);
    }

    #[test]
    fn many_changes_are_read_once() {
        let change = || Numbered {
            number: 0,
            request: Request::Changed(Change::Volume),
        };
        assert_eq!(without_repeated_levels(vec![change(), change()]).len(), 1);
    }
}
