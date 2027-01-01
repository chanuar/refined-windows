use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use refined_windows_core::alerts::{AlertMemory, Service, WindowKind};
use refined_windows_core::claude::ClaudeCommand;
use refined_windows_core::clipboard::ClipboardCommand;
use refined_windows_core::clock_panel::ClockPanelCommand;
use refined_windows_core::dock::{AppId, DockCommand, DockMenu, DockPreview, DockSpace};
use refined_windows_core::dock_drag::DropSpot;
use refined_windows_core::dock_order::reorder;
use refined_windows_core::media::{MediaCommand, NowPlaying};
use refined_windows_core::slider::Level;
use refined_windows_core::system::SystemUsage;

use refined_windows_core::freshness::Source;
use refined_windows_core::hotkey::{Hotkey, Shortcut};
use refined_windows_core::notifications::NotificationCommand;
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{Action, ColorMode, Point, Scene, TextMetrics};
use refined_windows_core::scroll::ListName;
use refined_windows_core::start::{StartCommand, StartMenu};
use refined_windows_core::text_field::TextEdit;
use refined_windows_core::time::{Clock, Timestamp};
use refined_windows_shell::{PillView, Pills, Presenter, ReadyToPaste, WindowNames};

use crate::account_view::{AccountView, long_label, short_label};
use crate::activity_panel::ActivityLook;
use crate::app_updates::{self, AppUpdates};
use crate::card_scenes::{accessible_name, card_scene};
use crate::claude_hooks::HooksRemoval;
use crate::claude_link::ClaudeLink;
use crate::claude_view::{ClaudeState, Drawing};
use crate::clipboard_history::ClipboardHistory;
use crate::clipboard_panel::ClipboardPanelState;
use crate::clipboard_preview::clipboard_preview;
use crate::clipboard_scenes::{ClipboardPanel, clipboard_panel};
use crate::clock_panel::ClockPanelState;
use crate::clock_scenes::{ClockPanel, Notices, clock_panel};
use crate::connection_scenes::connections_panel;
use crate::connections::Connections;
use crate::data_thread::{Demand, Update};
use crate::do_not_disturb::DoNotDisturb;
use crate::dock_loader::DockLoader;
use crate::dock_scenes::band_menu_scene;
use crate::format;
use crate::language::{Language, Locale};
use crate::local_time::{LocalDateTime, to_local};
use crate::media::MediaWatcher;
use crate::media_scenes::{self, media_panel, media_pill};
use crate::network::Network;
use crate::notifications::{self, NotificationWatcher};
use crate::on_demand::OnDemand;
use crate::power;
use crate::settings::Settings;
use crate::settings_panel::{
    HotkeyRow, HotkeyState, PillSwitch, SettingsPanel, VersionRows, settings_panel,
};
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
use crate::theme::Palette;
use crate::tray_registry::TrayKey;
use crate::tray_scenes::tray_panel;
use crate::usage_alerts::AlertSender;

pub(crate) const GITHUB_PILL: usize = 0;
pub(crate) const GITLAB_PILL: usize = 1;
pub(crate) const LIMITS_PILL: usize = 2;
pub(crate) const CLAUDE_PILL: usize = 3;
pub(crate) const SYSTEM_PILL: usize = 4;
pub(crate) const MEDIA_PILL: usize = 5;

type DrawPill = fn(&AccountView, Timestamp, &Palette, &dyn TextMetrics, Locale) -> Option<PillView>;
pub(crate) const PILL_PRIORITIES: [u8; 6] = [4, 3, 5, 6, 2, 1];
const SYSTEM_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const SYSTEM_RESAMPLE_AFTER: std::time::Duration = std::time::Duration::from_millis(1900);
const PLAYBACK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);
const IMPORT_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(30);
const NETWORK_EVERY: std::time::Duration = std::time::Duration::from_secs(6);
const STATUS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

const PILL_SWITCHES: [PillText; 5] = [
    PillText {
        pill: GITHUB_PILL,
        id: "github",
        spanish: "GitHub",
        english: "GitHub",
    },
    PillText {
        pill: GITLAB_PILL,
        id: "gitlab",
        spanish: "GitLab",
        english: "GitLab",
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
        spanish: "Multimedia",
        english: "Media",
    },
];

struct PillText {
    pill: usize,
    id: &'static str,
    spanish: &'static str,
    english: &'static str,
}

type StartStartLoader = Box<dyn Fn() -> Option<StartLoader>>;

#[derive(Default)]
struct OwnTaskbar {
    shown: bool,
    in_place: bool,
    main_bar_unseen: bool,
}

#[derive(Default)]
struct HotkeyStates {
    first_panel: HotkeyState,
    clipboard: HotkeyState,
    claude_task: HotkeyState,
}

impl HotkeyStates {
    const fn of(&mut self, shortcut: Shortcut) -> &mut HotkeyState {
        match shortcut {
            Shortcut::FirstPanel => &mut self.first_panel,
            Shortcut::Clipboard => &mut self.clipboard,
            Shortcut::ClaudeTask => &mut self.claude_task,
        }
    }
}

pub(crate) struct AppPresenter<C> {
    inbox: Receiver<Update>,
    view: AccountView,
    updates: AppUpdates,
    clock: C,
    settings: Settings,
    saver: Sender<Settings>,
    hotkey_states: HotkeyStates,
    system: SystemMonitor,
    usage: Option<SystemUsage>,
    sampled_at: Option<Instant>,
    system_in_sight: bool,
    media: OnDemand<MediaWatcher>,
    notifications: OnDemand<NotificationWatcher>,
    do_not_disturb: OnDemand<DoNotDisturb>,
    clock_panel: ClockPanelState,
    taskbar_reader: OnDemand<TaskbarReader>,
    sound: OnDemand<SoundMixer>,
    connections: OnDemand<Connections>,
    start_menu: StartMenuState,
    start_start_loader: Option<StartStartLoader>,
    clipboard: ClipboardPanelState,
    claude: ClaudeState,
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
            view: AccountView::default(),
            updates: AppUpdates::default(),
            clock,
            settings,
            saver,
            hotkey_states: HotkeyStates::default(),
            system: SystemMonitor::new(),
            usage: None,
            sampled_at: None,
            system_in_sight: true,
            media: OnDemand::default(),
            notifications: OnDemand::default(),
            do_not_disturb: OnDemand::default(),
            clock_panel: ClockPanelState::default(),
            taskbar_reader: OnDemand::default(),
            sound: OnDemand::default(),
            connections: OnDemand::default(),
            start_menu: StartMenuState::default(),
            start_start_loader: None,
            clipboard: ClipboardPanelState::default(),
            claude: ClaudeState::default(),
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
                self.shows(GITLAB_PILL),
            );
            demand.set_updates_wanted(self.settings.check_for_updates);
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
        self.media = OnDemand::started_by(start);
        self.watch_media_if_shown();
        self
    }

    pub(crate) fn with_notifications(
        mut self,
        start: impl Fn() -> Option<NotificationWatcher> + 'static,
    ) -> Self {
        self.notifications = OnDemand::started_by(start);
        self.watch_notifications_if_counted();
        self
    }

    fn watch_notifications_if_counted(&mut self) {
        self.notifications
            .run_while(self.settings.own_taskbar && self.settings.count_notifications);
    }

    pub(crate) fn with_do_not_disturb(
        mut self,
        start: impl Fn() -> Option<DoNotDisturb> + 'static,
    ) -> Self {
        self.do_not_disturb = OnDemand::started_by(start);
        self.follow_do_not_disturb_if_replaced();
        self
    }

    fn follow_do_not_disturb_if_replaced(&mut self) {
        self.do_not_disturb.run_while(self.settings.own_taskbar);
    }

    pub(crate) fn with_taskbar_reader(
        mut self,
        start: impl Fn() -> Option<TaskbarReader> + 'static,
    ) -> Self {
        self.taskbar_reader = OnDemand::started_by(start);
        self.read_taskbar_if_replaced();
        self
    }

    fn read_taskbar_if_replaced(&mut self) {
        let was_running = self.taskbar_reader.running.is_some();
        self.taskbar_reader.run_while(self.settings.own_taskbar);
        if !was_running {
            self.tell_taskbar_reader();
        }
    }

    pub(crate) fn with_sound(mut self, start: impl Fn() -> Option<SoundMixer> + 'static) -> Self {
        self.sound = OnDemand::started_by(start);
        self.follow_sound_if_replaced();
        self
    }

    fn follow_sound_if_replaced(&mut self) {
        self.sound.run_while(self.settings.own_taskbar);
    }

    pub(crate) fn with_connections(
        mut self,
        start: impl Fn() -> Option<Connections> + 'static,
    ) -> Self {
        self.connections = OnDemand::started_by(start);
        self.follow_connections_if_replaced();
        self
    }

    fn follow_connections_if_replaced(&mut self) {
        self.connections.run_while(self.settings.own_taskbar);
    }

    pub(crate) fn with_start_menu(
        mut self,
        start: impl Fn() -> Option<StartLoader> + 'static,
    ) -> Self {
        self.start_start_loader = Some(Box::new(start));
        self.load_start_if_replaced();
        self
    }

    pub(crate) fn with_clipboard(
        mut self,
        start: impl Fn() -> Option<ClipboardHistory> + 'static,
    ) -> Self {
        self.clipboard = ClipboardPanelState::started_by(start);
        self
    }

    pub(crate) fn with_claude(
        mut self,
        start: impl Fn() -> Option<ClaudeLink> + 'static,
        hooks_removal: HooksRemoval,
    ) -> Self {
        self.claude = ClaudeState::started_by(start, hooks_removal);
        self.claude.start_if(self.settings.claude.is_on);
        self
    }

    const fn activity_look<'a>(
        &'a self,
        now: Timestamp,
        local: LocalDateTime,
        metrics: &'a dyn TextMetrics,
    ) -> ActivityLook<'a> {
        ActivityLook {
            now,
            local,
            palette: &self.palette,
            metrics,
            locale: self.locale(),
            offers_fixes: self.settings.claude.is_on,
        }
    }

    fn open_new_session(&mut self) {
        if let Some(link) = self.claude.starts.take() {
            refined_windows_shell::launch(move || Some(link));
        }
    }

    fn follow_claude(&mut self, now: Timestamp) {
        let locale = self.locale();
        self.claude
            .take(&self.settings.claude, Instant::now(), locale);
        self.open_new_session();
        let limits = self.view.claude.as_ref().map(|reading| &reading.value);
        self.claude.follow_the_limit(limits, now);
    }

    fn act_on_claude(&mut self, command: &ClaudeCommand) {
        let at = (self.clock.now(), Instant::now());
        let locale = self.locale();
        if self
            .claude
            .run(command, &mut self.settings.claude, at, locale)
        {
            self.save_settings();
        }
        self.open_new_session();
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
        let Some(pins) = self.start_menu.take_imported_pins() else {
            return;
        };
        let pinned_meanwhile = self.settings.start_pins.take();
        self.settings.start_pins = Some(with_later_pins(pins, pinned_meanwhile));
        self.settings.start_pins_pending = false;
        if !self.settings_file_broken {
            self.save_settings();
        }
    }

    fn switch(&mut self, preference: Preference) {
        match preference {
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
                self.follow_do_not_disturb_if_replaced();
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
            Preference::WindowsKeyOpensStart => {
                self.settings.windows_key_opens_start = !self.settings.windows_key_opens_start;
            }
            Preference::ShowRecentFiles => {
                self.settings.show_recent_files = !self.settings.show_recent_files;
                self.start_menu.set_recent_wanted(
                    self.settings.show_recent_files && self.settings.own_taskbar,
                );
            }
            Preference::CheckForUpdates => {
                self.settings.check_for_updates = !self.settings.check_for_updates;
                if self.settings.check_for_updates {
                    self.updates.asked();
                }
            }
            Preference::ClaudeSessions => {
                self.settings.claude.is_on = !self.settings.claude.is_on;
                if self.settings.claude.is_on {
                    self.claude.run_while(true);
                } else {
                    self.claude.turn_off();
                }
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
            StartCommand::MovePin(DropSpot { moved, onto }) => {
                if let Some(pins) = self.settings.start_pins.as_mut()
                    && reorder(pins, moved, onto, |pin| self.start_menu.app(pin).is_some())
                {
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
            StartCommand::Power(command) => power::run(*command, self.locale()),
            _ => {}
        }
        self.start_menu.run(command);
    }

    fn set_level(&mut self, level: &Level, percent: u8) {
        if let Level::Brightness(screen) = level {
            if let Some(connections) = self.connections.running.as_mut() {
                connections.set_brightness(screen, percent);
            }
        } else if let Some(sound) = self.sound.running.as_mut() {
            sound.set_level(level, percent);
        }
    }

    fn step_level(&mut self, level: &Level, step: i8) {
        if let Level::Brightness(screen) = level {
            if let Some(connections) = self.connections.running.as_mut() {
                connections.step_brightness(screen, step);
            }
        } else if let Some(sound) = self.sound.running.as_mut() {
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
        let Some(reader) = &self.taskbar_reader.running else {
            return false;
        };
        let needed = system_flyouts::front_window_ignores_our_keys();
        if needed {
            reader.press(button);
        }
        needed
    }

    fn tell_taskbar_reader(&self) {
        if let Some(reader) = &self.taskbar_reader.running {
            reader.set_visible(self.own_taskbar.shown && self.own_taskbar.in_place);
            reader.set_main_bar_seen(!self.own_taskbar.main_bar_unseen);
        }
    }

    fn count_notifications(&mut self) -> usize {
        self.notifications.running.as_mut().map_or(0, |watcher| {
            watcher.read_if_due();
            watcher.list().map_or(0, |list| list.notifications.len())
        })
    }

    fn act_on_notifications(&mut self, command: &NotificationCommand) {
        let Some(watcher) = &mut self.notifications.running else {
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
        match command {
            ClockPanelCommand::ToggleCalendar => {
                self.settings.show_calendar = !self.settings.show_calendar;
                self.save_settings();
            }
            ClockPanelCommand::ToggleDoNotDisturb => {
                if let Some(state) = &mut self.do_not_disturb.running {
                    state.toggle();
                }
            }
            _ => self.clock_panel.run(command),
        }
    }

    fn watch_media_if_shown(&mut self) {
        self.media.run_while(self.shows(MEDIA_PILL));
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
        self.media
            .running
            .as_ref()
            .and_then(MediaWatcher::now_playing)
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
                    sender.notify(alert, label, now, self.locale());
                }
            }
        }
    }

    fn tell_what_did_not_answer(&self) {
        let (Some(reader), Some(sender)) = (&self.taskbar_reader.running, &self.alert_sender)
        else {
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

    fn check_for_updates(&mut self) {
        if let Some(demand) = &self.demand {
            self.updates.asked();
            demand.ask_for_release();
        }
    }

    fn take_updates(&mut self) {
        for update in self.inbox.try_iter() {
            let Update::Release(answer) = update else {
                self.view.apply(update);
                continue;
            };
            if let Some(version) = self.updates.answered(answer)
                && let Some(sender) = &self.alert_sender
            {
                let (title, body) = app_updates::announcement(
                    version,
                    self.windows_locale.with(self.settings.language),
                );
                sender.tell(title, body);
            }
        }
    }

    fn version_rows(&self) -> VersionRows {
        VersionRows {
            newer: self.updates.newer(),
            note: self.updates.note(self.clock.now(), self.locale()),
            failed: self.updates.failed(),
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
        let Some(imported) = self.dock.take_imported_pins() else {
            return;
        };
        let pinned_meanwhile = self.settings.pinned_apps.take();
        let has_later_pins = pinned_meanwhile.is_some();
        let pins = with_later_pins(imported, pinned_meanwhile);
        if has_later_pins {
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
            windows_key_opens_start: self.settings.windows_key_opens_start,
            show_recent_files: self.settings.show_recent_files,
            check_for_updates: self.settings.check_for_updates,
            claude_sessions: self.settings.claude.is_on,
            claude_trouble: self.claude.trouble(),
            version: self.version_rows(),
            notifications_denied: self
                .notifications
                .running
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
            hotkeys: [
                (Shortcut::FirstPanel, &self.hotkey_states.first_panel),
                (Shortcut::Clipboard, &self.hotkey_states.clipboard),
                (Shortcut::ClaudeTask, &self.hotkey_states.claude_task),
            ]
            .into_iter()
            .filter(|(shortcut, _)| self.uses_shortcut(*shortcut))
            .map(|(shortcut, state)| HotkeyRow {
                shortcut,
                hotkey: format::hotkey(self.settings.hotkey(shortcut), locale),
                state: state.clone(),
            })
            .collect(),
            problems: problems(
                self.save_report,
                self.settings.own_taskbar && self.guard.has_given_up(),
                self.settings_file_broken,
                locale,
            ),
        }
    }
}

fn with_later_pins(
    mut imported: Vec<String>,
    pinned_meanwhile: Option<Vec<String>>,
) -> Vec<String> {
    for pin in pinned_meanwhile.into_iter().flatten() {
        if !imported.contains(&pin) {
            imported.push(pin);
        }
    }
    imported
}

impl<C: Clock> Presenter for AppPresenter<C> {
    fn refresh(&mut self, pills: &mut Pills<'_>) {
        self.take_updates();
        self.take_save_reports();
        self.take_start_loaded();
        let now = self.clock.now();
        let (palette, locale) = (&self.palette, self.locale());
        for (pill, view) in [
            (LIMITS_PILL, AccountView::limits_pill as DrawPill),
            (GITHUB_PILL, AccountView::github_pill),
            (GITLAB_PILL, AccountView::gitlab_pill),
        ] {
            let drawn = self
                .shows(pill)
                .then(|| view(&self.view, now, palette, pills.metrics(), locale))
                .flatten();
            pills.set(pill, drawn);
        }
        self.follow_claude(now);
        let claude = self.claude.pill(Drawing {
            settings: &self.settings.claude,
            palette: &self.palette,
            metrics: pills.metrics(),
            locale,
            now,
        });
        pills.set(CLAUDE_PILL, claude);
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

    fn request_card(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<(usize, PillView)> {
        self.claude.card_in_sight(Instant::now());
        let drawing = Drawing {
            settings: &self.settings.claude,
            palette: &self.palette,
            metrics,
            locale: self.locale(),
            now: self.clock.now(),
        };
        Some((CLAUDE_PILL, self.claude.card(drawing, room)?))
    }

    fn request_card_hovered(&mut self, hovered: bool) {
        self.claude.hover_card(hovered, Instant::now());
    }

    fn tick(&self) -> Option<std::time::Duration> {
        let progress = self.open_pill == Some(MEDIA_PILL)
            && self.now_playing().is_some_and(|playing| playing.playing);
        let progress = progress.then_some(PLAYBACK_EVERY);
        let system = self.shows(SYSTEM_PILL).then_some(SYSTEM_EVERY);
        let status = self.settings.own_taskbar.then_some(STATUS_EVERY);
        [progress, system, status, self.claude.tick()]
            .into_iter()
            .flatten()
            .min()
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
        if let Some(reader) = &self.taskbar_reader.running {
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
            volume: self
                .sound
                .running
                .as_mut()
                .and_then(SoundMixer::main_volume),
            notifications: self.count_notifications(),
            has_tray: self
                .taskbar_reader
                .running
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

    fn dock_preview(
        &mut self,
        dock: usize,
        point: Point,
        metrics: &dyn TextMetrics,
    ) -> Option<DockPreview> {
        if !self.settings.own_taskbar {
            return None;
        }
        let locale = self.locale();
        self.dock
            .preview(dock, point, &self.palette, metrics, locale)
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
            clipboard: locale.pick("Historial del portapapeles", "Clipboard history"),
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
        let reading = self.taskbar_reader.running.as_ref()?.latest();
        (!reading.tray.is_empty())
            .then(|| tray_panel(&reading.tray, &self.palette, metrics, self.locale()))
    }

    fn sound(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        let locale = self.locale();
        let sound = self.sound.running.as_mut()?;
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
        if let Some(sound) = self.sound.running.as_mut() {
            sound.panel_shown(shown);
        }
    }

    fn connections(&mut self, metrics: &dyn TextMetrics) -> Option<Scene> {
        let locale = self.locale();
        let connections = self.connections.running.as_mut()?;
        let reading = connections.reading();
        Some(connections_panel(
            &reading,
            connections.view(),
            connections.form(),
            &self.palette,
            metrics,
            locale,
        ))
    }

    fn connections_panel_shown(&mut self, shown: bool) {
        if let Some(connections) = self.connections.running.as_mut() {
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
        let notices = match self.notifications.running.as_mut() {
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
                do_not_disturb: self
                    .do_not_disturb
                    .running
                    .as_ref()
                    .and_then(DoNotDisturb::is_on),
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

    fn start_opens_with_windows_key(&self) -> bool {
        self.settings.windows_key_opens_start && self.has_start_menu()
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

    fn typed_in_start(&mut self, edit: &TextEdit) {
        self.start_menu.typed(edit);
    }

    fn typed_in_claude(&mut self, edit: &TextEdit) {
        self.claude.typed(edit);
    }

    fn claude_task_pill(&self) -> Option<usize> {
        self.claude.is_about_a_task().then_some(CLAUDE_PILL)
    }

    fn take_claude_question(&mut self) -> Option<usize> {
        let asks = self.claude.take_question_about_a_folder();
        self.claude_task_pill().filter(|_| asks)
    }

    fn uses_shortcut(&self, shortcut: Shortcut) -> bool {
        shortcut != Shortcut::ClaudeTask || self.settings.claude.is_on
    }

    fn typed_in_connections(&mut self, edit: &TextEdit) {
        if let Some(connections) = self.connections.running.as_mut() {
            connections.typed(edit);
        }
    }

    fn step_back_in_start(&mut self) -> bool {
        self.start_menu.step_back()
    }

    fn focused(&mut self, action: &Action) {
        self.start_menu.reveal(action);
        self.clock_panel.reveal(action);
        self.clipboard.list.reveal(action);
        self.claude.list.reveal(action);
    }

    fn clipboard_panel(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene> {
        self.clipboard.take_answers();
        let today = to_local(self.clock.now())?;
        let locale = self.locale();
        let when = |at| to_local(at).map_or_default(|at| format::moment(today, at, locale));
        let panel = ClipboardPanel {
            state: &self.clipboard,
            room,
            locale,
        };
        if let Some(shown) = self.clipboard.preview() {
            let at = when(shown.0.at);
            let (scene, list) = clipboard_preview(&panel, shown, &at, &self.palette, metrics);
            if let Some(known) = self.clipboard.preview_list() {
                *known = list;
            }
            return Some(scene);
        }
        let (scene, list) = clipboard_panel(&panel, when, &self.palette, metrics);
        self.clipboard.list = list;
        if self.clipboard.history.is_some() && self.clipboard.menu().is_none() {
            self.clipboard.last_height = Some(scene.size.height);
        }
        Some(scene)
    }

    fn clipboard_panel_shown(&mut self, shown: bool) {
        if shown {
            self.clipboard.open();
        } else {
            self.clipboard.close();
        }
    }

    fn typed_in_clipboard(&mut self, edit: &TextEdit) {
        self.clipboard.typed(edit);
    }

    fn step_back_in_clipboard(&mut self) -> bool {
        self.clipboard.step_back()
    }

    fn take_ready_to_paste(&mut self) -> Option<ReadyToPaste> {
        self.clipboard.take_ready_to_paste()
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
        match action {
            Action::Dock(command) => match command {
                DockCommand::Pin(app) => self.pin(app),
                DockCommand::Unpin(app) => self.unpin(app),
                DockCommand::Reorder { dock, moved, onto } => self.reorder(*dock, moved, onto),
                _ if self.pressed_in_windows_taskbar(command) => {}
                _ => self.dock.run(command),
            },
            Action::Media(command) => {
                if let Some(media) = &self.media.running {
                    media.send(*command);
                }
            }
            Action::Tray(command) => {
                if let Some(reader) = &self.taskbar_reader.running {
                    reader.act(command.gesture, TrayKey(command.icon.clone()));
                }
            }
            Action::Notifications(command) => self.act_on_notifications(command),
            Action::Start(command) => self.act_on_start(command),
            Action::ClockPanel(command) => self.act_on_clock_panel(command),
            Action::Clipboard(ClipboardCommand::OpenWindowsSettings) => {
                launch("ms-settings:clipboard".to_owned());
            }
            Action::Clipboard(command) => self.clipboard.run(command),
            Action::Scroll(ListName::Clipboard, step) => self.clipboard.list.scroll(*step),
            Action::Scroll(ListName::ClipboardPreview, step) => {
                if let Some(list) = self.clipboard.preview_list() {
                    list.scroll(*step);
                }
            }
            Action::Scroll(ListName::ClaudeSessions, step) => self.claude.list.scroll(*step),
            Action::Claude(command) => self.act_on_claude(command),
            Action::Scroll(ListName::Start, step) => self.start_menu.list.scroll(*step),
            Action::Scroll(ListName::Notifications, step) => self.clock_panel.list.scroll(*step),
            Action::SetLevel(level, percent) => self.set_level(level, *percent),
            Action::StepLevel(level, step) => self.step_level(level, *step),
            Action::Connections(command) => {
                if let Some(connections) = self.connections.running.as_mut() {
                    connections.run(command.clone());
                }
            }
            Action::Sound(command) => {
                if let Some(sound) = self.sound.running.as_mut() {
                    sound.run(command);
                }
            }
            Action::Toggle(preference) => self.switch(*preference),
            Action::CheckForUpdates => self.check_for_updates(),
            _ => {}
        }
    }

    fn color_mode_changed(&mut self, mode: ColorMode) {
        self.palette = Palette::for_mode(mode);
    }

    fn hotkey_recording(&mut self, recording: Option<Shortcut>) {
        for shortcut in Shortcut::ALL {
            let state = self.hotkey_states.of(shortcut);
            if recording == Some(shortcut) {
                *state = HotkeyState::Recording;
            } else if *state == HotkeyState::Recording {
                *state = HotkeyState::Idle;
            }
        }
    }

    fn panel_closed(&mut self) {
        self.clock_panel = ClockPanelState::default();
        self.open_pill = None;
        self.claude.panel_closed();
        if let Some(demand) = &self.demand {
            demand.set_limits_panel_open(false);
            demand.set_gitlab_panel_open(false);
        }
    }

    fn panel_opened(&mut self, pill: Option<usize>, elapsed: std::time::Duration) {
        self.open_pill = pill;
        self.claude.panel_opened(pill == Some(CLAUDE_PILL));
        self.claude.find_clones(match pill {
            Some(GITHUB_PILL) => self.view.failing_in_github(),
            Some(GITLAB_PILL) => self.view.failing_in_gitlab(),
            _ => Vec::new(),
        });
        if let Some(demand) = &self.demand {
            demand.set_limits_panel_open(pill == Some(LIMITS_PILL));
            demand.set_gitlab_panel_open(pill == Some(GITLAB_PILL));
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

    fn hotkey_changed(&mut self, shortcut: Shortcut, hotkey: Hotkey, registered: bool) {
        let state = if registered {
            HotkeyState::Idle
        } else {
            HotkeyState::Failed(format::hotkey(hotkey, self.locale()))
        };
        let before = std::mem::replace(self.hotkey_states.of(shortcut), state);
        if !registered {
            if before != HotkeyState::Recording {
                self.warn_about_hotkey(hotkey);
            }
        } else if self.settings.set_hotkey(shortcut, hotkey) {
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
            GITHUB_PILL => self
                .view
                .github_panel(&self.activity_look(now, local, metrics)),
            GITLAB_PILL => self
                .view
                .gitlab_panel(&self.activity_look(now, local, metrics)),
            CLAUDE_PILL => self.claude.is_running().then(|| {
                self.claude.panel(Drawing {
                    settings: &self.settings.claude,
                    palette: &self.palette,
                    metrics,
                    locale: self.windows_locale.with(self.settings.language),
                    now,
                })
            }),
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

#[cfg(test)]
mod tests {
    use crate::account_view::tests::{github, now, texts};

    use refined_windows_core::scene::{Color, Shape};

    use super::*;
    use crate::dock_loader::Loaded;
    use crate::failure::Cause;
    use crate::language::LanguageChoice;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;

    const NOW: i64 = 1_900_000_000;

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
            vec![false, true, true, true, true]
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
    fn each_shortcut_keeps_its_own_keys_and_state() {
        let (mut presenter, saved) = presenter();
        let wanted = Hotkey::parse("Ctrl+Alt+K").expect("valid");
        presenter.hotkey_recording(Some(Shortcut::Clipboard));
        let states = |presenter: &AppPresenter<FixedClock>| {
            presenter
                .settings_panel()
                .hotkeys
                .into_iter()
                .map(|row| row.state)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            states(&presenter),
            [HotkeyState::Idle, HotkeyState::Recording]
        );
        presenter.hotkey_changed(Shortcut::Clipboard, wanted, true);
        assert_eq!(states(&presenter), [HotkeyState::Idle, HotkeyState::Idle]);
        let saved = saved.try_iter().last().expect("saved");
        assert_eq!(saved.clipboard_hotkey, "Ctrl+Alt+K");
        assert_eq!(saved.hotkey, Hotkey::DEFAULT.to_string());
    }

    #[test]
    fn a_new_hotkey_is_saved_only_once_registered() {
        let (mut presenter, saved) = presenter();
        let wanted = Hotkey::parse("Ctrl+Alt+K").expect("valid");
        presenter.hotkey_recording(Some(Shortcut::FirstPanel));
        assert_eq!(
            presenter.settings_panel().hotkeys[0].state,
            HotkeyState::Recording
        );
        presenter.hotkey_changed(Shortcut::FirstPanel, wanted, false);
        assert_eq!(
            presenter.settings_panel().hotkeys[0].state,
            HotkeyState::Failed("Ctrl+Alt+K".to_owned())
        );
        assert!(saved.try_iter().next().is_none());
        presenter.hotkey_changed(Shortcut::FirstPanel, wanted, true);
        assert_eq!(
            presenter.settings_panel().hotkeys[0].state,
            HotkeyState::Idle
        );
        assert_eq!(saved.try_iter().last().expect("saved").hotkey, "Ctrl+Alt+K");
    }

    #[test]
    fn cancelling_a_recording_keeps_an_earlier_failure_out() {
        let (mut presenter, _saved) = presenter();
        presenter.hotkey_recording(Some(Shortcut::FirstPanel));
        presenter.hotkey_recording(None);
        assert_eq!(
            presenter.settings_panel().hotkeys[0].state,
            HotkeyState::Idle
        );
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
}
