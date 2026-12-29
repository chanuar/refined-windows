use crate::layout::Rect;
use crate::scene::{Area, Scene};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppId(String);

impl AppId {
    pub fn new(raw: &str) -> Self {
        Self(raw.trim().to_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockSpace {
    pub monitor: Rect,
    pub width: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumbnail {
    pub window: WindowId,
    pub area: Area,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockMenu {
    pub anchor: Area,
    pub scene: Scene,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockPreview {
    pub app: AppId,
    pub anchor: Area,
    pub scene: Scene,
    pub thumbnails: Vec<Thumbnail>,
}

impl DockPreview {
    /// The same app with some of the same windows, or still without any.
    pub fn continues(&self, other: &Self) -> bool {
        if self.thumbnails.is_empty() && other.thumbnails.is_empty() {
            return self.app == other.app;
        }
        self.thumbnails.iter().any(|thumbnail| {
            other
                .thumbnails
                .iter()
                .any(|candidate| candidate.window == thumbnail.window)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors an independent window style the taskbar looks at"
)]
pub struct WindowTraits {
    pub visible: bool,
    pub cloaked: bool,
    pub owned: bool,
    pub tool_window: bool,
    pub app_window: bool,
    pub no_activate: bool,
}

impl WindowTraits {
    pub const fn shows_in_taskbar(self) -> bool {
        if !self.visible || self.cloaked || self.tool_window {
            return false;
        }
        self.app_window || (!self.owned && !self.no_activate)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockWindow {
    pub id: WindowId,
    pub app: AppId,
    pub minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockItem {
    pub app: AppId,
    pub pinned: bool,
    pub windows: Vec<WindowId>,
    pub active: bool,
    pub flashing: bool,
}

impl DockItem {
    pub fn running(&self) -> bool {
        !self.windows.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockCommand {
    Launch(AppId),
    Activate(WindowId),
    /// Shows the windows of the app, to choose one.
    ChooseWindow(AppId),
    Minimize(WindowId),
    OpenStart,
    OpenStartTools,
    OpenQuickSettings,
    OpenNotifications,
    OpenTaskManager,
    OpenTaskbarSettings,
    OpenSoundSettings,
    OpenWifiSettings,
    OpenWifiNetworks,
    OpenBluetoothSettings,
    OpenLocationSettings,
    CloseWindow(WindowId),
    CloseWindows(AppId),
    Pin(AppId),
    Unpin(AppId),
    Reorder {
        dock: usize,
        moved: AppId,
        onto: AppId,
    },
}

impl DockCommand {
    /// Such a panel closes with the same button, so it is left open for the command.
    pub const fn toggles_a_windows_flyout(&self) -> bool {
        matches!(
            self,
            Self::OpenStart
                | Self::OpenStartTools
                | Self::OpenQuickSettings
                | Self::OpenNotifications
        )
    }
}

#[derive(Debug, Default)]
pub struct WindowOrder(Vec<WindowId>);

impl WindowOrder {
    /// Windows that are away, on another desktop, keep their place for when they come back.
    pub fn arrange(
        &mut self,
        mut windows: Vec<DockWindow>,
        is_away: impl Fn(WindowId) -> bool,
    ) -> Vec<DockWindow> {
        self.0
            .retain(|known| windows.iter().any(|window| window.id == *known) || is_away(*known));
        for window in &windows {
            if !self.0.contains(&window.id) {
                self.0.push(window.id);
            }
        }
        windows.sort_by_key(|window| self.0.iter().position(|known| *known == window.id));
        windows
    }
}

/// Where Windows shows an open app when there are several taskbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSpread {
    EveryTaskbar,
    MainAndItsOwn,
    OnlyItsOwn,
}

impl AppSpread {
    #[must_use]
    pub const fn from_windows_setting(mode: Option<u32>) -> Self {
        match mode {
            Some(1) => Self::MainAndItsOwn,
            Some(2) => Self::OnlyItsOwn,
            _ => Self::EveryTaskbar,
        }
    }

    const fn shows_in(self, dock: usize, own: usize) -> bool {
        match self {
            Self::EveryTaskbar => true,
            Self::MainAndItsOwn => dock == 0 || dock == own,
            Self::OnlyItsOwn => dock == own,
        }
    }
}

pub fn split_by_monitor(
    windows: &[(Option<Rect>, DockWindow)],
    monitors: &[Rect],
    spread: AppSpread,
) -> Vec<Vec<DockWindow>> {
    let own_dock = |monitor: Option<Rect>| {
        monitor
            .and_then(|monitor| monitors.iter().position(|docked| *docked == monitor))
            .unwrap_or_default()
    };
    (0..monitors.len().max(1))
        .map(|dock| {
            windows
                .iter()
                .filter(|(monitor, _)| spread.shows_in(dock, own_dock(*monitor)))
                .map(|(_, window)| window.clone())
                .collect()
        })
        .collect()
}

pub fn dock_items(
    pinned: &[AppId],
    windows: &[DockWindow],
    foreground: Option<WindowId>,
    flashing: &[WindowId],
) -> Vec<DockItem> {
    let mut items: Vec<DockItem> = pinned
        .iter()
        .enumerate()
        .filter(|(index, app)| !pinned[..*index].contains(app))
        .map(|(_, app)| DockItem {
            app: app.clone(),
            pinned: true,
            windows: Vec::new(),
            active: false,
            flashing: false,
        })
        .collect();
    for window in windows {
        let position = if let Some(position) = items.iter().position(|item| item.app == window.app)
        {
            position
        } else {
            items.push(DockItem {
                app: window.app.clone(),
                pinned: false,
                windows: Vec::new(),
                active: false,
                flashing: false,
            });
            items.len() - 1
        };
        let item = &mut items[position];
        item.windows.push(window.id);
        item.active |= foreground == Some(window.id);
        item.flashing |= flashing.contains(&window.id);
    }
    items
}

pub fn keep_what_fits(items: &mut Vec<DockItem>, limit: usize) {
    while items.len() > limit {
        let dropped = items
            .iter()
            .rposition(|item| !item.running())
            .or_else(|| {
                items
                    .iter()
                    .rposition(|item| !item.active && !item.flashing)
            })
            .unwrap_or(items.len() - 1);
        items.remove(dropped);
    }
}

pub const fn on_right_click(command: &DockCommand) -> Option<DockCommand> {
    match command {
        DockCommand::OpenStart => Some(DockCommand::OpenStartTools),
        _ => None,
    }
}

pub fn on_click(item: &DockItem, foreground: Option<WindowId>) -> DockCommand {
    let Some(&first) = item.windows.first() else {
        return DockCommand::Launch(item.app.clone());
    };
    if item.windows.len() > 1 {
        DockCommand::ChooseWindow(item.app.clone())
    } else if foreground == Some(first) {
        DockCommand::Minimize(first)
    } else {
        DockCommand::Activate(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Size;

    #[test]
    fn only_the_buttons_of_windows_panels_find_them_open() {
        assert!(DockCommand::OpenStart.toggles_a_windows_flyout());
        assert!(DockCommand::OpenStartTools.toggles_a_windows_flyout());
        assert!(DockCommand::OpenQuickSettings.toggles_a_windows_flyout());
        assert!(DockCommand::OpenNotifications.toggles_a_windows_flyout());
        assert!(!DockCommand::Activate(WindowId(1)).toggles_a_windows_flyout());
        assert!(!DockCommand::OpenTaskManager.toggles_a_windows_flyout());
    }

    fn window(id: u64, app: &str) -> DockWindow {
        DockWindow {
            id: WindowId(id),
            app: AppId::new(app),
            minimized: false,
        }
    }

    fn visible() -> WindowTraits {
        WindowTraits {
            visible: true,
            ..WindowTraits::default()
        }
    }

    fn preview_of(windows: &[u64]) -> DockPreview {
        DockPreview {
            app: AppId::new("notes"),
            anchor: Area::new(0.0, 0.0, 44.0, 36.0),
            scene: Scene::new(Size {
                width: 100.0,
                height: 100.0,
            }),
            thumbnails: windows
                .iter()
                .map(|&id| Thumbnail {
                    window: WindowId(id),
                    area: Area::new(0.0, 0.0, 10.0, 10.0),
                })
                .collect(),
        }
    }

    #[test]
    fn a_preview_continues_while_a_card_stays_or_the_app_has_none() {
        assert!(preview_of(&[1, 2]).continues(&preview_of(&[2])));
        assert!(!preview_of(&[1, 2]).continues(&preview_of(&[3])));
        assert!(!preview_of(&[]).continues(&preview_of(&[1])));
        assert!(preview_of(&[]).continues(&preview_of(&[])));
        let another_app = DockPreview {
            app: AppId::new("mail"),
            ..preview_of(&[])
        };
        assert!(!preview_of(&[]).continues(&another_app));
    }

    #[test]
    fn app_ids_ignore_case_and_spaces() {
        assert_eq!(
            AppId::new(" C:\\Apps\\Editor.EXE "),
            AppId::new("c:\\apps\\editor.exe")
        );
    }

    #[test]
    fn a_plain_visible_window_shows_in_the_taskbar() {
        assert!(visible().shows_in_taskbar());
    }

    #[test]
    fn hidden_cloaked_and_tool_windows_stay_out() {
        for traits in [
            WindowTraits {
                visible: false,
                ..visible()
            },
            WindowTraits {
                cloaked: true,
                ..visible()
            },
            WindowTraits {
                tool_window: true,
                app_window: true,
                ..visible()
            },
        ] {
            assert!(!traits.shows_in_taskbar(), "{traits:?}");
        }
    }

    #[test]
    fn owned_windows_show_only_when_they_ask_to() {
        let owned = WindowTraits {
            owned: true,
            ..visible()
        };
        assert!(!owned.shows_in_taskbar());
        assert!(
            WindowTraits {
                app_window: true,
                ..owned
            }
            .shows_in_taskbar()
        );
    }

    #[test]
    fn windows_that_never_activate_stay_out_unless_they_ask_to() {
        let quiet = WindowTraits {
            no_activate: true,
            ..visible()
        };
        assert!(!quiet.shows_in_taskbar());
        assert!(
            WindowTraits {
                app_window: true,
                ..quiet
            }
            .shows_in_taskbar()
        );
    }

    #[test]
    fn pinned_apps_come_first_and_running_apps_follow_in_arrival_order() {
        let items = dock_items(
            &[AppId::new("editor"), AppId::new("browser")],
            &[
                window(1, "terminal"),
                window(2, "browser"),
                window(3, "chat"),
            ],
            None,
            &[],
        );
        let apps: Vec<&str> = items.iter().map(|item| item.app.as_str()).collect();
        assert_eq!(apps, vec!["editor", "browser", "terminal", "chat"]);
        assert!(items[0].pinned && !items[0].running());
        assert!(items[1].pinned && items[1].running());
        assert!(!items[2].pinned && items[2].running());
    }

    #[test]
    fn an_app_pinned_twice_gets_one_item() {
        let editor = AppId::new("editor");
        let browser = AppId::new("browser");
        let items = dock_items(&[editor.clone(), browser, editor], &[], None, &[]);
        let apps: Vec<&str> = items.iter().map(|item| item.app.as_str()).collect();
        assert_eq!(apps, ["editor", "browser"]);
    }

    #[test]
    fn windows_of_one_app_share_an_item() {
        let items = dock_items(
            &[],
            &[window(1, "browser"), window(2, "browser")],
            None,
            &[],
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].windows, vec![WindowId(1), WindowId(2)]);
    }

    #[test]
    fn the_foreground_and_flashing_windows_mark_their_item() {
        let items = dock_items(
            &[],
            &[window(1, "browser"), window(2, "chat")],
            Some(WindowId(1)),
            &[WindowId(2)],
        );
        assert!(items[0].active && !items[0].flashing);
        assert!(!items[1].active && items[1].flashing);
    }

    #[test]
    fn arrival_order_survives_z_order_changes() {
        let mut order = WindowOrder::default();
        order.arrange(vec![window(1, "a"), window(2, "b")], nothing_away);
        let arranged = order.arrange(
            vec![window(3, "c"), window(2, "b"), window(1, "a")],
            nothing_away,
        );
        let ids: Vec<u64> = arranged.iter().map(|window| window.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn windows_on_another_desktop_keep_their_place() {
        let mut order = WindowOrder::default();
        order.arrange(vec![window(1, "a"), window(2, "b")], nothing_away);
        order.arrange(vec![window(2, "b")], |away| away == WindowId(1));
        let arranged = order.arrange(vec![window(2, "b"), window(1, "a")], nothing_away);
        assert_eq!(arranged[0].id, WindowId(1));
    }

    const fn nothing_away(_: WindowId) -> bool {
        false
    }

    #[test]
    fn closed_windows_leave_the_order() {
        let mut order = WindowOrder::default();
        order.arrange(vec![window(1, "a"), window(2, "b")], nothing_away);
        order.arrange(vec![window(2, "b")], nothing_away);
        let arranged = order.arrange(vec![window(1, "a"), window(2, "b")], nothing_away);
        let ids: Vec<u64> = arranged.iter().map(|window| window.id.0).collect();
        assert_eq!(ids, vec![2, 1]);
    }

    const PRIMARY: Rect = Rect {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    const LEFT: Rect = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    const RIGHT: Rect = Rect {
        left: 2560,
        top: 0,
        right: 4480,
        bottom: 1440,
    };

    fn ids(dock: &[DockWindow]) -> Vec<u64> {
        dock.iter().map(|window| window.id.0).collect()
    }

    #[test]
    fn each_window_goes_to_the_dock_of_its_monitor() {
        let docks = split_by_monitor(
            &[
                (Some(LEFT), window(1, "a")),
                (Some(PRIMARY), window(2, "b")),
                (Some(LEFT), window(3, "c")),
            ],
            &[PRIMARY, LEFT],
            AppSpread::OnlyItsOwn,
        );
        assert_eq!(docks.len(), 2);
        assert_eq!(ids(&docks[0]), vec![2]);
        assert_eq!(ids(&docks[1]), vec![1, 3]);
    }

    #[test]
    fn the_windows_setting_decides_which_docks_show_a_window() {
        let windows = [
            (Some(PRIMARY), window(1, "a")),
            (Some(LEFT), window(2, "b")),
        ];
        let shown = |mode| -> Vec<Vec<u64>> {
            let spread = AppSpread::from_windows_setting(mode);
            split_by_monitor(&windows, &[PRIMARY, LEFT], spread)
                .iter()
                .map(|dock| ids(dock))
                .collect()
        };
        assert_eq!(shown(None), [[1, 2], [1, 2]]);
        assert_eq!(shown(Some(0)), shown(None));
        assert_eq!(shown(Some(1)), [vec![1, 2], vec![2]]);
        assert_eq!(shown(Some(2)), [[1], [2]]);
    }

    #[test]
    fn windows_on_a_monitor_without_a_dock_go_to_the_primary_dock() {
        let docks = split_by_monitor(
            &[
                (Some(RIGHT), window(1, "a")),
                (None, window(2, "b")),
                (Some(LEFT), window(3, "c")),
            ],
            &[PRIMARY, LEFT],
            AppSpread::OnlyItsOwn,
        );
        assert_eq!(ids(&docks[0]), vec![1, 2]);
        assert_eq!(ids(&docks[1]), vec![3]);
    }

    #[test]
    fn without_known_monitors_one_dock_holds_every_window() {
        let docks = split_by_monitor(
            &[(Some(LEFT), window(1, "a")), (None, window(2, "b"))],
            &[],
            AppSpread::OnlyItsOwn,
        );
        assert_eq!(docks.len(), 1);
        assert_eq!(ids(&docks[0]), vec![1, 2]);
    }

    #[test]
    fn a_dock_with_no_windows_on_its_monitor_stays_empty() {
        let docks = split_by_monitor(
            &[(Some(PRIMARY), window(1, "a"))],
            &[PRIMARY, LEFT],
            AppSpread::OnlyItsOwn,
        );
        assert_eq!(ids(&docks[0]), vec![1]);
        assert_eq!(ids(&docks[1]), Vec::<u64>::new());
    }

    fn item(windows: &[u64]) -> DockItem {
        DockItem {
            app: AppId::new("browser"),
            pinned: true,
            windows: windows.iter().copied().map(WindowId).collect(),
            active: false,
            flashing: false,
        }
    }

    #[test]
    fn clicking_an_app_without_windows_launches_it() {
        assert_eq!(
            on_click(&item(&[]), None),
            DockCommand::Launch(AppId::new("browser"))
        );
    }

    #[test]
    fn clicking_a_background_app_brings_its_window_forward() {
        assert_eq!(
            on_click(&item(&[4]), Some(WindowId(9))),
            DockCommand::Activate(WindowId(4))
        );
    }

    #[test]
    fn clicking_the_foreground_app_minimizes_its_only_window() {
        assert_eq!(
            on_click(&item(&[4]), Some(WindowId(4))),
            DockCommand::Minimize(WindowId(4))
        );
    }

    #[test]
    fn clicking_an_app_with_several_windows_lets_you_choose() {
        for foreground in [None, Some(WindowId(5)), Some(WindowId(9))] {
            assert_eq!(
                on_click(&item(&[4, 5, 6]), foreground),
                DockCommand::ChooseWindow(AppId::new("browser"))
            );
        }
    }

    #[test]
    fn a_right_click_on_start_opens_its_tools_and_apps_keep_their_menu() {
        assert_eq!(
            on_right_click(&DockCommand::OpenStart),
            Some(DockCommand::OpenStartTools)
        );
        assert_eq!(on_right_click(&DockCommand::Activate(WindowId(1))), None);
        assert_eq!(
            on_right_click(&DockCommand::Launch(AppId::new("editor"))),
            None
        );
    }

    #[test]
    fn a_full_dock_drops_idle_pins_first_and_keeps_the_app_in_use() {
        let named = |app: &str, windows: &[u64], active: bool| DockItem {
            app: AppId::new(app),
            pinned: windows.is_empty(),
            windows: windows.iter().copied().map(WindowId).collect(),
            active,
            flashing: false,
        };
        let mut items = vec![
            named("idle", &[], false),
            named("editor", &[1], false),
            named("other idle", &[], false),
            named("music", &[2], false),
            named("game", &[3], true),
        ];
        let left = |items: &[DockItem]| -> Vec<String> {
            items
                .iter()
                .map(|item| item.app.as_str().to_owned())
                .collect()
        };
        keep_what_fits(&mut items, 9);
        assert_eq!(items.len(), 5);
        keep_what_fits(&mut items, 4);
        assert_eq!(left(&items), ["idle", "editor", "music", "game"]);
        keep_what_fits(&mut items, 2);
        assert_eq!(left(&items), ["editor", "game"]);
        keep_what_fits(&mut items, 1);
        assert_eq!(left(&items), ["game"]);
        keep_what_fits(&mut items, 0);
        assert_eq!(items, Vec::<DockItem>::new());
    }
}
