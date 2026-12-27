use std::time::Duration;

use refined_windows_core::dock::{DockMenu, DockPreview, DockSpace};
use refined_windows_core::hotkey::Hotkey;
use refined_windows_core::scene::{Action, ColorMode, Point, Scene, TextMetrics};
use refined_windows_core::text_field::TextEdit;

#[derive(Debug, Clone, PartialEq)]
pub struct PillView {
    pub scene: Scene,
    pub name: String,
}

#[derive(Debug, Clone, Copy)]
pub struct WindowNames {
    pub settings: &'static str,
    pub clock: &'static str,
    pub tray: &'static str,
    pub sound: &'static str,
    pub connections: &'static str,
    pub start: &'static str,
    pub dock_menu: &'static str,
    pub band_menu: &'static str,
    pub preview: &'static str,
    pub switch: &'static str,
}

pub trait Presenter {
    fn refresh(&mut self, pills: &mut Pills<'_>);

    fn window_names(&self) -> WindowNames;

    fn panel(&mut self, _pill: usize, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    fn settings(&mut self, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    /// `room` is the height there is above the bar.
    fn clock_panel(&mut self, _metrics: &dyn TextMetrics, _room: f32) -> Option<Scene> {
        None
    }

    /// The keyboard moved to something of the open panel, which may be out of sight.
    fn focused(&mut self, _action: &Action) {}

    fn tray(&mut self, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    fn sound(&mut self, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    fn sound_panel_shown(&mut self, _shown: bool) {}

    fn connections(&mut self, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    fn connections_panel_shown(&mut self, _shown: bool) {}

    fn has_start_menu(&self) -> bool {
        false
    }

    /// `room` is the height there is above the bar.
    fn start_menu(&mut self, _metrics: &dyn TextMetrics, _room: f32) -> Option<Scene> {
        None
    }

    fn start_menu_shown(&mut self, _shown: bool) {}

    fn typed(&mut self, _edit: &TextEdit) {}

    /// Whether there was a step to undo before leaving the Start menu.
    fn step_back_in_start(&mut self) -> bool {
        false
    }

    fn shown_changed(&mut self, _shown: bool) {}

    /// A pill without anything to show yet counts as in sight when its bar is.
    fn pills_in_sight(&mut self, _bar_in_sight: bool, _in_sight: &[bool]) {}

    fn clock_changed(&mut self) {}

    /// Whether something drawn depends on what changed.
    fn windows_settings_changed(&mut self) -> bool {
        false
    }

    fn act(&mut self, _action: &Action) {}

    fn take_cards(&mut self, _metrics: &dyn TextMetrics) -> Vec<PillView> {
        Vec::new()
    }

    fn tick(&self) -> Option<Duration> {
        None
    }

    fn color_mode_changed(&mut self, _mode: ColorMode) {}

    fn hotkey_recording(&mut self, _recording: bool) {}

    fn panel_opened(&mut self, _pill: Option<usize>, _elapsed: Duration) {}

    fn panel_closed(&mut self) {}

    fn hotkey_changed(&mut self, _hotkey: Hotkey, _registered: bool) {}

    fn space_action(&self, _pill: usize) -> Option<Action> {
        None
    }

    fn own_taskbar(&mut self) -> bool {
        false
    }

    fn taskbar_islands(&self) -> bool {
        false
    }

    fn dock_outdated(&self) -> bool {
        false
    }

    fn docks(
        &mut self,
        _metrics: &dyn TextMetrics,
        _flashing: &[u64],
        _spaces: &[DockSpace],
    ) -> Vec<PillView> {
        Vec::new()
    }

    fn dock_preview(&mut self, _dock: usize, _point: Point) -> Option<DockPreview> {
        None
    }

    fn dock_menu(&mut self, _dock: usize, _point: Point) -> Option<DockMenu> {
        None
    }

    fn band_menu(&mut self, _metrics: &dyn TextMetrics) -> Option<Scene> {
        None
    }

    fn dock_new_window(&mut self, _dock: usize, _point: Point) -> Option<Action> {
        None
    }

    fn status(&mut self, _metrics: &dyn TextMetrics) -> Option<PillView> {
        None
    }
}

pub struct Pills<'a> {
    views: &'a mut [Option<PillView>],
    changed: Vec<usize>,
    metrics: &'a dyn TextMetrics,
}

impl<'a> Pills<'a> {
    pub(crate) fn new(views: &'a mut [Option<PillView>], metrics: &'a dyn TextMetrics) -> Self {
        Self {
            views,
            changed: Vec::new(),
            metrics,
        }
    }

    pub fn metrics(&self) -> &dyn TextMetrics {
        self.metrics
    }

    pub fn set(&mut self, pill: usize, view: Option<PillView>) {
        if let Some(current) = self.views.get_mut(pill)
            && *current != view
        {
            *current = view;
            self.changed.push(pill);
        }
    }

    pub(crate) fn into_changed(self) -> Vec<usize> {
        self.changed
    }
}
