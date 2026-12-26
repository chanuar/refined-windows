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
    pub anchor: Area,
    pub scene: Scene,
    pub thumbnails: Vec<Thumbnail>,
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
    Minimize(WindowId),
    OpenStart,
    OpenQuickSettings,
    OpenNotifications,
    CloseWindows(AppId),
    Pin(AppId),
    Unpin(AppId),
}

#[derive(Debug, Default)]
pub struct WindowOrder(Vec<WindowId>);

impl WindowOrder {
    pub fn arrange(&mut self, mut windows: Vec<DockWindow>) -> Vec<DockWindow> {
        self.0
            .retain(|known| windows.iter().any(|window| window.id == *known));
        for window in &windows {
            if !self.0.contains(&window.id) {
                self.0.push(window.id);
            }
        }
        windows.sort_by_key(|window| self.0.iter().position(|known| *known == window.id));
        windows
    }
}

pub fn dock_items(
    pinned: &[AppId],
    windows: &[DockWindow],
    foreground: Option<WindowId>,
    flashing: &[WindowId],
) -> Vec<DockItem> {
    let mut items: Vec<DockItem> = pinned
        .iter()
        .map(|app| DockItem {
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

pub fn on_click(item: &DockItem, foreground: Option<WindowId>) -> DockCommand {
    let Some(&first) = item.windows.first() else {
        return DockCommand::Launch(item.app.clone());
    };
    let Some(current) = foreground
        .and_then(|foreground| item.windows.iter().position(|window| *window == foreground))
    else {
        return DockCommand::Activate(first);
    };
    if item.windows.len() == 1 {
        return DockCommand::Minimize(first);
    }
    DockCommand::Activate(item.windows[(current + 1) % item.windows.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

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
        order.arrange(vec![window(1, "a"), window(2, "b")]);
        let arranged = order.arrange(vec![window(3, "c"), window(2, "b"), window(1, "a")]);
        let ids: Vec<u64> = arranged.iter().map(|window| window.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn closed_windows_leave_the_order() {
        let mut order = WindowOrder::default();
        order.arrange(vec![window(1, "a"), window(2, "b")]);
        order.arrange(vec![window(2, "b")]);
        let arranged = order.arrange(vec![window(1, "a"), window(2, "b")]);
        let ids: Vec<u64> = arranged.iter().map(|window| window.id.0).collect();
        assert_eq!(ids, vec![2, 1]);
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
            on_click(&item(&[4, 5]), Some(WindowId(9))),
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
    fn clicking_the_foreground_app_cycles_through_its_windows() {
        assert_eq!(
            on_click(&item(&[4, 5, 6]), Some(WindowId(5))),
            DockCommand::Activate(WindowId(6))
        );
        assert_eq!(
            on_click(&item(&[4, 5, 6]), Some(WindowId(6))),
            DockCommand::Activate(WindowId(4))
        );
    }
}
