use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use refined_windows_core::alerts::{AlertMemory, Service, WindowKind};
use refined_windows_core::clock_panel::ClockPanelCommand;
use refined_windows_core::dock::{AppId, DockCommand, DockMenu, DockPreview, DockSpace};
use refined_windows_core::media::{MediaCommand, NowPlaying};
use refined_windows_core::slider::Level;
use refined_windows_core::system::SystemUsage;

use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::hotkey::Hotkey;
use refined_windows_core::notifications::NotificationCommand;
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{Action, Color, ColorMode, Point, Scene, TextMetrics};
use refined_windows_core::start::{StartCommand, StartMenu};
use refined_windows_core::text_field::TextEdit;
use refined_windows_core::time::{Clock, Timestamp};
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow, WindowState};
use refined_windows_shell::{PillView, Pills, Presenter, WindowNames};
use refined_windows_sources::github::{
    CheckState, ContributionWeek, GitHubSnapshot, PullRequest, PullRequestList, RunConclusion,
    WorkflowRun,
};

use crate::card_scenes::{accessible_name, card_scene};
use crate::clock_panel::ClockPanelState;
use crate::clock_scenes::{ClockPanel, Notices, clock_panel};
use crate::connection_scenes::connections_panel;
use crate::connections::Connections;
use crate::data_thread::{Demand, Update};
use crate::dock_loader::DockLoader;
use crate::dock_scenes::band_menu_scene;
use crate::failure::Cause;
use crate::format;
use crate::github_panel::{
    GitHubPanel, MAX_ROWS, MonthStart, RepositoryBar, Row, RowList, Tile, github_panel,
};
use crate::language::{Language, Locale};
use crate::local_time::{LocalDateTime, calendar_date, to_local};
use crate::media::MediaWatcher;
use crate::media_scenes::{self, media_panel, media_pill};
use crate::network::Network;
use crate::notifications::{self, NotificationWatcher};
use crate::panel_scenes::{Note, ServiceSection, WindowRow, limits_panel};
use crate::pill_scenes::{ActivityPill, Gauge, github_pill, limits_pill};
use crate::power;
use crate::settings::Settings;
use crate::settings_panel::{HotkeyState, PillSwitch, SettingsPanel, settings_panel};
use crate::settings_store::SaveReport;
use crate::sound::SoundMixer;
use crate::sound_scenes::sound_panel;
use crate::start_loader::StartLoader;
use crate::start_menu::StartMenuState;
use crate::start_scenes::{StartPanel, start_panel};
use crate::status_scenes::{StatusReading, status_scene};
use crate::system_flyouts;
use crate::system_monitor::SystemMonitor;
use crate::system_scenes::{self, system_panel, system_pill};
use crate::taskbar_automation::SystemButton;
use crate::taskbar_dock::TaskbarDock;
use crate::taskbar_guard::TaskbarGuard;
use crate::taskbar_reader::{TaskbarReader, Unanswered};
use crate::theme::{Palette, TRANSPARENT};
use crate::tray_registry::TrayKey;
use crate::tray_scenes::tray_panel;
use crate::usage_alerts::AlertSender;

pub(crate) const GITHUB_PILL: usize = 0;
pub(crate) const LIMITS_PILL: usize = 1;
pub(crate) const SYSTEM_PILL: usize = 2;
pub(crate) const MEDIA_PILL: usize = 3;
pub(crate) const PILL_PRIORITIES: [u8; 4] = [3, 4, 2, 1];
const SYSTEM_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const SYSTEM_RESAMPLE_AFTER: std::time::Duration = std::time::Duration::from_millis(1900);
const PLAYBACK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);
const IMPORT_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(30);
const NETWORK_EVERY: std::time::Duration = std::time::Duration::from_secs(6);
const STATUS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const MINI_GRID_WEEKS: usize = 8;
const MIN_WEEKS_FOR_FIRST_MONTH: usize = 3;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const EPOCH_WEEKDAY_FROM_SUNDAY: i64 = 4;
const PULLS_URL: &str = "https://github.com/pulls";
const REVIEWS_URL: &str = "https://github.com/pulls/review-requested";
const NO_CHECKS_ALPHA: u8 = 89;
const FIVE_HOURS: std::time::Duration = std::time::Duration::from_hours(5);
const DAY: std::time::Duration = std::time::Duration::from_hours(24);
const HALF_DAY: std::time::Duration = std::time::Duration::from_hours(12);

const PILL_SWITCHES: [PillText; 4] = [
    PillText {
        pill: GITHUB_PILL,
        id: "github",
        spanish: "GitHub",
        english: "GitHub",
    },
    PillText {
        pill: LIMITS_PILL,
        id: "limits",
        spanish: "Límites de Codex y Claude",
        english: "Codex and Claude limits",
    },
    PillText {
        pill: SYSTEM_PILL,
        id: "system",
        spanish: "Sistema",
        english: "System",
    },
    PillText {
        pill: MEDIA_PILL,
        id: "media",
        spanish: "Música",
        english: "Music",
    },
];

struct PillText {
    pill: usize,
    id: &'static str,
    spanish: &'static str,
    english: &'static str,
}

type StartMedia = Box<dyn Fn() -> Option<MediaWatcher>>;
type StartTaskbarReader = Box<dyn Fn() -> Option<TaskbarReader>>;
type StartConnections = Box<dyn Fn() -> Option<Connections>>;
type StartSound = Box<dyn Fn() -> Option<SoundMixer>>;
type StartStartLoader = Box<dyn Fn() -> Option<StartLoader>>;
type StartNotifications = Box<dyn Fn() -> Option<NotificationWatcher>>;

#[derive(Default)]
struct OwnTaskbar {
    shown: bool,
    in_place: bool,
    main_bar_unseen: bool,
}

pub(crate) struct AppPresenter<C> {
    inbox: Receiver<Update>,
    view: View,
    clock: C,
    settings: Settings,
    saver: Sender<Settings>,
    hotkey_state: HotkeyState,
    system: SystemMonitor,
    usage: Option<SystemUsage>,
    sampled_at: Option<Instant>,
    system_in_sight: bool,
    media: Option<MediaWatcher>,
    start_media: Option<StartMedia>,
    notifications: Option<NotificationWatcher>,
    start_notifications: Option<StartNotifications>,
    clock_panel: ClockPanelState,
    taskbar_reader: Option<TaskbarReader>,
    start_taskbar_reader: Option<StartTaskbarReader>,
    sound: Option<SoundMixer>,
    start_sound: Option<StartSound>,
    connections: Option<Connections>,
    start_connections: Option<StartConnections>,
    start_menu: StartMenuState,
    start_start_loader: Option<StartStartLoader>,
    own_taskbar: OwnTaskbar,
    flashing: Vec<u64>,
    alerts: AlertMemory,
    alert_sender: Option<AlertSender>,
    timings_path: Option<PathBuf>,
    demand: Option<Arc<Demand>>,
    guard: TaskbarGuard,
    dock: TaskbarDock,
    pins_loaded: bool,
    import_pins_at: Option<Instant>,
    settings_file_broken: bool,
    open_pill: Option<usize>,
    network: Network,
    network_read_at: Option<Instant>,
    save_report: SaveReport,
    save_reports: Option<Receiver<SaveReport>>,
    startup_is_blocked: fn() -> bool,
    windows_locale: Locale,
    palette: Palette,
}

impl<C: Clock> AppPresenter<C> {
    pub(crate) fn new(
        inbox: Receiver<Update>,
        clock: C,
        settings: Settings,
        saver: Sender<Settings>,
        windows_locale: Locale,
    ) -> Self {
        Self {
            inbox,
            view: View::default(),
            clock,
            settings,
            saver,
            hotkey_state: HotkeyState::Idle,
            system: SystemMonitor::new(),
            usage: None,
            sampled_at: None,
            system_in_sight: true,
            media: None,
            start_media: None,
            notifications: None,
            start_notifications: None,
            clock_panel: ClockPanelState::default(),
            taskbar_reader: None,
            start_taskbar_reader: None,
            sound: None,
            start_sound: None,
            connections: None,
            start_connections: None,
            start_menu: StartMenuState::default(),
            start_start_loader: None,
            own_taskbar: OwnTaskbar::default(),
            flashing: Vec::new(),
            alerts: AlertMemory::default(),
            alert_sender: None,
            timings_path: None,
            demand: None,
            guard: TaskbarGuard::default(),
            dock: TaskbarDock::default(),
            pins_loaded: false,
            import_pins_at: None,
            settings_file_broken: false,
            open_pill: None,
            network: Network::Offline,
            network_read_at: None,
            save_report: SaveReport {
                saved: true,
                startup_applied: true,
            },
            save_reports: None,
            startup_is_blocked: || false,
            windows_locale,
            palette: Palette::default(),
        }
    }

    const fn locale(&self) -> Locale {
        self.windows_locale.with(self.settings.language)
    }

    pub(crate) fn with_timings(mut self, path: Option<PathBuf>) -> Self {
        self.timings_path = path;
        self
    }

    pub(crate) fn with_demand(mut self, demand: Arc<Demand>) -> Self {
        self.demand = Some(demand);
        self.share_demand();
        self
    }

    fn share_demand(&self) {
        if let Some(demand) = &self.demand {
            demand.set_shown(
                self.shows(LIMITS_PILL) || self.settings.usage_alerts,
                self.shows(GITHUB_PILL),
            );
        }
    }

    pub(crate) fn with_guard(mut self, guard: TaskbarGuard) -> Self {
        self.guard = guard;
        self
    }

    pub(crate) fn with_broken_settings_file(mut self, broken: bool) -> Self {
        self.settings_file_broken = broken;
        self
    }

    pub(crate) fn with_save_reports(
        mut self,
        first: SaveReport,
        reports: Receiver<SaveReport>,
    ) -> Self {
        self.save_report = first;
        self.save_reports = Some(reports);
        self
    }

    pub(crate) fn with_startup_check(mut self, startup_is_blocked: fn() -> bool) -> Self {
        self.startup_is_blocked = startup_is_blocked;
        self
    }

    fn startup_blocked(&self) -> bool {
        self.settings.start_with_windows && (self.startup_is_blocked)()
    }

    fn take_save_reports(&mut self) {
        if let Some(latest) = self
            .save_reports
            .as_ref()
            .and_then(|reports| reports.try_iter().last())
        {
            self.save_report = latest;
        }
    }

    pub(crate) fn with_dock_loader(mut self, loader: Option<DockLoader>) -> Self {
        self.dock = std::mem::take(&mut self.dock).with_loader(loader);
        self
    }

    pub(crate) fn with_media(mut self, start: impl Fn() -> Option<MediaWatcher> + 'static) -> Self {
        self.start_media = Some(Box::new(start));
        self.watch_media_if_shown();
        self
    }

    pub(crate) fn with_notifications(
        mut self,
        start: impl Fn() -> Option<NotificationWatcher> + 'static,
    ) -> Self {
        self.start_notifications = Some(Box::new(start));
        self.watch_notifications_if_counted();
        self
    }

    fn watch_notifications_if_counted(&mut self) {
        if !(self.settings.own_taskbar && self.settings.count_notifications) {
            self.notifications = None;
        } else if self.notifications.is_none() {
            self.notifications = self.start_notifications.as_ref().and_then(|start| start());
        }
    }

    pub(crate) fn with_taskbar_reader(
        mut self,
        start: impl Fn() -> Option<TaskbarReader> + 'static,
    ) -> Self {
        self.start_taskbar_reader = Some(Box::new(start));
        self.read_taskbar_if_replaced();
        self
    }

    fn read_taskbar_if_replaced(&mut self) {
        if !self.settings.own_taskbar {
            self.taskbar_reader = None;
        } else if self.taskbar_reader.is_none() {
            self.taskbar_reader = self.start_taskbar_reader.as_ref().and_then(|start| start());
            self.tell_taskbar_reader();
        }
    }

    pub(crate) fn with_sound(mut self, start: impl Fn() -> Option<SoundMixer> + 'static) -> Self {
        self.start_sound = Some(Box::new(start));
        self.follow_sound_if_replaced();
        self
    }

    fn follow_sound_if_replaced(&mut self) {
        if !self.settings.own_taskbar {
            self.sound = None;
        } else if self.sound.is_none() {
            self.sound = self.start_sound.as_ref().and_then(|start| start());
        }
    }

    pub(crate) fn with_connections(
        mut self,
        start: impl Fn() -> Option<Connections> + 'static,
    ) -> Self {
        self.start_connections = Some(Box::new(start));
        self.follow_connections_if_replaced();
        self
    }

    fn follow_connections_if_replaced(&mut self) {
        if !self.settings.own_taskbar {
            self.connections = None;
        } else if self.connections.is_none() {
            self.connections = self.start_connections.as_ref().and_then(|start| start());
        }
    }

    pub(crate) fn with_start_menu(
        mut self,
        start: impl Fn() -> Option<StartLoader> + 'static,
    ) -> Self {
        self.start_start_loader = Some(Box::new(start));
        self.load_start_if_replaced();
        self
    }

    fn load_start_if_replaced(&mut self) {
        if !self.settings.own_taskbar {
            self.start_menu = StartMenuState::default();
        } else if !self.start_menu.can_load() {
            let loader = self.start_start_loader.as_ref().and_then(|start| start());
            self.start_menu = StartMenuState::with_loader(loader, self.settings.show_recent_files);
            if self.settings.start_pins_pending {
                self.start_menu.import_pins();
            }
        }
    }

    fn take_start_loaded(&mut self) {
        self.start_menu
            .take_loaded(self.settings.start_pins.as_deref().unwrap_or_default());
        let Some(mut pins) = self.start_menu.take_imported_pins() else {
            return;
        };
        let pinned_meanwhile = self.settings.start_pins.take().unwrap_or_default();
        for pin in pinned_meanwhile {
            if !pins.contains(&pin) {
                pins.push(pin);
            }
        }
        self.settings.start_pins = Some(pins);
        self.settings.start_pins_pending = false;
        if !self.settings_file_broken {
            self.save_settings();
        }
    }

    fn act_on_start(&mut self, command: &StartCommand) {
        match command {
            StartCommand::OpenApp(id) => {
                if let Some(app) = self.start_menu.app(id) {
                    launch(app.launch());
                }
            }
            StartCommand::OpenFile(path) => launch(path.clone()),
            StartCommand::ShowInFolder(id) => {
                let folder = self
                    .start_menu
                    .app(id)
                    .and_then(|app| app.executable.as_deref()?.parent()?.to_str());
                if let Some(folder) = folder {
                    launch(folder.to_owned());
                }
            }
            StartCommand::Pin(id) => {
                let pins = self.settings.start_pins.get_or_insert_with(Vec::new);
                if !pins.contains(id) {
                    pins.push(id.clone());
                    self.save_settings();
                }
            }
            StartCommand::Unpin(id) => {
                if let Some(pins) = self.settings.start_pins.as_mut() {
                    pins.retain(|pin| pin != id);
                    self.save_settings();
                }
            }
            StartCommand::PinToTaskbar(id) => {
                if let Some(app) = self.start_menu.app(id) {
                    self.dock.pin_installed(&app.window_source());
                    self.take_new_pins();
                }
            }
            StartCommand::OpenInstalledApps => launch("ms-settings:appsfeatures".to_owned()),
            StartCommand::OpenWindowsSettings => launch("ms-settings:".to_owned()),
            StartCommand::OpenWindowsSearch => system_flyouts::open_search(),
            StartCommand::Power(command) => power::run(*command),
            _ => {}
        }
        self.start_menu.run(command);
    }

    fn set_level(&mut self, level: &Level, percent: u8) {
        if let Level::Brightness(screen) = level {
            if let Some(connections) = self.connections.as_mut() {
                connections.set_brightness(screen, percent);
            }
        } else if let Some(sound) = self.sound.as_mut() {
            sound.set_level(level, percent);
        }
    }

    fn step_level(&mut self, level: &Level, step: i8) {
        if let Level::Brightness(screen) = level {
            if let Some(connections) = self.connections.as_mut() {
                connections.step_brightness(screen, step);
            }
        } else if let Some(sound) = self.sound.as_mut() {
            sound.step_level(level, step);
        }
    }

    fn pressed_in_windows_taskbar(&self, command: &DockCommand) -> bool {
        let button = match command {
            DockCommand::OpenStart => SystemButton::Start,
            DockCommand::OpenStartTools => SystemButton::StartTools,
            DockCommand::OpenQuickSettings => SystemButton::QuickSettings,
            DockCommand::OpenNotifications => SystemButton::Clock,
            _ => return false,
        };
        let Some(reader) = &self.taskbar_reader else {
            return false;
        };
        let needed = system_flyouts::front_window_ignores_our_keys();
        if needed {
            reader.press(button);
        }
        needed
    }

    fn tell_taskbar_reader(&self) {
        if let Some(reader) = &self.taskbar_reader {
            reader.set_visible(self.own_taskbar.shown && self.own_taskbar.in_place);
            reader.set_main_bar_seen(!self.own_taskbar.main_bar_unseen);
        }
    }

    fn count_notifications(&mut self) -> usize {
        self.notifications.as_mut().map_or(0, |watcher| {
            watcher.read_if_due();
            watcher.list().map_or(0, |list| list.notifications.len())
        })
    }

    fn act_on_notifications(&mut self, command: &NotificationCommand) {
        let Some(watcher) = &mut self.notifications else {
            return;
        };
        match command {
            NotificationCommand::Open(id) => {
                if let Some(app) = watcher.app_of(*id) {
                    notifications::open_app(&app);
                }
            }
            NotificationCommand::Dismiss(id) => watcher.dismiss(*id),
            NotificationCommand::DismissApp(app) => watcher.dismiss_app(app),
            NotificationCommand::DismissAll => watcher.dismiss_all(),
        }
    }

    fn act_on_clock_panel(&mut self, command: &ClockPanelCommand) {
        if *command == ClockPanelCommand::ToggleCalendar {
            self.settings.show_calendar = !self.settings.show_calendar;
            self.save_settings();
        } else {
            self.clock_panel.run(command);
        }
    }

    fn watch_media_if_shown(&mut self) {
        if !self.shows(MEDIA_PILL) {
            self.media = None;
        } else if self.media.is_none() {
            self.media = self.start_media.as_ref().and_then(|start| start());
        }
    }

    pub(crate) fn with_alerts(mut self, alerts: AlertMemory, sender: Option<AlertSender>) -> Self {
        self.alerts = alerts;
        self.alert_sender = sender;
        self
    }

    fn network(&mut self) -> Network {
        if self
            .network_read_at
            .is_none_or(|at| at.elapsed() >= NETWORK_EVERY)
        {
            self.network = Network::current();
            self.network_read_at = Some(Instant::now());
        }
        self.network
    }

    fn now_playing(&self) -> Option<NowPlaying> {
        self.media.as_ref().and_then(MediaWatcher::now_playing)
    }

    fn sample_system(&mut self) {
        if !self.shows(SYSTEM_PILL) {
            self.usage = None;
            self.sampled_at = None;
            return;
        }
        if !self.system_in_sight && self.usage.is_some() {
            return;
        }
        if self
            .sampled_at
            .is_none_or(|at| at.elapsed() >= SYSTEM_RESAMPLE_AFTER)
        {
            self.usage = Some(self.system.sample());
            self.sampled_at = Some(Instant::now());
        }
    }

    fn system_pill(&self, metrics: &dyn TextMetrics) -> Option<PillView> {
        let usage = self.usage.as_ref()?;
        let meters = system_scenes::meters(usage, &self.palette, self.locale());
        if meters.is_empty() {
            return None;
        }
        Some(PillView {
            scene: system_pill(&meters, &self.palette, metrics),
            name: system_scenes::accessible_name(usage, self.locale()),
        })
    }

    fn media_pill(&self, metrics: &dyn TextMetrics) -> Option<PillView> {
        let playing = self.now_playing()?;
        Some(PillView {
            scene: media_pill(
                &media_scenes::track(&playing),
                &self.palette,
                metrics,
                self.locale(),
            ),
            name: media_scenes::accessible_name(&playing, self.locale()),
        })
    }

    fn check_alerts(&mut self, now: Timestamp) {
        if !self.settings.usage_alerts {
            return;
        }
        let services = [
            (Service::Codex, Source::Codex, self.view.codex.clone()),
            (Service::Claude, Source::Claude, self.view.claude.clone()),
        ];
        for (service, source, reading) in services {
            let Some(reading) = reading else {
                continue;
            };
            let freshness = reading.freshness(source, now);
            let windows = [
                (WindowKind::Short, reading.value.short),
                (WindowKind::Weekly, reading.value.weekly),
            ];
            for (kind, window) in windows {
                let Some(window) = window else {
                    continue;
                };
                if let Some(alert) = self.alerts.check(service, kind, &window, now, freshness)
                    && let Some(sender) = &self.alert_sender
                {
                    let label = match kind {
                        WindowKind::Short => short_label(&window, self.locale()),
                        WindowKind::Weekly => long_label(&window, self.locale()),
                    };
                    sender.notify(alert, label, now, &self.alerts, self.locale());
                }
            }
        }
    }

    fn tell_what_did_not_answer(&self) {
        let (Some(reader), Some(sender)) = (&self.taskbar_reader, &self.alert_sender) else {
            return;
        };
        for unanswered in reader.take_unanswered() {
            sender.tell(
                self.locale()
                    .pick("Windows no ha respondido", "Windows did not answer")
                    .to_owned(),
                advice_for(&unanswered, self.locale()),
            );
        }
    }

    fn warn_about_hotkey(&self, hotkey: Hotkey) {
        if let Some(sender) = &self.alert_sender {
            let locale = self.locale();
            let hotkey = format::hotkey(hotkey, locale);
            sender.tell(
                match locale.language {
                    Language::Spanish => format!("No se pudo usar {hotkey}"),
                    Language::English => format!("{hotkey} could not be used"),
                },
                locale.pick(
                    "Puede que otra aplicación ya lo use. Elige otro en los ajustes: clic derecho en una píldora.",
                    "Another app may be using it. Choose another one in the settings: right click a pill.",
                )
                .to_owned(),
            );
        }
    }

    fn shows(&self, pill: usize) -> bool {
        PILL_SWITCHES
            .iter()
            .find(|text| text.pill == pill)
            .is_none_or(|text| self.settings.shows_pill(text.id))
    }

    fn pin(&mut self, app: &AppId) {
        self.dock.pin(app);
        self.take_new_pins();
    }

    fn take_new_pins(&mut self) {
        let launches = self.dock.take_new_pins();
        if launches.is_empty() {
            return;
        }
        let pins = self.settings.pinned_apps.get_or_insert_with(Vec::new);
        for launch in launches {
            if !pins.contains(&launch) {
                pins.push(launch);
            }
        }
        self.save_pins();
    }

    fn take_moved_pins(&mut self) {
        let moved = self.dock.take_moved_pins();
        let Some(pins) = self
            .settings
            .pinned_apps
            .as_mut()
            .filter(|_| !moved.is_empty())
        else {
            return;
        };
        for pin in pins {
            if let Some((_, kept)) = moved.iter().find(|(before, _)| before == pin) {
                pin.clone_from(kept);
            }
        }
        if !self.settings_file_broken {
            self.save_settings();
        }
    }

    fn unpin(&mut self, app: &AppId) {
        let launches = self.dock.pinned_launches(app);
        if launches.is_empty() {
            return;
        }
        if let Some(pins) = self.settings.pinned_apps.as_mut() {
            pins.retain(|pin| !launches.contains(pin));
        }
        self.save_pins();
    }

    fn reorder(&mut self, dock: usize, moved: &AppId, onto: &AppId) {
        if let Some(pins) = self.dock.reorder(dock, moved, onto) {
            self.settings.pinned_apps = Some(pins);
            self.save_settings();
        }
    }

    fn save_pins(&mut self) {
        self.save_settings();
        self.dock
            .set_pins(self.settings.pinned_apps.as_deref().unwrap_or_default());
    }

    fn load_pins(&mut self) {
        let now = Instant::now();
        if !self.pins_loaded {
            self.pins_loaded = true;
            if let Some(pins) = self.settings.pinned_apps.as_deref() {
                self.dock.set_pins(pins);
            }
            self.import_pins_at = self.settings.windows_pins_pending.then_some(now);
        }
        if self.import_pins_at.is_some_and(|at| at <= now) {
            self.import_pins_at = None;
            self.dock.import_windows_pins();
        }
    }

    fn take_imported_pins(&mut self) {
        if self.dock.take_import_failure() {
            self.import_pins_at = Some(Instant::now() + IMPORT_AGAIN_AFTER);
        }
        let Some(mut pins) = self.dock.take_imported_pins() else {
            return;
        };
        if let Some(pinned_meanwhile) = self.settings.pinned_apps.take() {
            let new_pins: Vec<String> = pinned_meanwhile
                .into_iter()
                .filter(|pin| !pins.contains(pin))
                .collect();
            pins.extend(new_pins);
            self.dock.set_pins(&pins);
        }
        self.settings.pinned_apps = Some(pins);
        self.settings.windows_pins_pending = false;
        if !self.settings_file_broken {
            self.save_settings();
        }
    }

    fn save_settings(&self) {
        let _sent = self.saver.send(self.settings.clone());
        self.share_demand();
    }

    fn settings_panel(&self) -> SettingsPanel {
        let startup_blocked = self.startup_blocked();
        let locale = self.locale();
        SettingsPanel {
            start_with_windows: self.settings.start_with_windows && !startup_blocked,
            startup_blocked,
            usage_alerts: self.settings.usage_alerts,
            own_taskbar: self.settings.own_taskbar,
            taskbar_islands: self.settings.taskbar_islands,
            count_notifications: self.settings.count_notifications,
            show_recent_files: self.settings.show_recent_files,
            notifications_denied: self
                .notifications
                .as_ref()
                .is_some_and(NotificationWatcher::is_denied),
            pills: PILL_SWITCHES
                .iter()
                .map(|text| PillSwitch {
                    pill: text.pill,
                    label: locale.pick(text.spanish, text.english),
                    shown: self.settings.shows_pill(text.id),
                    notes: if self.settings.shows_pill(text.id) {
                        self.view.missing_data(text.pill, locale)
                    } else {
                        Vec::new()
                    },
                })
                .collect(),
            language: self.settings.language,
            hotkey: format::hotkey(self.settings.hotkey(), self.locale()),
            hotkey_state: self.hotkey_state.clone(),
            problems: problems(
                self.save_report,
                self.settings.own_taskbar && self.guard.has_given_up(),
                self.settings_file_broken,
                locale,
            ),
        }
    }
}

impl<C: Clock> Presenter for AppPresenter<C> {
    fn refresh(&mut self, pills: &mut Pills<'_>) {
        for update in self.inbox.try_iter() {
            self.view.apply(update);
        }
        self.take_save_reports();
        self.take_start_loaded();
        let now = self.clock.now();
        let limits = self
            .view
            .limits_pill(now, &self.palette, pills.metrics(), self.locale());
        let github = self
            .view
            .github_pill(now, &self.palette, pills.metrics(), self.locale());
        pills.set(LIMITS_PILL, limits.filter(|_| self.shows(LIMITS_PILL)));
        pills.set(GITHUB_PILL, github.filter(|_| self.shows(GITHUB_PILL)));
        self.check_alerts(now);
        self.sample_system();
        pills.set(SYSTEM_PILL, self.system_pill(pills.metrics()));
        pills.set(MEDIA_PILL, self.media_pill(pills.metrics()));
    }

    fn take_cards(&mut self, metrics: &dyn TextMetrics) -> Vec<PillView> {
        self.alert_sender
            .as_ref()
            .map_or_default(AlertSender::take_cards)
            .iter()
            .map(|content| PillView {
                scene: card_scene(content, &self.palette, metrics, self.locale()),
                name: accessible_name(content),
            })
            .collect()
    }

    fn tick(&self) -> Option<std::time::Duration> {
        let progress = self.open_pill == Some(MEDIA_PILL)
            && self.now_playing().is_some_and(|playing| playing.playing);
        let progress = progress.then_some(PLAYBACK_EVERY);
        let system = self.shows(SYSTEM_PILL).then_some(SYSTEM_EVERY);
        let status = self.settings.own_taskbar.then_some(STATUS_EVERY);
        progress.into_iter().chain(system).chain(status).min()
    }

    fn space_action(&self, pill: usize) -> Option<Action> {
        (pill == MEDIA_PILL).then_some(Action::Media(MediaCommand::TogglePlayPause))
    }

    fn own_taskbar(&mut self) -> bool {
        if !self.settings.own_taskbar {
            return false;
        }
        self.guard.keep_alive();
        let in_place = self.guard.is_watching();
        if self.own_taskbar.in_place != in_place {
            self.own_taskbar.in_place = in_place;
            self.tell_taskbar_reader();
        }
        in_place
    }

    fn taskbar_islands(&self) -> bool {
        self.settings.own_taskbar && self.settings.taskbar_islands
    }

    fn dock_outdated(&self) -> bool {
        self.settings.own_taskbar && self.dock.outdated()
    }

    fn docks(
        &mut self,
        metrics: &dyn TextMetrics,
        flashing: &[u64],
        spaces: &[DockSpace],
    ) -> Vec<PillView> {
        if !self.settings.own_taskbar {
            return Vec::new();
        }
        self.load_pins();
        if let Some(reader) = &self.taskbar_reader {
            if self.flashing != flashing {
                flashing.clone_into(&mut self.flashing);
                reader.read_soon();
            }
            self.dock.set_badges(&reader.latest());
        }
        self.tell_what_did_not_answer();
        let scenes = self
            .dock
            .scenes(&self.palette, metrics, flashing, spaces, self.locale());
        self.take_imported_pins();
        self.take_moved_pins();
        self.take_new_pins();
        let name = self.locale().pick("Barra de tareas", "Taskbar");
        scenes
            .into_iter()
            .map(|scene| PillView {
                scene,
                name: name.to_owned(),
            })
            .collect()
    }

    fn status(&mut self, metrics: &dyn TextMetrics) -> Option<PillView> {
        if !self.settings.own_taskbar {
            return None;
        }
        let reading = StatusReading {
            now: to_local(self.clock.now())?,
            network: self.network(),
            volume: self.sound.as_mut().and_then(SoundMixer::main_volume),
            notifications: self.count_notifications(),
            has_tray: self
                .taskbar_reader
                .as_ref()
                .is_some_and(|reader| !reader.latest().tray.is_empty()),
        };
        Some(PillView {
            scene: status_scene(&reading, &self.palette, metrics, self.locale()),
            name: self
                .locale()
                .pick("Reloj y estado", "Clock and status")
                .to_owned(),
        })
    }

    fn dock_menu(&mut self, dock: usize, point: Point) -> Option<DockMenu> {
        if !self.settings.own_taskbar {
            return None;
        }
        self.dock.menu(dock, point, &self.palette, self.locale())
    }

    fn band_menu(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        self.settings
            .own_taskbar
            .then(|| band_menu_scene(&self.palette, metrics, self.locale()))
    }

    fn dock_new_window(&mut self, dock: usize, point: Point) -> Option<Action> {
        if !self.settings.own_taskbar {
            return None;
        }
        self.dock.new_window_at(dock, point).map(Action::Dock)
    }

    fn dock_preview(&mut self, dock: usize, point: Point) -> Option<DockPreview> {
        if !self.settings.own_taskbar {
            return None;
        }
        self.dock.preview(dock, point, &self.palette, self.locale())
    }

    fn settings(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        Some(settings_panel(
            &self.settings_panel(),
            &self.palette,
            metrics,
            self.locale(),
        ))
    }

    fn window_names(&self) -> WindowNames {
        let locale = self.locale();
        WindowNames {
            settings: locale.pick("Ajustes de Refined Windows", "Refined Windows settings"),
            clock: locale.pick("Notificaciones y calendario", "Notifications and calendar"),
            tray: locale.pick("Iconos de la bandeja", "Tray icons"),
            sound: locale.pick("Sonido", "Sound"),
            connections: locale.pick("Conexiones", "Connections"),
            start: locale.pick("Menú de inicio", "Start menu"),
            dock_menu: locale.pick("Opciones de la app", "App options"),
            band_menu: locale.pick("Opciones de la barra de tareas", "Taskbar options"),
            preview: locale.pick("Vista previa", "Preview"),
            switch: locale.pick("interruptor", "switch"),
        }
    }

    fn shown_changed(&mut self, shown: bool) {
        if self.own_taskbar.shown == shown {
            return;
        }
        self.own_taskbar.shown = shown;
        self.tell_taskbar_reader();
    }

    fn pills_in_sight(&mut self, bar_in_sight: bool, in_sight: &[bool]) {
        let main_bar_unseen = !bar_in_sight;
        if self.own_taskbar.main_bar_unseen != main_bar_unseen {
            self.own_taskbar.main_bar_unseen = main_bar_unseen;
            self.tell_taskbar_reader();
            if let Some(demand) = &self.demand {
                demand.set_main_bar_seen(!main_bar_unseen);
            }
        }
        let in_sight = in_sight.get(SYSTEM_PILL).copied().unwrap_or_default();
        if in_sight && !self.system_in_sight && self.usage.is_some() {
            self.system.start_over();
            self.sampled_at = Some(Instant::now());
        }
        self.system_in_sight = in_sight;
    }

    fn tray(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        let reading = self.taskbar_reader.as_ref()?.latest();
        (!reading.tray.is_empty())
            .then(|| tray_panel(&reading.tray, &self.palette, metrics, self.locale()))
    }

    fn sound(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        let locale = self.locale();
        let sound = self.sound.as_mut()?;
        let outputs_open = sound.outputs_open();
        let reading = sound.reading();
        let main = reading.main?;
        Some(sound_panel(
            &reading,
            main,
            outputs_open,
            &self.palette,
            metrics,
            locale,
        ))
    }

    fn sound_panel_shown(&mut self, shown: bool) {
        if let Some(sound) = self.sound.as_mut() {
            sound.panel_shown(shown);
        }
    }

    fn connections(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        let locale = self.locale();
        let connections = self.connections.as_mut()?;
        let reading = connections.reading();
        Some(connections_panel(
            &reading,
            connections.view(),
            &self.palette,
            metrics,
            locale,
        ))
    }

    fn connections_panel_shown(&mut self, shown: bool) {
        if let Some(connections) = self.connections.as_mut() {
            connections.watch(shown);
        }
    }

    fn clock_panel(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene> {
        if !self.settings.own_taskbar {
            return None;
        }
        let today = to_local(self.clock.now())?;
        self.clock_panel.follow_today(today.year(), today.month());
        let locale = self.locale();
        let notices = match self.notifications.as_mut() {
            None => Notices::Off,
            Some(watcher) => {
                let _latest = watcher.list();
                if watcher.is_denied() {
                    Notices::Denied
                } else {
                    watcher
                        .list()
                        .map_or(Notices::Reading, |list| Notices::List {
                            notifications: &list.notifications,
                            icons: &list.icons,
                        })
                }
            }
        };
        let (scene, list) = clock_panel(
            &ClockPanel {
                notices,
                open_apps: &self.clock_panel.open_apps,
                scrolled: self.clock_panel.list.scrolled,
                today,
                months_away: self.clock_panel.months_away,
                show_calendar: self.settings.show_calendar,
                room,
            },
            |notification| {
                to_local(notification.at).map_or_default(|at| format::moment(today, at, locale))
            },
            &self.palette,
            metrics,
            locale,
        );
        self.clock_panel.list = list;
        Some(scene)
    }

    fn has_start_menu(&self) -> bool {
        self.settings.own_taskbar && self.start_menu.can_load()
    }

    fn start_menu(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene> {
        self.take_start_loaded();
        let state = &self.start_menu;
        let is_in_taskbar = match &state.menu {
            Some(StartMenu::App(id)) => state
                .app(id)
                .is_some_and(|app| self.dock.has_pinned(&app.window_source())),
            _ => false,
        };
        let user = std::env::var("USERNAME").unwrap_or_default();
        let drawn = start_panel(
            &StartPanel {
                state,
                pins: self.settings.start_pins.as_deref().unwrap_or_default(),
                show_recent: self.settings.show_recent_files,
                is_in_taskbar,
                user: &user,
                today: to_local(self.clock.now())?,
                room,
                locale: self.locale(),
            },
            &self.palette,
            metrics,
        );
        self.start_menu.list = drawn.list;
        self.start_menu.load_icons(drawn.missing_icons);
        Some(drawn.scene)
    }

    fn start_menu_shown(&mut self, shown: bool) {
        if shown {
            self.start_menu.ask_again();
        } else {
            let pins = self.settings.start_pins.as_deref().unwrap_or_default();
            self.start_menu.closed(pins);
        }
    }

    fn typed(&mut self, edit: &TextEdit) {
        self.start_menu.typed(edit);
    }

    fn step_back_in_start(&mut self) -> bool {
        self.start_menu.step_back()
    }

    fn focused(&mut self, action: &Action) {
        self.start_menu.reveal(action);
        self.clock_panel.reveal(action);
    }

    fn clock_changed(&mut self) {
        if let Some(demand) = &self.demand {
            demand.clock_changed();
        }
    }

    fn windows_settings_changed(&mut self) -> bool {
        let locale = Locale::of_windows();
        std::mem::replace(&mut self.windows_locale, locale) != locale
    }

    fn act(&mut self, action: &Action) {
        if let Action::Dock(command) = action {
            match command {
                DockCommand::Pin(app) => self.pin(app),
                DockCommand::Unpin(app) => self.unpin(app),
                DockCommand::Reorder { dock, moved, onto } => self.reorder(*dock, moved, onto),
                _ if self.pressed_in_windows_taskbar(command) => {}
                _ => self.dock.run(command),
            }
            return;
        }
        if let Action::Media(command) = action {
            if let Some(media) = &self.media {
                media.send(*command);
            }
            return;
        }
        if let Action::Tray(command) = action {
            if let Some(reader) = &self.taskbar_reader {
                reader.act(command.gesture, TrayKey(command.icon.clone()));
            }
            return;
        }
        if let Action::Notifications(command) = action {
            self.act_on_notifications(command);
            return;
        }
        if let Action::Start(command) = action {
            self.act_on_start(command);
            return;
        }
        if let Action::ClockPanel(command) = action {
            self.act_on_clock_panel(command);
            return;
        }
        let preference = match action {
            Action::Toggle(preference) => preference,
            Action::SetLevel(level, percent) => {
                self.set_level(level, *percent);
                return;
            }
            Action::StepLevel(level, step) => {
                self.step_level(level, *step);
                return;
            }
            Action::Connections(command) => {
                if let Some(connections) = self.connections.as_mut() {
                    connections.run(*command);
                }
                return;
            }
            Action::Sound(command) => {
                if let Some(sound) = self.sound.as_mut() {
                    sound.run(command);
                }
                return;
            }
            _ => return,
        };
        match *preference {
            Preference::StartWithWindows => {
                self.settings.start_with_windows =
                    !self.settings.start_with_windows || self.startup_blocked();
            }
            Preference::UsageAlerts => self.settings.usage_alerts = !self.settings.usage_alerts,
            Preference::OwnTaskbar => {
                self.settings.own_taskbar = !self.settings.own_taskbar;
                if self.settings.own_taskbar {
                    self.guard.start_by_hand();
                }
                self.watch_notifications_if_counted();
                self.read_taskbar_if_replaced();
                self.follow_sound_if_replaced();
                self.follow_connections_if_replaced();
                self.load_start_if_replaced();
            }
            Preference::TaskbarIslands => {
                self.settings.taskbar_islands = !self.settings.taskbar_islands;
            }
            Preference::CountNotifications => {
                self.settings.count_notifications = !self.settings.count_notifications;
                self.watch_notifications_if_counted();
            }
            Preference::ShowRecentFiles => {
                self.settings.show_recent_files = !self.settings.show_recent_files;
                self.start_menu.set_recent_wanted(
                    self.settings.show_recent_files && self.settings.own_taskbar,
                );
            }
            Preference::Language => self.settings.language = self.settings.language.next(),
            Preference::ShowPill(pill) => {
                if let Some(&PillText { id, .. }) =
                    PILL_SWITCHES.iter().find(|text| text.pill == pill)
                {
                    let shown = self.settings.shows_pill(id);
                    self.settings.set_pill_shown(id, !shown);
                }
                self.watch_media_if_shown();
            }
        }
        self.save_settings();
    }

    fn color_mode_changed(&mut self, mode: ColorMode) {
        self.palette = Palette::for_mode(mode);
    }

    fn hotkey_recording(&mut self, recording: bool) {
        if recording {
            self.hotkey_state = HotkeyState::Recording;
        } else if self.hotkey_state == HotkeyState::Recording {
            self.hotkey_state = HotkeyState::Idle;
        }
    }

    fn panel_closed(&mut self) {
        self.clock_panel = ClockPanelState::default();
        self.open_pill = None;
        if let Some(demand) = &self.demand {
            demand.set_limits_panel_open(false);
        }
    }

    fn panel_opened(&mut self, pill: Option<usize>, elapsed: std::time::Duration) {
        self.open_pill = pill;
        if let Some(demand) = &self.demand {
            demand.set_limits_panel_open(pill == Some(LIMITS_PILL));
        }
        let Some(path) = self.timings_path.clone() else {
            return;
        };
        let name = pill
            .and_then(|pill| PILL_SWITCHES.iter().find(|text| text.pill == pill))
            .map_or("settings", |text| text.id);
        let line = format!("panel_open_ms {name} {}\n", elapsed.as_millis());
        let _writer = std::thread::Builder::new()
            .name("timings".to_owned())
            .spawn(move || {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _written = file.write_all(line.as_bytes());
                }
            });
    }

    fn hotkey_changed(&mut self, hotkey: Hotkey, registered: bool) {
        if !registered {
            if self.hotkey_state != HotkeyState::Recording {
                self.warn_about_hotkey(hotkey);
            }
            self.hotkey_state = HotkeyState::Failed(format::hotkey(hotkey, self.locale()));
            return;
        }
        self.hotkey_state = HotkeyState::Idle;
        let text = hotkey.to_string();
        if self.settings.hotkey != text {
            self.settings.hotkey = text;
            self.save_settings();
        }
    }

    fn panel(&mut self, pill: usize, metrics: &dyn TextMetrics) -> Option<Scene> {
        let now = self.clock.now();
        let local = to_local(now)?;
        match pill {
            LIMITS_PILL => {
                self.view
                    .limits_panel(now, local, &self.palette, metrics, self.locale())
            }
            GITHUB_PILL => {
                self.view
                    .github_panel(now, local, &self.palette, metrics, self.locale())
            }
            SYSTEM_PILL => self.usage.as_ref().map(|usage| {
                system_panel(
                    &system_scenes::panel(usage, &self.palette, self.locale()),
                    &self.palette,
                    metrics,
                    self.locale(),
                )
            }),
            MEDIA_PILL => self.now_playing().map(|playing| {
                media_panel(
                    &media_scenes::track(&playing),
                    &self.palette,
                    metrics,
                    self.locale(),
                )
            }),
            _ => None,
        }
    }
}

fn launch(target: String) {
    refined_windows_shell::launch(move || Some(target));
}

fn advice_for(unanswered: &Unanswered, locale: Locale) -> String {
    match unanswered {
        Unanswered::Icon(name) => match locale.language {
            Language::Spanish => format!("{name}: si sigue igual, cierra y abre la aplicación."),
            Language::English => format!("{name}: if it stays like this, close and open the app."),
        },
        Unanswered::Button(button) => match button {
            SystemButton::Start => locale.pick(
                "Para abrir el menú de inicio, pulsa la tecla Windows.",
                "To open the Start menu, press the Windows key.",
            ),
            SystemButton::StartTools => locale.pick(
                "Para abrir el menú de herramientas, pulsa Win + X.",
                "To open the tools menu, press Win + X.",
            ),
            SystemButton::QuickSettings => locale.pick(
                "Para abrir los ajustes rápidos, pulsa Win + A.",
                "To open the quick settings, press Win + A.",
            ),
            SystemButton::Clock => locale.pick(
                "Para abrir las notificaciones, pulsa Win + N.",
                "To open the notifications, press Win + N.",
            ),
        }
        .to_owned(),
    }
}

fn problems(
    report: SaveReport,
    no_guard: bool,
    broken_file: bool,
    locale: Locale,
) -> Vec<&'static str> {
    let unsaved = (!report.saved).then_some(locale.pick(
        "No se han podido guardar los ajustes",
        "The settings could not be saved",
    ));
    let startup = (!report.startup_applied).then_some(locale.pick(
        "No se ha podido cambiar el inicio con Windows",
        "Starting with Windows could not be changed",
    ));
    let taskbar = no_guard.then_some(locale.pick(
        "No se ha podido activar la barra de tareas propia",
        "The Windows taskbar could not be replaced",
    ));
    let broken = broken_file.then_some(locale.pick(
        "El archivo de ajustes tenía errores",
        "The settings file had errors",
    ));
    unsaved
        .into_iter()
        .chain(startup)
        .chain(taskbar)
        .chain(broken)
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct View {
    codex: Option<Reading<UsageLimits>>,
    codex_plan: Option<String>,
    claude: Option<Reading<UsageLimits>>,
    github: Option<Reading<GitHubSnapshot>>,
    codex_failure: Option<Cause>,
    claude_failure: Option<Cause>,
    github_failure: Option<Cause>,
}

impl View {
    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Codex(reading) => {
                self.codex = Some(reading);
                self.codex_failure = None;
            }
            Update::CodexPlan(plan) => self.codex_plan = plan,
            Update::Claude(reading) => {
                self.claude = Some(reading);
                self.claude_failure = None;
            }
            Update::GitHub(reading) => {
                self.github = Some(reading);
                self.github_failure = None;
            }
            Update::GitHubAccountChanged => self.github = None,
            Update::Failed(Source::Codex, cause) => self.codex_failure = Some(cause),
            Update::Failed(Source::Claude, cause) => self.claude_failure = Some(cause),
            Update::Failed(Source::GitHub, cause) => {
                if cause == Cause::NotSignedIn {
                    self.github = None;
                }
                self.github_failure = Some(cause);
            }
        }
    }

    fn missing_data(&self, pill: usize, locale: Locale) -> Vec<String> {
        match pill {
            GITHUB_PILL if self.github.is_none() => self
                .github_failure
                .map(|cause| {
                    format!(
                        "{}: {}",
                        locale.pick("Sin datos", "No data"),
                        cause.text(Source::GitHub, locale)
                    )
                })
                .into_iter()
                .collect(),
            LIMITS_PILL if self.codex.is_none() && self.claude.is_none() => [
                (self.codex_failure, Source::Codex),
                (self.claude_failure, Source::Claude),
            ]
            .into_iter()
            .filter_map(|(failure, source)| Some(failure?.text(source, locale).to_owned()))
            .collect(),
            _ => Vec::new(),
        }
    }

    fn limits_pill(
        &self,
        now: Timestamp,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<PillView> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let gauges = [
            gauge(
                "Codex",
                self.codex.as_ref(),
                Source::Codex,
                now,
                palette,
                locale,
            ),
            gauge(
                "Claude",
                self.claude.as_ref(),
                Source::Claude,
                now,
                palette,
                locale,
            ),
        ];
        Some(PillView {
            scene: limits_pill(&gauges, palette, metrics),
            name: limits_name(&gauges, locale),
        })
    }

    fn limits_panel(
        &self,
        now: Timestamp,
        local: LocalDateTime,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<Scene> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let sections = [
            ServiceSection {
                name: "Codex",
                plan: self.codex_plan.as_ref().map(|plan| match locale.language {
                    Language::Spanish => format!("plan {plan}"),
                    Language::English => format!("{plan} plan"),
                }),
                windows: window_rows(self.codex.as_ref(), now, local, palette, locale),
                note: service_note(
                    self.codex.as_ref(),
                    Source::Codex,
                    self.codex_failure,
                    now,
                    local,
                    locale,
                ),
            },
            ServiceSection {
                name: "Claude Code",
                plan: None,
                windows: window_rows(self.claude.as_ref(), now, local, palette, locale),
                note: service_note(
                    self.claude.as_ref(),
                    Source::Claude,
                    self.claude_failure,
                    now,
                    local,
                    locale,
                ),
            },
        ];
        Some(limits_panel(&sections, palette, metrics, locale))
    }

    fn github_panel(
        &self,
        now: Timestamp,
        local: LocalDateTime,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<Scene> {
        let reading = self.github.as_ref()?;
        let snapshot = &reading.value;
        let stale = reading.freshness(Source::GitHub, now) == Freshness::Stale;
        let failure = self
            .github_failure
            .map(|cause| cause.text(Source::GitHub, locale));
        let read = format::last_read_github(
            local,
            to_local(reading.read_at)?,
            reading.age(now),
            failure,
            locale,
        );
        let partial = !snapshot.warnings.is_empty();
        let scope = if partial {
            locale.pick(" · datos incompletos", " · incomplete data")
        } else {
            ""
        };
        let month = month_of(reading);
        let profile = format!("https://github.com/{}", snapshot.login);
        let panel = GitHubPanel {
            status: format!("{}{scope} · {read}", snapshot.login),
            status_warning: stale || partial,
            tiles: vec![
                tile(
                    snapshot.calendar.total,
                    locale
                        .pick("contribuciones en un año", "contributions in a year")
                        .to_owned(),
                    &profile,
                    false,
                ),
                tile(
                    snapshot.month_commits.total,
                    format::commits_this_month(snapshot.month_commits.total, month, locale),
                    &profile,
                    false,
                ),
                tile(
                    snapshot.authored_pull_requests.total,
                    format::open_pull_requests(snapshot.authored_pull_requests.total, locale),
                    PULLS_URL,
                    false,
                ),
                tile(
                    snapshot.review_requests.total,
                    format::pending_reviews(snapshot.review_requests.total, locale),
                    REVIEWS_URL,
                    snapshot.review_requests.total > 0,
                ),
            ],
            weeks: snapshot.calendar.weeks.iter().map(week_slots).collect(),
            months: month_starts(&snapshot.calendar.weeks, locale),
            left_lists: vec![
                pull_request_list(
                    locale.pick("Pendientes de tu revisión", "Waiting for your review"),
                    &snapshot.review_requests,
                    REVIEWS_URL,
                    now,
                    |_| (palette.amber, None),
                    locale,
                ),
                pull_request_list(
                    locale.pick("Tus PRs abiertas", "Your open PRs"),
                    &snapshot.authored_pull_requests,
                    PULLS_URL,
                    now,
                    |pull| {
                        (
                            check_color(pull.checks, palette),
                            check_text(pull.checks, locale),
                        )
                    },
                    locale,
                ),
            ],
            right_lists: vec![
                failure_list(snapshot, now, palette, locale),
                last_run_list(snapshot, now, palette, locale),
            ],
            month,
            repositories: snapshot
                .month_commits
                .top_repositories
                .iter()
                .map(|repository| RepositoryBar {
                    name: repository.repository.clone(),
                    commits: repository.commits,
                    url: format!("https://github.com/{}", repository.repository),
                })
                .collect(),
        };
        Some(github_panel(&panel, palette, metrics, locale))
    }

    fn github_pill(
        &self,
        now: Timestamp,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<PillView> {
        let reading = self.github.as_ref()?;
        let snapshot = &reading.value;
        let stale = reading.freshness(Source::GitHub, now) == Freshness::Stale;
        let failure = self.github_failure.filter(|_| stale);
        let month = month_of(reading);
        let count = snapshot.month_commits.total.to_string();
        let caption = match failure {
            Some(cause @ Cause::Offline) => format!(
                "{}, {}",
                cause.text(Source::GitHub, locale),
                format::data_age(reading.age(now), locale)
            ),
            Some(_) => format::data_age(reading.age(now), locale),
            None => format::commits_this_month_short(snapshot.month_commits.total, month, locale),
        };
        let pill = ActivityPill {
            weeks: if failure.is_some() {
                Vec::new()
            } else {
                last_weeks(snapshot)
            },
            count: count.clone(),
            caption,
            dot: attention_dot(snapshot, palette),
            dimmed: stale,
        };
        Some(PillView {
            scene: github_pill(&pill, palette, metrics),
            name: format!(
                "{}: {count} {}",
                locale.pick("Actividad en GitHub", "GitHub activity"),
                format::commits_this_month(snapshot.month_commits.total, month, locale)
            ),
        })
    }
}

fn gauge(
    name: &'static str,
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    now: Timestamp,
    palette: &Palette,
    locale: Locale,
) -> Gauge {
    let window = reading.and_then(|reading| reading.value.short.or(reading.value.weekly));
    let (Some(reading), Some(window)) = (reading, window) else {
        return Gauge {
            name,
            value: locale.pick("sin datos", "no data").to_owned(),
            fraction: None,
            color: TRANSPARENT,
            stale: false,
        };
    };
    let state = window.state_at(now);
    let shown = state.shown_percent().value();
    Gauge {
        name,
        value: format::percent(shown),
        fraction: Some(percent_fraction(shown)),
        color: palette.level(state.level()),
        stale: reading.freshness(source, now) == Freshness::Stale
            || state.is_pending_confirmation(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a percent between 0 and 100 fits in f32 without meaningful loss"
)]
pub(crate) fn percent_fraction(percent: f64) -> f32 {
    (percent / 100.0) as f32
}

fn limits_name(gauges: &[Gauge], locale: Locale) -> String {
    let parts: Vec<String> = gauges
        .iter()
        .map(|gauge| match gauge.fraction {
            None => format!("{} {}", gauge.name, locale.pick("sin datos", "no data")),
            Some(_) if gauge.stale => format!(
                "{} {} {}",
                gauge.name,
                gauge.value.trim_end_matches('%'),
                locale.pick("por ciento, dato desactualizado", "percent, outdated")
            ),
            Some(_) => format!(
                "{} {} {}",
                gauge.name,
                gauge.value.trim_end_matches('%'),
                locale.pick("por ciento", "percent")
            ),
        })
        .collect();
    format!(
        "{}: {}",
        locale.pick("Límites de uso", "Usage limits"),
        parts.join(", ")
    )
}

fn window_rows(
    reading: Option<&Reading<UsageLimits>>,
    now: Timestamp,
    local: LocalDateTime,
    palette: &Palette,
    locale: Locale,
) -> Vec<WindowRow> {
    let Some(reading) = reading else {
        return Vec::new();
    };
    let short = reading
        .value
        .short
        .map(|window| (short_label(&window, locale), window));
    let weekly = reading
        .value
        .weekly
        .map(|window| (long_label(&window, locale), window));
    short
        .into_iter()
        .chain(weekly)
        .map(|(label, window)| window_row(label, &window, now, local, palette, locale))
        .collect()
}

fn short_label(window: &UsageWindow, locale: Locale) -> &'static str {
    if window.length == FIVE_HOURS {
        locale.pick("Ventana de 5 horas", "5-hour window")
    } else {
        locale.pick("Ventana corta", "Short window")
    }
}

fn long_label(window: &UsageWindow, locale: Locale) -> &'static str {
    let days = (window.length + HALF_DAY).as_secs() / DAY.as_secs();
    if days == 7 {
        locale.pick("Semana", "Week")
    } else {
        locale.pick("Ventana larga", "Long window")
    }
}

fn window_row(
    label: &'static str,
    window: &UsageWindow,
    now: Timestamp,
    local: LocalDateTime,
    palette: &Palette,
    locale: Locale,
) -> WindowRow {
    let state = window.state_at(now);
    let shown = state.shown_percent().value();
    let reset = match (state, window.resets_at.and_then(to_local)) {
        (WindowState::Active { time_left, .. }, Some(reset)) => {
            format::reset_text(local, reset, time_left, locale)
        }
        (WindowState::Active { .. }, None) => String::new(),
        (WindowState::Undated { used }, _) if used == Percent::ZERO => {
            locale.pick("Sin uso todavía", "Not used yet").to_owned()
        }
        (WindowState::Undated { .. }, _) => locale
            .pick("Sin hora de reinicio", "No reset time")
            .to_owned(),
        (WindowState::Expired, _) => locale
            .pick(
                "Reiniciada, pendiente de confirmar",
                "Reset, waiting for confirmation",
            )
            .to_owned(),
    };
    WindowRow {
        label,
        percent: format::percent(shown),
        fraction: percent_fraction(shown),
        color: palette.level(state.level()),
        reset,
    }
}

fn month_of(reading: &Reading<GitHubSnapshot>) -> u8 {
    calendar_date(reading.read_at).month()
}

fn service_note(
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    failure: Option<Cause>,
    now: Timestamp,
    local: LocalDateTime,
    locale: Locale,
) -> Option<Note> {
    let detail = failure
        .map(|cause| cause.text(source, locale))
        .or_else(|| {
            (source == Source::Claude).then_some(locale.pick(
                "Llegan desde Claude Code o la app de Claude",
                "They come from Claude Code or the Claude app",
            ))
        })
        .map(str::to_owned);
    let Some(reading) = reading else {
        return Some(Note {
            text: locale.pick("Sin datos todavía", "No data yet").to_owned(),
            detail,
            warning: false,
        });
    };
    let fresh = reading.freshness(source, now) != Freshness::Stale;
    let read_at = to_local(reading.read_at)?;
    Some(Note {
        text: format::updated_text(local, read_at, reading.age(now), fresh, locale),
        detail: detail.filter(|_| !fresh),
        warning: !fresh,
    })
}

fn last_weeks(snapshot: &GitHubSnapshot) -> Vec<[Option<u32>; 7]> {
    let weeks = &snapshot.calendar.weeks;
    weeks[weeks.len().saturating_sub(MINI_GRID_WEEKS)..]
        .iter()
        .map(week_slots)
        .collect()
}

fn week_slots(week: &ContributionWeek) -> [Option<u32>; 7] {
    let mut days = [None; 7];
    for day in &week.days {
        let days_since_epoch = day
            .date
            .start_utc()
            .unix_seconds()
            .div_euclid(SECONDS_PER_DAY);
        let sunday_first = (days_since_epoch + EPOCH_WEEKDAY_FROM_SUNDAY).rem_euclid(7);
        if let Some(slot) = usize::try_from(sunday_first)
            .ok()
            .and_then(|index| days.get_mut(index))
        {
            *slot = Some(day.count);
        }
    }
    days
}

fn month_starts(weeks: &[ContributionWeek], locale: Locale) -> Vec<MonthStart> {
    let mut starts: Vec<MonthStart> = Vec::new();
    let mut previous = None;
    for (index, week) in weeks.iter().enumerate() {
        let Some(first) = week.days.first() else {
            continue;
        };
        let month = first.date.month();
        if previous != Some(month) {
            starts.push(MonthStart {
                week: index,
                label: format::month_label(month, locale),
            });
            previous = Some(month);
        }
    }
    if let [first, second, ..] = starts.as_slice()
        && second.week - first.week < MIN_WEEKS_FOR_FIRST_MONTH
    {
        starts.remove(0);
    }
    starts
}

fn tile(value: u32, caption: String, url: &str, highlight: bool) -> Tile {
    Tile {
        value: value.to_string(),
        caption,
        url: url.to_owned(),
        highlight,
    }
}

fn pull_request_list(
    title: &'static str,
    list: &PullRequestList,
    all_url: &str,
    now: Timestamp,
    mark: impl Fn(&PullRequest) -> (Color, Option<&'static str>),
    locale: Locale,
) -> RowList {
    let rows: Vec<Row> = list
        .items
        .iter()
        .take(MAX_ROWS)
        .map(|pull| {
            let (dot, checks) = mark(pull);
            Row {
                title: pull.title.clone(),
                meta: pull_request_meta(pull, checks, now, locale),
                dot,
                url: pull.url.clone(),
            }
        })
        .collect();
    let shown = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    RowList {
        title: title.to_owned(),
        more: (list.total > shown).then(|| Row {
            title: match locale.language {
                Language::Spanish => format!("Ver las {} en GitHub", list.total),
                Language::English => format!("See all {} on GitHub", list.total),
            },
            meta: String::new(),
            dot: TRANSPARENT,
            url: all_url.to_owned(),
        }),
        rows,
        empty: locale.pick("Ninguna", "None"),
    }
}

fn pull_request_meta(
    pull: &PullRequest,
    checks: Option<&str>,
    now: Timestamp,
    locale: Locale,
) -> String {
    let updated = pull
        .updated_at
        .map(|at| format::ago(now.elapsed_since(Timestamp::from_unix_seconds(at)), locale));
    [
        Some(format!("{} #{}", pull.repository, pull.number)),
        checks.map(str::to_owned),
        updated,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn failure_list(
    snapshot: &GitHubSnapshot,
    now: Timestamp,
    palette: &Palette,
    locale: Locale,
) -> RowList {
    let runs: Vec<Row> = snapshot
        .actions
        .failed_runs
        .iter()
        .take(MAX_ROWS)
        .map(|run| Row {
            title: run.workflow.clone(),
            meta: run_meta(run, now, locale),
            dot: palette.red,
            url: run.url.clone(),
        })
        .collect();
    let failed = if runs.is_empty() {
        snapshot.failing_default_branches().count()
    } else {
        snapshot.actions.failed_runs.len()
    };
    let rows = if runs.is_empty() {
        snapshot
            .failing_default_branches()
            .take(MAX_ROWS)
            .map(|branch| Row {
                title: branch.repository.clone(),
                meta: format!("{} {}", locale.pick("falló en", "failed on"), branch.branch),
                dot: palette.red,
                url: format!("{}/actions", branch.repository_url),
            })
            .collect()
    } else {
        runs
    };
    let title = locale.pick("GitHub Actions fallidas", "Failed GitHub Actions");
    RowList {
        title: if failed > rows.len() {
            format!(
                "{title}: {} {} {failed}",
                rows.len(),
                locale.pick("de", "of")
            )
        } else {
            title.to_owned()
        },
        rows,
        empty: none_in_recent_repositories(locale),
        more: None,
    }
}

const fn none_in_recent_repositories(locale: Locale) -> &'static str {
    locale.pick(
        "Ninguna en los últimos commits",
        "None in the latest commits",
    )
}

fn last_run_list(
    snapshot: &GitHubSnapshot,
    now: Timestamp,
    palette: &Palette,
    locale: Locale,
) -> RowList {
    RowList {
        title: locale.pick("Última ejecución", "Latest run").to_owned(),
        rows: snapshot
            .actions
            .latest_run
            .iter()
            .map(|run| Row {
                title: run.workflow.clone(),
                meta: run_meta(run, now, locale),
                dot: conclusion_color(run.conclusion, palette),
                url: run.url.clone(),
            })
            .collect(),
        empty: none_in_recent_repositories(locale),
        more: None,
    }
}

fn run_meta(run: &WorkflowRun, now: Timestamp, locale: Locale) -> String {
    let when = format::ago(
        now.elapsed_since(Timestamp::from_unix_seconds(run.updated_at)),
        locale,
    );
    let outcome = match run.conclusion {
        RunConclusion::Success => locale.pick("correcta", "passed"),
        RunConclusion::Failure => locale.pick("falló", "failed"),
        RunConclusion::Cancelled => locale.pick("cancelada", "cancelled"),
        RunConclusion::Skipped => locale.pick("omitida", "skipped"),
        RunConclusion::InProgress => locale.pick("en curso", "in progress"),
        RunConclusion::Other => locale.pick("terminada", "finished"),
    };
    let failed_job = run
        .failed_job
        .as_ref()
        .filter(|_| run.conclusion == RunConclusion::Failure);
    let job = failed_job.map_or_else(String::new, |job| {
        format!(" {} {job}", locale.pick("en", "in"))
    });
    format!("{} · {outcome}{job} {when}", run.repository)
}

fn conclusion_color(conclusion: RunConclusion, palette: &Palette) -> Color {
    match conclusion {
        RunConclusion::Success => palette.mint,
        RunConclusion::Failure => palette.red,
        RunConclusion::InProgress => palette.amber,
        RunConclusion::Cancelled | RunConclusion::Skipped | RunConclusion::Other => {
            palette.ink(NO_CHECKS_ALPHA)
        }
    }
}

fn check_color(checks: CheckState, palette: &Palette) -> Color {
    match checks {
        CheckState::Success => palette.mint,
        CheckState::Failure => palette.red,
        CheckState::Pending => palette.amber,
        CheckState::NoChecks => palette.ink(NO_CHECKS_ALPHA),
    }
}

const fn check_text(checks: CheckState, locale: Locale) -> Option<&'static str> {
    match checks {
        CheckState::Failure => Some(locale.pick("checks fallidos", "checks failed")),
        CheckState::Pending => Some(locale.pick("checks en curso", "checks running")),
        CheckState::Success | CheckState::NoChecks => None,
    }
}

fn attention_dot(snapshot: &GitHubSnapshot, palette: &Palette) -> Option<Color> {
    if snapshot
        .default_branches
        .iter()
        .any(|branch| branch.checks == CheckState::Failure)
    {
        Some(palette.red)
    } else if snapshot.review_requests.total > 0 {
        Some(palette.amber)
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use refined_windows_core::scene::Shape;
    use refined_windows_sources::github::{
        ActionsSummary, CalendarDate, ContributionCalendar, MonthCommits,
    };

    use super::*;
    use crate::dock_loader::Loaded;
    use crate::language::LanguageChoice;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;

    const NOW: i64 = 1_900_000_000;

    fn now() -> Timestamp {
        Timestamp::from_unix_seconds(NOW)
    }

    fn limits(used: f64, resets_in: i64, read_ago: i64) -> Reading<UsageLimits> {
        let window = UsageWindow {
            used: Percent::new(used).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(NOW + resets_in)),
        };
        Reading::new(
            UsageLimits {
                short: Some(window),
                weekly: None,
            },
            Timestamp::from_unix_seconds(NOW - read_ago),
        )
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn panel(view: &View, locale: Locale) -> Vec<String> {
        let local = to_local(now()).expect("local time");
        texts(
            &view
                .limits_panel(now(), local, &Palette::dark(), &FixedWidthText, locale)
                .expect("panel"),
        )
    }

    #[test]
    fn nothing_known_shows_no_limits() {
        let view = View::default();
        assert_eq!(
            view.limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH),
            None
        );
        let local = to_local(now()).expect("local time");
        assert_eq!(
            view.limits_panel(now(), local, &Palette::dark(), &FixedWidthText, SPANISH),
            None
        );
    }

    #[test]
    fn the_pill_names_both_services_for_screen_readers() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(93.6, 600, 30)));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert_eq!(
            pill.name,
            "Límites de uso: Codex 94 por ciento, Claude sin datos"
        );
    }

    #[test]
    fn every_text_of_the_usage_panels_has_an_english_version() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(93.6, 600, 30)));
        view.apply(Update::CodexPlan(Some("Plus".to_owned())));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, ENGLISH)
            .expect("pill");
        assert_eq!(pill.name, "Usage limits: Codex 94 percent, Claude no data");
        let shown = panel(&view, ENGLISH);
        for text in [
            "Usage limits",
            "Plus plan",
            "5-hour window",
            "No data yet",
            "They come from Claude Code or the Claude app",
        ] {
            assert!(shown.contains(&text.to_owned()), "{text}: {shown:?}");
        }
    }

    #[test]
    fn the_language_changes_with_the_setting_and_is_saved() {
        let (mut presenter, saved) = presenter();
        let title = |presenter: &mut AppPresenter<FixedClock>| {
            let scene = presenter.settings(&FixedWidthText).expect("settings");
            texts(&scene).remove(0)
        };
        assert_eq!(title(&mut presenter), "Ajustes");
        for _ in 0..2 {
            presenter.act(&Action::Toggle(Preference::Language));
        }
        assert_eq!(title(&mut presenter), "Settings");
        assert_eq!(presenter.window_names().tray, "Tray icons");
        assert_eq!(
            saved.try_iter().last().expect("saved").language,
            LanguageChoice::English
        );
    }

    #[test]
    fn an_expired_window_shows_zero_pending_confirmation() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(94.0, -60, 30)));
        let shown = panel(&view, SPANISH);
        assert!(shown.contains(&"0%".to_owned()));
        assert!(shown.contains(&"Reiniciada, pendiente de confirmar".to_owned()));
    }

    #[test]
    fn a_window_without_a_reset_time_is_not_replaced_by_the_weekly_one() {
        let mut reading = limits(0.0, 600, 30);
        reading.value.weekly = reading.value.short.map(|window| UsageWindow {
            used: Percent::new(60.0).expect("finite"),
            ..window
        });
        reading.value.short = reading.value.short.map(|window| UsageWindow {
            resets_at: None,
            ..window
        });
        let mut view = View::default();
        view.apply(Update::Claude(reading));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert_eq!(
            pill.name,
            "Límites de uso: Codex sin datos, Claude 0 por ciento"
        );
        assert!(panel(&view, SPANISH).contains(&"Sin uso todavía".to_owned()));
    }

    #[test]
    fn only_a_window_of_seven_days_is_called_a_week() {
        let window = |minutes| UsageWindow {
            used: Percent::ZERO,
            length: Duration::from_mins(minutes),
            resets_at: None,
        };
        assert_eq!(long_label(&window(10_080), SPANISH), "Semana");
        assert_eq!(long_label(&window(10_079), SPANISH), "Semana");
        assert_eq!(long_label(&window(43_200), SPANISH), "Ventana larga");
    }

    #[test]
    fn the_codex_plan_appears_next_to_its_name() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        view.apply(Update::CodexPlan(Some("Plus".to_owned())));
        assert!(panel(&view, SPANISH).contains(&"plan Plus".to_owned()));
    }

    #[test]
    fn old_data_is_flagged_in_the_pill_and_the_panel() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 6000, 3 * 60 * 60)));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert!(pill.name.contains("dato desactualizado"));
        assert!(
            panel(&view, SPANISH)
                .iter()
                .any(|text| text.starts_with("Sin datos nuevos desde"))
        );
    }

    fn week(dates: &[(i64, u8, u8)]) -> ContributionWeek {
        ContributionWeek {
            days: dates
                .iter()
                .map(
                    |&(year, month, day)| refined_windows_sources::github::ContributionDay {
                        date: CalendarDate::new(year, month, day).expect("valid date"),
                        count: u32::from(day),
                    },
                )
                .collect(),
        }
    }

    #[test]
    fn days_land_on_their_weekday_row_with_sunday_first() {
        let partial = week(&[(2026, 12, 23), (2026, 12, 24), (2026, 12, 25)]);
        assert_eq!(
            week_slots(&partial),
            [None, None, None, Some(23), Some(24), Some(25), None]
        );
    }

    #[test]
    fn a_month_starting_too_close_to_the_first_label_replaces_it() {
        let weeks = [
            week(&[(2026, 11, 22)]),
            week(&[(2026, 11, 29)]),
            week(&[(2026, 12, 6)]),
            week(&[(2026, 12, 13)]),
            week(&[(2026, 12, 20)]),
            week(&[(2026, 12, 27)]),
            week(&[(2027, 1, 3)]),
        ];
        assert_eq!(
            month_starts(&weeks, SPANISH),
            vec![
                MonthStart {
                    week: 2,
                    label: "dic"
                },
                MonthStart {
                    week: 6,
                    label: "ene"
                },
            ]
        );
    }

    #[test]
    fn claude_without_data_explains_where_it_comes_from() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        assert!(
            panel(&view, SPANISH)
                .contains(&"Llegan desde Claude Code o la app de Claude".to_owned())
        );
    }

    #[test]
    fn a_failure_is_explained_only_while_the_data_is_old_or_missing() {
        let signed_out = "Inicia sesión en Codex con codex login".to_owned();
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 6000, 30)));
        view.apply(Update::Failed(Source::Codex, Cause::NotSignedIn));
        view.apply(Update::Failed(Source::Claude, Cause::NotInstalled));
        let shown = panel(&view, SPANISH);
        assert!(!shown.contains(&signed_out));
        assert!(shown.contains(&"No se ha encontrado Claude Code".to_owned()));

        view.apply(Update::Codex(limits(40.0, 6000, 3 * 60 * 60)));
        view.apply(Update::Failed(Source::Codex, Cause::NotSignedIn));
        assert!(panel(&view, SPANISH).contains(&signed_out));
    }

    const LAST_MINUTE_OF_2026_UTC: i64 = 1_798_761_540;

    fn github(read_at: i64, warnings: &[&str]) -> Reading<GitHubSnapshot> {
        Reading::new(snapshot(warnings), Timestamp::from_unix_seconds(read_at))
    }

    pub(crate) fn snapshot(warnings: &[&str]) -> GitHubSnapshot {
        let nothing = PullRequestList {
            total: 0,
            items: Vec::new(),
        };
        GitHubSnapshot {
            login: "ana-sample".to_owned(),
            calendar: ContributionCalendar {
                total: 0,
                weeks: Vec::new(),
            },
            month_commits: MonthCommits {
                total: 7,
                top_repositories: Vec::new(),
            },
            authored_pull_requests: nothing.clone(),
            review_requests: nothing,
            default_branches: Vec::new(),
            actions: ActionsSummary::default(),
            warnings: warnings.iter().map(|&text| text.to_owned()).collect(),
        }
    }

    fn github_texts(view: &View, at: i64) -> (Vec<String>, Vec<String>) {
        let now = Timestamp::from_unix_seconds(at);
        let local = to_local(now).expect("local time");
        let palette = Palette::dark();
        let pill = view
            .github_pill(now, &palette, &FixedWidthText, SPANISH)
            .expect("pill");
        let panel = view
            .github_panel(now, local, &palette, &FixedWidthText, SPANISH)
            .expect("panel");
        (texts(&pill.scene), texts(&panel))
    }

    #[test]
    fn commits_keep_the_month_they_were_read_in() {
        let mut view = View::default();
        view.apply(Update::GitHub(github(LAST_MINUTE_OF_2026_UTC, &[])));
        let two_days_later = LAST_MINUTE_OF_2026_UTC + 2 * SECONDS_PER_DAY;
        let (pill, panel) = github_texts(&view, two_days_later);
        assert!(pill.contains(&"commits en dic.".to_owned()));
        assert!(panel.contains(&"commits en diciembre".to_owned()));
        assert!(panel.contains(&"Repos con más commits en diciembre".to_owned()));
    }

    #[test]
    fn a_partial_github_answer_is_flagged() {
        let mut view = View::default();
        view.apply(Update::GitHub(github(NOW, &["protected by SAML"])));
        let (_, panel) = github_texts(&view, NOW);
        assert!(
            panel
                .iter()
                .any(|text| text.starts_with("ana-sample · datos incompletos · "))
        );
    }

    #[test]
    fn github_says_why_it_failed() {
        let mut view = View::default();
        view.apply(Update::GitHub(github(NOW, &[])));
        view.apply(Update::Failed(Source::GitHub, Cause::RateLimited));
        let (pill, panel) = github_texts(&view, NOW + 7_200);
        assert!(pill.contains(&"dato de hace 2 h".to_owned()));
        assert!(panel.contains(
            &"ana-sample · límite de consultas a GitHub alcanzado, dato de hace 2 h".to_owned()
        ));
        view.apply(Update::Failed(Source::GitHub, Cause::Offline));
        let (pill, _) = github_texts(&view, NOW + 7_200);
        assert!(pill.contains(&"sin conexión, dato de hace 2 h".to_owned()));
    }

    #[test]
    fn signing_out_of_github_takes_its_data_away() {
        let mut view = View::default();
        view.apply(Update::GitHub(github(NOW, &[])));
        view.apply(Update::Failed(Source::GitHub, Cause::NotSignedIn));
        let pill = view.github_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(pill, None);
        assert_eq!(
            view.missing_data(GITHUB_PILL, SPANISH),
            ["Sin datos: inicia sesión con gh auth login"]
        );
    }

    fn presenter() -> (AppPresenter<FixedClock>, Receiver<Settings>) {
        let (_updates, inbox) = std::sync::mpsc::channel();
        let (saver, written) = std::sync::mpsc::channel();
        let presenter = AppPresenter::new(
            inbox,
            FixedClock(now()),
            Settings::default(),
            saver,
            SPANISH,
        );
        (presenter, written)
    }

    struct FixedClock(Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    #[test]
    fn toggling_a_preference_saves_it() {
        let (mut presenter, saved) = presenter();
        presenter.act(&Action::Toggle(Preference::StartWithWindows));
        presenter.act(&Action::Toggle(Preference::ShowPill(GITHUB_PILL)));
        let last = saved.try_iter().last().expect("saved");
        assert!(last.start_with_windows);
        assert!(!last.shows_pill("github"));
        assert!(!presenter.shows(GITHUB_PILL));
        assert!(presenter.shows(LIMITS_PILL));
        let panel = presenter.settings_panel();
        assert_eq!(
            panel
                .pills
                .iter()
                .map(|pill| pill.shown)
                .collect::<Vec<_>>(),
            vec![false, true, true, true]
        );
    }

    #[test]
    fn a_startup_entry_disabled_in_windows_is_shown_as_off() {
        let (presenter, saved) = presenter();
        let mut presenter = presenter.with_startup_check(|| true);
        assert!(!presenter.settings_panel().startup_blocked);
        for _ in 0..2 {
            presenter.act(&Action::Toggle(Preference::StartWithWindows));
            assert!(saved.try_iter().last().expect("saved").start_with_windows);
            assert!(!presenter.settings_panel().start_with_windows);
            assert!(presenter.settings_panel().startup_blocked);
        }
        let mut presenter = presenter.with_startup_check(|| false);
        assert!(presenter.settings_panel().start_with_windows);
        presenter.act(&Action::Toggle(Preference::StartWithWindows));
        assert!(!saved.try_iter().last().expect("saved").start_with_windows);
    }

    #[test]
    fn a_failed_import_stays_pending_until_it_works() {
        let (mut presenter, saved) = presenter();
        presenter.settings.pinned_apps = Some(vec!["new.exe".to_owned()]);
        presenter.dock.accept(Loaded::ImportFailed);
        presenter.take_imported_pins();
        assert!(presenter.settings.windows_pins_pending);
        assert!(presenter.import_pins_at.is_some());

        let from_windows = vec!["old.lnk".to_owned()];
        presenter
            .dock
            .accept(Loaded::ImportedPins(from_windows, Vec::new()));
        presenter.take_imported_pins();
        let saved = saved.try_iter().last().expect("saved");
        assert!(!saved.windows_pins_pending);
        assert_eq!(
            saved.pinned_apps,
            Some(vec!["old.lnk".to_owned(), "new.exe".to_owned()])
        );
    }

    #[test]
    fn settings_explain_why_a_pill_without_data_is_missing() {
        let (mut presenter, _saved) = presenter();
        let notes = |presenter: &AppPresenter<FixedClock>, pill: usize| {
            presenter.settings_panel().pills[pill].notes.clone()
        };
        assert_eq!(notes(&presenter, GITHUB_PILL), Vec::<String>::new());
        for source in [Source::GitHub, Source::Codex, Source::Claude] {
            presenter
                .view
                .apply(Update::Failed(source, Cause::NotInstalled));
        }
        assert_eq!(
            notes(&presenter, GITHUB_PILL),
            ["Sin datos: falta GitHub CLI (gh)"]
        );
        assert_eq!(
            notes(&presenter, LIMITS_PILL),
            [
                "No se ha encontrado Codex",
                "No se ha encontrado Claude Code"
            ]
        );
        presenter.view.apply(Update::GitHub(github(NOW, &[])));
        assert_eq!(notes(&presenter, GITHUB_PILL), Vec::<String>::new());
        presenter.act(&Action::Toggle(Preference::ShowPill(LIMITS_PILL)));
        assert_eq!(notes(&presenter, LIMITS_PILL), Vec::<String>::new());
    }

    #[test]
    fn the_failed_actions_title_says_how_many_are_hidden() {
        let mut snapshot = github(NOW, &[]).value;
        let run = WorkflowRun {
            workflow: "Checks".to_owned(),
            repository: "ana-sample/lantern".to_owned(),
            conclusion: RunConclusion::Failure,
            updated_at: NOW,
            url: "https://github.com/ana-sample/lantern/actions/runs/1".to_owned(),
            failed_job: None,
        };
        let title = |snapshot: &GitHubSnapshot| {
            failure_list(
                snapshot,
                Timestamp::from_unix_seconds(NOW),
                &Palette::default(),
                SPANISH,
            )
            .title
        };
        snapshot.actions.failed_runs = vec![run.clone(); MAX_ROWS];
        assert_eq!(title(&snapshot), "GitHub Actions fallidas");
        snapshot.actions.failed_runs.push(run);
        assert_eq!(title(&snapshot), "GitHub Actions fallidas: 4 de 5");
    }

    #[test]
    fn hiding_the_music_pill_stops_watching_and_showing_it_starts_again() {
        let (presenter, _saved) = presenter();
        let starts = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = std::rc::Rc::clone(&starts);
        let mut presenter = presenter.with_media(move || {
            counted.set(counted.get() + 1);
            None
        });
        assert_eq!(starts.get(), 1);
        let toggle = Action::Toggle(Preference::ShowPill(MEDIA_PILL));
        presenter.act(&toggle);
        assert_eq!(starts.get(), 1);
        presenter.act(&toggle);
        assert_eq!(starts.get(), 2);
    }

    #[test]
    fn a_failed_save_is_shown_until_one_works() {
        let (presenter, _saved) = presenter();
        let (sender, reports) = std::sync::mpsc::channel();
        let outcome = |saved| SaveReport {
            saved,
            startup_applied: true,
        };
        let mut presenter = presenter.with_save_reports(outcome(true), reports);
        assert_eq!(presenter.settings_panel().problems, Vec::<&str>::new());
        sender.send(outcome(false)).expect("open");
        presenter.take_save_reports();
        assert_eq!(
            presenter.settings_panel().problems,
            ["No se han podido guardar los ajustes"]
        );
        sender.send(outcome(true)).expect("open");
        presenter.take_save_reports();
        assert_eq!(presenter.settings_panel().problems, Vec::<&str>::new());
    }

    #[test]
    fn a_new_hotkey_is_saved_only_once_registered() {
        let (mut presenter, saved) = presenter();
        let wanted = Hotkey::parse("Ctrl+Alt+K").expect("valid");
        presenter.hotkey_recording(true);
        assert_eq!(
            presenter.settings_panel().hotkey_state,
            HotkeyState::Recording
        );
        presenter.hotkey_changed(wanted, false);
        assert_eq!(
            presenter.settings_panel().hotkey_state,
            HotkeyState::Failed("Ctrl+Alt+K".to_owned())
        );
        assert!(saved.try_iter().next().is_none());
        presenter.hotkey_changed(wanted, true);
        assert_eq!(presenter.settings_panel().hotkey_state, HotkeyState::Idle);
        assert_eq!(saved.try_iter().last().expect("saved").hotkey, "Ctrl+Alt+K");
    }

    #[test]
    fn cancelling_a_recording_keeps_an_earlier_failure_out() {
        let (mut presenter, _saved) = presenter();
        presenter.hotkey_recording(true);
        presenter.hotkey_recording(false);
        assert_eq!(presenter.settings_panel().hotkey_state, HotkeyState::Idle);
    }

    fn title_color(scene: &Scene) -> Option<Color> {
        scene.shapes.iter().find_map(|shape| match shape {
            Shape::Text { style, .. } => Some(style.color),
            _ => None,
        })
    }

    #[test]
    fn panels_follow_the_windows_color_mode() {
        let (mut presenter, _saved) = presenter();
        let dark = presenter.settings(&FixedWidthText).expect("settings");
        assert_eq!(title_color(&dark), Some(Palette::dark().text()));
        presenter.color_mode_changed(ColorMode::Light);
        let light = presenter.settings(&FixedWidthText).expect("settings");
        assert_eq!(title_color(&light), Some(Palette::light().text()));
    }

    #[test]
    fn a_pull_request_says_when_its_checks_failed_or_are_running() {
        let now = Timestamp::from_unix_seconds(1_900_000_000);
        let pull = |updated_at| PullRequest {
            title: "Add a sample".to_owned(),
            repository: "ana-sample/demo".to_owned(),
            number: 7,
            url: "https://github.com/ana-sample/demo/pull/7".to_owned(),
            checks: CheckState::NoChecks,
            updated_at,
        };
        let meta = |checks| {
            pull_request_meta(
                &pull(Some(1_899_996_400)),
                check_text(checks, SPANISH),
                now,
                SPANISH,
            )
        };
        assert_eq!(
            meta(CheckState::Failure),
            "ana-sample/demo #7 · checks fallidos · hace 1 h"
        );
        assert_eq!(
            meta(CheckState::Pending),
            "ana-sample/demo #7 · checks en curso · hace 1 h"
        );
        assert_eq!(meta(CheckState::Success), "ana-sample/demo #7 · hace 1 h");
        assert_eq!(
            pull_request_meta(&pull(None), None, now, SPANISH),
            "ana-sample/demo #7"
        );
    }
}
