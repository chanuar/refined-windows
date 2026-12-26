use std::collections::HashMap;
use std::path::Path;

use refined_windows_core::dock::{
    AppId, DockCommand, DockItem, DockMenu, DockPreview, DockWindow, WindowId, WindowOrder,
    dock_items,
};
use refined_windows_core::scene::{Point, Scene, TextMetrics};

use crate::app_icons::AppIcons;
use crate::dock_scenes::{
    DockSlot, MAX_PREVIEWS, PreviewWindow, START_SLOTS, dock_scene, menu_scene, preview_scene,
    slot_area, slot_at,
};
use crate::open_windows::{self, AppSource};
use crate::pinned_apps::{self, PinnedApp};
use crate::system_flyouts;
use crate::theme::Palette;

#[derive(Default)]
pub(crate) struct TaskbarDock {
    order: WindowOrder,
    icons: AppIcons,
    pinned: Vec<PinnedApp>,
    sources: HashMap<AppId, AppSource>,
    shown: Vec<DockItem>,
}

impl TaskbarDock {
    pub(crate) fn set_pins(&mut self, launches: &[String]) {
        self.pinned = launches
            .iter()
            .filter_map(|launch| pinned_apps::resolve(launch))
            .collect();
    }

    pub(crate) fn scene(
        &mut self,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        flashing: &[u64],
    ) -> Scene {
        let foreground = open_windows::foreground();
        let windows: Vec<DockWindow> = open_windows::open_windows()
            .into_iter()
            .map(|open| {
                let mut window = open.dock;
                if let Some(pinned) = self.pinned_app_for(&open.source) {
                    window.app = pinned;
                }
                self.sources
                    .entry(window.app.clone())
                    .or_insert(open.source);
                window
            })
            .collect();
        let arranged = self.order.arrange(windows);
        let pinned: Vec<AppId> = self
            .pinned
            .iter()
            .filter_map(|app| app.source.app_id())
            .collect();
        let flashing: Vec<WindowId> = flashing.iter().copied().map(WindowId).collect();
        let items = dock_items(&pinned, &arranged, foreground, &flashing);
        let slots: Vec<DockSlot<'_>> = items
            .iter()
            .map(|item| {
                let source = self.source_of(&item.app).cloned();
                DockSlot {
                    item,
                    icon: source
                        .as_ref()
                        .and_then(|source| self.icons.icon(&item.app, source)),
                    initial: source.as_ref().map_or('?', initial_of),
                }
            })
            .collect();
        let scene = dock_scene(&slots, foreground, palette, metrics);
        self.shown = items;
        scene
    }

    pub(crate) fn preview(&self, point: Point, palette: &Palette) -> Option<DockPreview> {
        let index = self.item_at(point)?;
        let windows: Vec<PreviewWindow> = self.shown[index]
            .windows
            .iter()
            .take(MAX_PREVIEWS)
            .map(|&id| PreviewWindow {
                id,
                title: open_windows::title(id),
            })
            .collect();
        let (scene, thumbnails) = preview_scene(&windows, palette)?;
        Some(DockPreview {
            anchor: slot_area(index + START_SLOTS),
            scene,
            thumbnails,
        })
    }

    pub(crate) fn run(&self, command: &DockCommand) {
        match command {
            DockCommand::Activate(window) => open_windows::activate(*window),
            DockCommand::Minimize(window) => open_windows::minimize(*window),
            DockCommand::OpenStart => system_flyouts::open_start(),
            DockCommand::OpenQuickSettings => system_flyouts::open_quick_settings(),
            DockCommand::OpenNotifications => system_flyouts::open_notifications(),
            DockCommand::Launch(app) => {
                if let Some(target) = self.launch_target(app) {
                    open_windows::launch(&target);
                }
            }
            DockCommand::CloseWindows(app) => {
                let windows = self.shown.iter().find(|item| item.app == *app);
                for &window in windows.map_or(&[][..], |item| &item.windows) {
                    open_windows::close(window);
                }
            }
            DockCommand::Pin(_) | DockCommand::Unpin(_) => {}
        }
    }

    pub(crate) fn launch_target(&self, app: &AppId) -> Option<String> {
        self.pinned_launch(app)
            .or_else(|| self.sources.get(app).and_then(pinned_apps::launch_for))
    }

    pub(crate) fn pinned_launch(&self, app: &AppId) -> Option<String> {
        self.pinned
            .iter()
            .find(|pinned| pinned.source.app_id().as_ref() == Some(app))
            .map(|pinned| pinned.launch.clone())
    }

    pub(crate) fn menu(&self, point: Point, palette: &Palette) -> Option<DockMenu> {
        let index = self.item_at(point)?;
        Some(DockMenu {
            anchor: slot_area(index + START_SLOTS),
            scene: menu_scene(&self.shown[index], palette),
        })
    }

    pub(crate) fn new_window_at(&self, point: Point) -> Option<DockCommand> {
        let index = self.item_at(point)?;
        Some(DockCommand::Launch(self.shown[index].app.clone()))
    }

    fn item_at(&self, point: Point) -> Option<usize> {
        slot_at(point.x, self.shown.len() + START_SLOTS)?.checked_sub(START_SLOTS)
    }

    fn source_of(&self, app: &AppId) -> Option<&AppSource> {
        self.pinned
            .iter()
            .find(|pinned| pinned.source.app_id().as_ref() == Some(app))
            .map(|pinned| &pinned.source)
            .or_else(|| self.sources.get(app))
    }

    fn pinned_app_for(&self, source: &AppSource) -> Option<AppId> {
        self.pinned
            .iter()
            .find(|pinned| same_app(&pinned.source, source))
            .and_then(|pinned| pinned.source.app_id())
    }
}

fn same_app(pinned: &AppSource, window: &AppSource) -> bool {
    match (&pinned.user_model_id, &window.user_model_id) {
        (Some(pinned), Some(window)) => pinned.eq_ignore_ascii_case(window),
        _ => match (&pinned.executable, &window.executable) {
            (Some(pinned), Some(window)) => same_path(pinned, window),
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

    #[test]
    fn a_pin_without_an_app_id_matches_windows_of_its_executable() {
        assert!(same_app(
            &source(None, Some(r"C:\Apps\Browser\browser.exe")),
            &source(Some("Browser.Window"), Some(r"c:\apps\browser\BROWSER.EXE"))
        ));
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
    fn the_initial_comes_from_the_executable_name() {
        assert_eq!(initial_of(&source(None, Some(r"C:\Apps\editor.exe"))), 'e');
        assert_eq!(initial_of(&source(Some("Mail.App"), None)), 'M');
    }
}
