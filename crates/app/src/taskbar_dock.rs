use std::collections::{HashMap, HashSet};
use std::path::Path;

use refined_windows_core::dock::{
    AppId, DockCommand, DockItem, DockMenu, DockPreview, DockSpace, DockWindow, WindowId,
    WindowOrder, dock_items, keep_what_fits, split_by_monitor,
};
use refined_windows_core::dock_order::{AppOrder, reorder};
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Area, Point, Scene, TextMetrics};

use crate::app_icons::AppIcons;
use crate::app_names::AppNames;
use crate::dock_loader::{self, DockLoader, Loaded, Request};
use crate::dock_scenes::{
    DockSlot, MAX_PREVIEWS, PreviewWindow, START_SLOTS, SlotRow, dock_scene, menu_scene,
    name_scene, preview_scene,
};
use crate::language::Locale;
use crate::open_windows::{self, AppSource, KnownPrograms, OpenWindow, WindowState};
use crate::pinned_apps::{self, PinnedApp};
use crate::system_flyouts;
use crate::taskbar_automation::app_spread;
use crate::taskbar_reader::TaskbarReading;
use crate::theme::Palette;
use crate::unread_badges::{Badge, Badges};
use crate::versioned_apps::without_version;

const TASK_MANAGER: &str = "taskmgr.exe";
const TASKBAR_SETTINGS: &str = "ms-settings:taskbar";
pub(crate) const SOUND_SETTINGS: &str = "ms-settings:sound";
const WIFI_SETTINGS: &str = "ms-settings:network-wifi";
const WIFI_NETWORKS: &str = "ms-availablenetworks:";
const BLUETOOTH_SETTINGS: &str = "ms-settings:bluetooth";
const LOCATION_SETTINGS: &str = "ms-settings:privacy-location";

struct ShownDock {
    items: Vec<DockItem>,
    row: SlotRow,
}

#[derive(Default)]
pub(crate) struct TaskbarDock {
    order: WindowOrder,
    app_order: AppOrder,
    icons: AppIcons,
    names: AppNames,
    pinned: Vec<PinnedApp>,
    pin_order: Vec<String>,
    imported_pins: Option<Vec<String>>,
    import_failed: bool,
    new_pins: Vec<String>,
    moved_pins: Vec<(String, String)>,
    away: HashMap<WindowId, AppId>,
    sources: HashMap<AppId, AppSource>,
    shown: Vec<ShownDock>,
    menu_dock: usize,
    seen: Vec<WindowState>,
    programs: KnownPrograms,
    badges: Badges,
    loader: Option<DockLoader>,
}

impl TaskbarDock {
    pub(crate) fn with_loader(mut self, loader: Option<DockLoader>) -> Self {
        self.loader = loader;
        self
    }

    pub(crate) fn set_pins(&mut self, launches: &[String]) {
        self.pin_order = launches.to_vec();
        self.load(|| Request::Pins(launches.to_vec()));
    }

    pub(crate) fn import_windows_pins(&mut self) {
        self.load(|| Request::ImportPins);
    }

    pub(crate) fn take_imported_pins(&mut self) -> Option<Vec<String>> {
        self.imported_pins.take()
    }

    pub(crate) fn take_import_failure(&mut self) -> bool {
        std::mem::take(&mut self.import_failed)
    }

    /// The pins of Windows that now have a copy, as before and after.
    pub(crate) fn take_moved_pins(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.moved_pins)
    }

    pub(crate) fn take_new_pins(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new_pins)
    }

    pub(crate) fn pin(&mut self, app: &AppId) {
        if self.pinned_launch(app).is_some() {
            return;
        }
        if let Some(source) = self.sources.get(app).cloned() {
            self.load(|| Request::NewPin(source.clone()));
        }
    }

    pub(crate) fn has_pinned(&self, source: &AppSource) -> bool {
        source
            .app_id()
            .is_some_and(|app| self.pinned_launch(&app).is_some())
    }

    pub(crate) fn pin_installed(&mut self, source: &AppSource) {
        if !self.has_pinned(source) {
            self.load(|| Request::NewPin(source.clone()));
        }
    }

    fn load(&mut self, request: impl Fn() -> Request) {
        let requested = self
            .loader
            .as_ref()
            .is_some_and(|loader| loader.request(request()));
        if !requested {
            self.accept(dock_loader::load(request()));
        }
    }

    fn take_loaded(&mut self) {
        let loaded = self
            .loader
            .as_ref()
            .map_or_else(Vec::new, DockLoader::take_loaded);
        for item in loaded {
            self.accept(item);
        }
    }

    pub(crate) fn accept(&mut self, loaded: Loaded) {
        match loaded {
            Loaded::Pins(pinned) => {
                self.pinned = pinned;
                self.sort_pins();
            }
            Loaded::ImportedPins(launches, pinned) => {
                self.pinned = pinned;
                self.pin_order.clone_from(&launches);
                self.imported_pins = Some(launches);
            }
            Loaded::KeptPins(moved, pinned) => {
                for launch in &mut self.pin_order {
                    if let Some((_, kept)) = moved.iter().find(|(before, _)| before == launch) {
                        launch.clone_from(kept);
                    }
                }
                self.pinned = pinned;
                self.sort_pins();
                self.moved_pins.extend(moved);
            }
            Loaded::NewPin(launch) => self.new_pins.extend(launch),
            Loaded::ImportFailed => self.import_failed = true,
            Loaded::AppName(app, name) => self.names.accept(app, name),
            other => self.icons.accept(other),
        }
    }

    fn sort_pins(&mut self) {
        let order = &self.pin_order;
        self.pinned.sort_by_key(|pinned| {
            order
                .iter()
                .position(|launch| *launch == pinned.launch)
                .unwrap_or(order.len())
        });
    }

    pub(crate) fn reorder(
        &mut self,
        dock: usize,
        moved: &AppId,
        onto: &AppId,
    ) -> Option<Vec<String>> {
        let visible: Vec<AppId> = self
            .shown
            .get(dock)?
            .items
            .iter()
            .map(|item| item.app.clone())
            .collect();
        match (self.pinned_launch(moved), self.pinned_launch(onto)) {
            (Some(moved), Some(onto)) => {
                let visible: Vec<String> = visible
                    .iter()
                    .filter_map(|app| self.pinned_launch(app))
                    .collect();
                let reordered = reorder(&mut self.pin_order, &moved, &onto, |launch| {
                    visible.contains(launch)
                });
                self.sort_pins();
                reordered.then(|| self.pin_order.clone())
            }
            (None, None) => {
                self.app_order.reorder(moved, onto, &visible);
                None
            }
            _ => None,
        }
    }

    pub(crate) fn outdated(&self) -> bool {
        open_windows::window_states() != self.seen
    }

    pub(crate) fn scenes(
        &mut self,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        flashing: &[u64],
        spaces: &[DockSpace],
        locale: Locale,
    ) -> Vec<Scene> {
        self.take_loaded();
        let foreground = open_windows::foreground();
        let mut monitor_of: HashMap<WindowId, Option<Rect>> = HashMap::new();
        let open = open_windows::open_windows(&mut self.programs);
        self.seen = open.iter().map(OpenWindow::state).collect();
        open_windows::sort_states(&mut self.seen);
        let windows: Vec<DockWindow> = open
            .into_iter()
            .map(|open| {
                let mut window = open.dock;
                if let Some(pinned) = self.pinned_app_for(&open.source) {
                    window.app = pinned;
                }
                self.sources
                    .entry(window.app.clone())
                    .or_insert(open.source);
                monitor_of.insert(window.id, open.monitor);
                window
            })
            .collect();
        self.away.retain(|window, _| {
            !monitor_of.contains_key(window) && open_windows::on_another_desktop(*window)
        });
        let placed: Vec<_> = self
            .app_order
            .arrange(
                self.order
                    .arrange(windows, |window| self.away.contains_key(&window)),
                |app| self.away.values().any(|away| away == app),
            )
            .into_iter()
            .map(|window| (monitor_of.get(&window.id).copied().flatten(), window))
            .collect();
        self.away.extend(
            placed
                .iter()
                .map(|(_, window)| (window.id, window.app.clone())),
        );
        let pinned: Vec<AppId> = self.pinned.iter().map(|pin| pin.app.clone()).collect();
        let flashing: Vec<WindowId> = flashing.iter().copied().map(WindowId).collect();
        let monitors: Vec<Rect> = spaces.iter().map(|space| space.monitor).collect();
        let shown: Vec<ShownDock> = split_by_monitor(&placed, &monitors, app_spread())
            .iter()
            .zip(spaces)
            .map(|(windows, space)| {
                let mut items = dock_items(&pinned, windows, foreground, &flashing);
                let row = SlotRow::fitting(items.len(), space.width);
                keep_what_fits(&mut items, row.apps());
                ShownDock { items, row }
            })
            .collect();
        let scenes = shown
            .iter()
            .map(|dock| self.scene_of(dock, foreground, palette, metrics, locale))
            .collect();
        let apps: HashSet<&AppId> = shown
            .iter()
            .flat_map(|dock| &dock.items)
            .map(|item| &item.app)
            .collect();
        self.icons
            .forget_closed(&apps, |window| monitor_of.contains_key(&window));
        self.names.keep_only(&apps);
        self.sources.retain(|app, _| apps.contains(app));
        self.shown = shown;
        scenes
    }

    fn scene_of(
        &mut self,
        dock: &ShownDock,
        foreground: Option<WindowId>,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Scene {
        let slots: Vec<DockSlot<'_>> = dock
            .items
            .iter()
            .map(|item| {
                let source = self.source_of(&item.app).cloned();
                DockSlot {
                    item,
                    icon: source
                        .as_ref()
                        .and_then(|source| self.icons.icon(&item.app, source, self.loader.as_ref()))
                        .or_else(|| {
                            open_windows::window_of_app(&item.app).and_then(|window| {
                                self.icons.window_icon(window, self.loader.as_ref())
                            })
                        }),
                    initial: source.as_ref().map_or('?', initial_of),
                    name: self
                        .names
                        .name(&item.app, source.as_ref(), self.loader.as_ref(), locale),
                    unread: self.unread_in(&item.app, source.as_ref()),
                }
            })
            .collect();
        dock_scene(dock.row, &slots, foreground, palette, metrics, locale)
    }

    pub(crate) fn preview(
        &mut self,
        dock: usize,
        point: Point,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<DockPreview> {
        let (anchor, item) = self.item_at(dock, point)?;
        let item = item.clone();
        let windows: Vec<PreviewWindow> = item
            .windows
            .iter()
            .take(MAX_PREVIEWS)
            .map(|&id| PreviewWindow {
                id,
                title: open_windows::title(id),
                proportion: open_windows::proportion(id),
            })
            .collect();
        let left_out = item.windows.len() - windows.len();
        let (scene, thumbnails) = preview_scene(&windows, left_out, palette, metrics, locale)
            .unwrap_or_else(|| {
                let name = self.name_of(&item.app, locale);
                (name_scene(&name, palette, metrics), Vec::new())
            });
        Some(DockPreview {
            app: item.app,
            anchor,
            scene,
            thumbnails,
        })
    }

    fn name_of(&mut self, app: &AppId, locale: Locale) -> String {
        let source = self.source_of(app).cloned();
        self.names
            .name(app, source.as_ref(), self.loader.as_ref(), locale)
    }

    pub(crate) fn run(&self, command: &DockCommand) {
        match command {
            DockCommand::Activate(window) => open_windows::activate(*window),
            DockCommand::Minimize(window) => open_windows::minimize(*window),
            DockCommand::CloseWindow(window) => open_windows::close(*window),
            DockCommand::OpenStart => system_flyouts::open_start(),
            DockCommand::OpenStartTools => system_flyouts::open_start_tools(),
            DockCommand::OpenQuickSettings => system_flyouts::open_quick_settings(),
            DockCommand::OpenNotifications => system_flyouts::open_notifications(),
            DockCommand::OpenTaskManager
            | DockCommand::OpenTaskbarSettings
            | DockCommand::OpenSoundSettings
            | DockCommand::OpenWifiSettings
            | DockCommand::OpenWifiNetworks
            | DockCommand::OpenBluetoothSettings
            | DockCommand::OpenLocationSettings => {
                if let Some(target) = system_target(command) {
                    refined_windows_shell::launch(move || Some(target));
                }
            }
            DockCommand::Launch(app) => {
                let pinned = self.pinned_launch(app);
                let source = self.sources.get(app).cloned();
                refined_windows_shell::launch(move || {
                    pinned
                        .map(pinned_apps::launch_now)
                        .or_else(|| pinned_apps::launch_of(&source?))
                });
            }
            DockCommand::CloseWindows(app) => {
                let windows = self
                    .shown
                    .get(self.menu_dock)
                    .and_then(|dock| dock.items.iter().find(|item| item.app == *app));
                for &window in windows.map_or(&[][..], |item| &item.windows) {
                    open_windows::close(window);
                }
            }
            DockCommand::ChooseWindow(_)
            | DockCommand::Pin(_)
            | DockCommand::Unpin(_)
            | DockCommand::Reorder { .. } => {}
        }
    }

    pub(crate) fn pinned_launch(&self, app: &AppId) -> Option<String> {
        self.pinned
            .iter()
            .find(|pinned| pinned.app == *app)
            .map(|pinned| pinned.launch.clone())
    }

    pub(crate) fn pinned_launches(&self, app: &AppId) -> Vec<String> {
        self.pinned
            .iter()
            .filter(|pinned| pinned.app == *app)
            .map(|pinned| pinned.launch.clone())
            .collect()
    }

    pub(crate) fn menu(
        &mut self,
        dock: usize,
        point: Point,
        palette: &Palette,
        locale: Locale,
    ) -> Option<DockMenu> {
        let (anchor, item) = self.item_at(dock, point)?;
        let menu = DockMenu {
            anchor,
            scene: menu_scene(item, palette, locale),
        };
        self.menu_dock = dock;
        Some(menu)
    }

    pub(crate) fn new_window_at(&self, dock: usize, point: Point) -> Option<DockCommand> {
        let (_, item) = self.item_at(dock, point)?;
        Some(DockCommand::Launch(item.app.clone()))
    }

    fn item_at(&self, dock: usize, point: Point) -> Option<(Area, &DockItem)> {
        let ShownDock { items, row } = self.shown.get(dock)?;
        let slot = row.at(point.x)?;
        Some((row.area(slot), items.get(slot.checked_sub(START_SLOTS)?)?))
    }

    pub(crate) fn set_badges(&mut self, reading: &TaskbarReading) {
        if self.badges != reading.badges {
            self.badges.clone_from(&reading.badges);
        }
    }

    fn unread_in(&self, app: &AppId, source: Option<&AppSource>) -> usize {
        let badge = self.badges.get(app).or_else(|| {
            let executable = source?.executable.as_deref()?.to_str()?;
            self.badges.get(&AppId::new(executable))
        });
        match badge {
            Some(Badge::Count(count)) => usize::try_from(*count).unwrap_or(usize::MAX),
            Some(Badge::Mark) | None => 0,
        }
    }

    fn source_of(&self, app: &AppId) -> Option<&AppSource> {
        self.pinned
            .iter()
            .find(|pinned| pinned.app == *app)
            .map(|pinned| &pinned.source)
            .or_else(|| self.sources.get(app))
    }

    fn pinned_app_for(&self, source: &AppSource) -> Option<AppId> {
        self.pinned
            .iter()
            .find(|pinned| has_same_id(&pinned.source, source))
            .or_else(|| {
                self.pinned
                    .iter()
                    .find(|pinned| same_app(&pinned.source, source))
            })
            .map(|pinned| pinned.app.clone())
    }
}

fn system_target(command: &DockCommand) -> Option<String> {
    let settings = match command {
        DockCommand::OpenTaskManager => return task_manager(),
        DockCommand::OpenTaskbarSettings => Some(TASKBAR_SETTINGS),
        DockCommand::OpenSoundSettings => Some(SOUND_SETTINGS),
        DockCommand::OpenWifiSettings => Some(WIFI_SETTINGS),
        DockCommand::OpenWifiNetworks => Some(WIFI_NETWORKS),
        DockCommand::OpenBluetoothSettings => Some(BLUETOOTH_SETTINGS),
        DockCommand::OpenLocationSettings => Some(LOCATION_SETTINGS),
        _ => None,
    };
    settings.map(str::to_owned)
}

/// By its full path, so a program with the same name elsewhere is never opened instead.
fn task_manager() -> Option<String> {
    let windows = std::env::var_os("SystemRoot")?;
    let path = Path::new(&windows).join("System32").join(TASK_MANAGER);
    path.to_str().map(str::to_owned)
}

fn has_same_id(pinned: &AppSource, window: &AppSource) -> bool {
    pinned.user_model_id.is_some() && window.user_model_id.is_some() && same_app(pinned, window)
}

fn same_app(pinned: &AppSource, window: &AppSource) -> bool {
    match (&pinned.user_model_id, &window.user_model_id) {
        (Some(pinned), Some(window)) => pinned.eq_ignore_ascii_case(window),
        _ => match (&pinned.executable, &window.executable) {
            (Some(pinned), Some(window)) => {
                same_path(&without_version(pinned), &without_version(window))
            }
            _ => false,
        },
    }
}

fn same_path(first: &Path, second: &Path) -> bool {
    first
        .to_string_lossy()
        .eq_ignore_ascii_case(&second.to_string_lossy())
}

fn initial_of(source: &AppSource) -> char {
    source
        .executable
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str())
        .or(source.user_model_id.as_deref())
        .and_then(|name| name.chars().next())
        .unwrap_or('?')
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn source(user_model_id: Option<&str>, executable: Option<&str>) -> AppSource {
        AppSource {
            user_model_id: user_model_id.map(str::to_owned),
            executable: executable.map(PathBuf::from),
        }
    }

    fn launches(names: &[&str]) -> Vec<String> {
        names
            .iter()
            .map(|name| format!(r"C:\Apps\{name}.exe"))
            .collect()
    }

    fn app(name: &str) -> AppId {
        AppId::new(&format!(r"C:\Apps\{name}.exe"))
    }

    fn shown(apps: &[&str]) -> ShownDock {
        ShownDock {
            items: apps
                .iter()
                .map(|name| DockItem {
                    app: app(name),
                    pinned: true,
                    windows: Vec::new(),
                    active: false,
                    flashing: false,
                })
                .collect(),
            row: SlotRow::fitting(apps.len(), 2_250),
        }
    }

    fn all_launches(dock: &TaskbarDock) -> Vec<String> {
        dock.pinned.iter().map(|pin| pin.launch.clone()).collect()
    }

    fn dock_with(pins: &[&str], visible: &[&str]) -> TaskbarDock {
        let mut dock = TaskbarDock::default();
        dock.set_pins(&launches(pins));
        dock.shown = vec![shown(pins), shown(visible)];
        dock
    }

    fn pin(name: &str, source: AppSource) -> PinnedApp {
        PinnedApp::for_tests(AppId::new(name), name, source)
    }

    #[test]
    fn a_window_joins_the_pin_with_its_id_before_one_of_the_same_program() {
        let browser = Some(r"C:\Apps\browser.exe");
        let dock = TaskbarDock {
            pinned: vec![
                pin("browser", source(None, browser)),
                pin("mail", source(Some("Mail.App"), browser)),
            ],
            ..TaskbarDock::default()
        };
        let mail = source(Some("Mail.App"), browser);
        assert_eq!(dock.pinned_app_for(&mail), Some(AppId::new("mail")));
        let other = source(Some("Other.App"), browser);
        assert_eq!(dock.pinned_app_for(&other), Some(AppId::new("browser")));
    }

    #[test]
    fn copies_of_a_pin_are_found_together() {
        let editor = || source(None, Some(r"C:\Apps\editor.exe"));
        let mut copy = pin("editor", editor());
        copy.launch = "copy".to_owned();
        let dock = TaskbarDock {
            pinned: vec![pin("editor", editor()), copy],
            ..TaskbarDock::default()
        };
        assert_eq!(
            dock.pinned_launches(&AppId::new("editor")),
            ["editor", "copy"]
        );
    }

    #[test]
    fn reordering_pins_keeps_the_ones_without_room() {
        let mut dock = dock_with(&["a", "b", "x", "c"], &["a", "b", "c"]);
        let saved = dock.reorder(1, &app("a"), &app("c")).expect("a new order");
        assert_eq!(saved, launches(&["b", "c", "a", "x"]));
        assert_eq!(all_launches(&dock), saved);
    }

    #[test]
    fn pins_that_cannot_be_read_stay_in_the_settings() {
        let mut dock = TaskbarDock::default();
        let missing = r"C:\Missing\gone.lnk".to_owned();
        let mut pins = launches(&["a", "b"]);
        pins.insert(1, missing.clone());
        dock.pin_order.clone_from(&pins);
        dock.accept(Loaded::Pins(pinned_apps::resolve_all(&launches(&[
            "a", "b",
        ]))));
        dock.shown = vec![shown(&["a", "b"])];
        let saved = dock.reorder(0, &app("b"), &app("a")).expect("a new order");
        let [a, b] = <[String; 2]>::try_from(launches(&["a", "b"])).expect("two pins");
        assert_eq!(saved, [b, a, missing]);
    }

    #[test]
    fn a_failed_import_leaves_the_pins_alone() {
        let mut dock = dock_with(&["a", "b"], &["a", "b"]);
        let before = dock.pinned.clone();
        dock.accept(Loaded::ImportFailed);
        assert_eq!(dock.pinned, before);
        assert_eq!(dock.take_imported_pins(), None);
        assert!(dock.take_import_failure());
        assert!(!dock.take_import_failure());
    }

    #[test]
    fn pins_loaded_late_keep_the_new_order() {
        let mut dock = dock_with(&["a", "b", "c"], &[]);
        let late = Loaded::Pins(dock.pinned.clone());
        dock.reorder(0, &app("c"), &app("a")).expect("a new order");
        dock.accept(late);
        assert_eq!(all_launches(&dock), launches(&["c", "a", "b"]));
    }

    #[test]
    fn an_open_app_never_changes_the_saved_pins() {
        let mut dock = dock_with(&["a", "b"], &[]);
        dock.shown[0].items.extend(shown(&["y", "z"]).items);
        for (moved, onto) in [("y", "z"), ("y", "a"), ("a", "y"), ("a", "a")] {
            assert_eq!(dock.reorder(0, &app(moved), &app(onto)), None);
        }
        assert_eq!(dock.reorder(7, &app("a"), &app("b")), None);
        assert_eq!(all_launches(&dock), launches(&["a", "b"]));
    }

    #[test]
    fn a_pin_without_an_app_id_matches_windows_of_its_executable() {
        assert!(same_app(
            &source(None, Some(r"C:\Apps\Browser\browser.exe")),
            &source(Some("Browser.Window"), Some(r"c:\apps\browser\BROWSER.EXE"))
        ));
    }

    #[test]
    fn a_pin_of_another_version_matches_the_windows_of_this_one() {
        let window = source(None, Some(r"C:\Chat\app-1.0.10\Chat.exe"));
        for pinned in [r"C:\Chat\Chat.exe", r"C:\Chat\app-1.0.9\Chat.exe"] {
            assert!(same_app(&source(None, Some(pinned)), &window), "{pinned}");
        }
        assert!(!same_app(
            &source(None, Some(r"C:\Chat\app-1.0.10\Helper.exe")),
            &window
        ));
    }

    #[test]
    fn pins_with_a_copy_keep_their_order() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let [a, b] = <[String; 2]>::try_from(launches(&["a", "b"])).expect("two pins");
        let copy = launches(&["kept"]).remove(0);
        dock.accept(Loaded::KeptPins(
            vec![(a.clone(), copy.clone())],
            pinned_apps::resolve_all(&[b.clone(), copy.clone()]),
        ));
        assert_eq!(all_launches(&dock), [copy.clone(), b]);
        assert_eq!(dock.take_moved_pins(), [(a, copy)]);
        assert_eq!(dock.take_moved_pins().len(), 0);
    }

    #[test]
    fn two_app_ids_must_match_even_with_one_executable() {
        assert!(!same_app(
            &source(Some("Browser"), Some(r"C:\Apps\browser.exe")),
            &source(Some("Browser.WebApp.Mail"), Some(r"C:\Apps\browser.exe"))
        ));
        assert!(same_app(
            &source(Some("Browser"), Some(r"C:\Apps\browser.exe")),
            &source(Some("browser"), None)
        ));
    }

    #[test]
    fn band_menu_commands_open_task_manager_and_taskbar_settings() {
        assert_eq!(
            system_target(&DockCommand::OpenTaskManager)
                .map(|path| path.to_lowercase())
                .filter(|path| path.ends_with(r"\system32\taskmgr.exe")),
            task_manager().map(|path| path.to_lowercase())
        );
        assert_eq!(
            system_target(&DockCommand::OpenTaskbarSettings).as_deref(),
            Some("ms-settings:taskbar")
        );
    }

    #[test]
    fn other_dock_commands_have_no_system_target() {
        for command in [
            DockCommand::OpenStart,
            DockCommand::OpenStartTools,
            DockCommand::OpenQuickSettings,
            DockCommand::OpenNotifications,
            DockCommand::Launch(AppId::new("editor")),
        ] {
            assert_eq!(system_target(&command), None, "{command:?}");
        }
    }

    #[test]
    fn the_initial_comes_from_the_executable_name() {
        assert_eq!(initial_of(&source(None, Some(r"C:\Apps\editor.exe"))), 'e');
        assert_eq!(initial_of(&source(Some("Mail.App"), None)), 'M');
    }
}
