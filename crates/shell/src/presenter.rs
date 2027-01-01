use std::time::{Duration, Instant};

use refined_windows_core::dock::{DockMenu, DockPreview, DockSpace};
use refined_windows_core::hotkey::{Hotkey, Shortcut};
use refined_windows_core::scene::{Action, ColorMode, Point, Scene, TextMetrics};
use refined_windows_core::text_field::TextEdit;

use crate::clipboard::ClipboardVersion;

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
    pub clipboard: &'static str,
    pub dock_menu: &'static str,
    pub band_menu: &'static str,
    pub preview: &'static str,
    pub switch: &'static str,
}

/// Whether the clipboard came to have what was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyToPaste {
    Yes {
        version: ClipboardVersion,
        /// Later than this it would land in whatever the user is doing by then.
        until: Instant,
    },
    No,
}

pub trait Presenter {
    fn refresh(&mut self, pills: &mut Pills<'_>);

    fn window_names(&self) -> WindowNames;

    fn panel(&mut self, pill: usize, metrics: &dyn TextMetrics) -> Option<Scene>;

    fn settings(&mut self, metrics: &dyn TextMetrics) -> Option<Scene>;

    /// `room` is the height there is above the bar.
    fn clock_panel(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene>;

    /// The keyboard moved to something of the open panel, which may be out of sight.
    fn focused(&mut self, action: &Action);

    fn tray(&mut self, metrics: &dyn TextMetrics) -> Option<Scene>;

    fn sound(&mut self, metrics: &dyn TextMetrics) -> Option<Scene>;

    fn sound_panel_shown(&mut self, shown: bool);

    fn connections(&mut self, metrics: &dyn TextMetrics) -> Option<Scene>;

    fn connections_panel_shown(&mut self, shown: bool);

    fn has_start_menu(&self) -> bool;

    /// Whether the Windows key opens it too.
    fn start_opens_with_windows_key(&self) -> bool;

    /// `room` is the height there is above the bar.
    fn start_menu(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene>;

    fn start_menu_shown(&mut self, shown: bool);

    fn typed_in_start(&mut self, edit: &TextEdit);

    fn typed_in_connections(&mut self, edit: &TextEdit);

    fn typed_in_claude(&mut self, edit: &TextEdit);

    /// The pill whose panel is ready to start a task.
    fn claude_task_pill(&self) -> Option<usize>;
    /// The pill whose panel has to open, told once, because the user has to choose a folder.
    fn take_claude_question(&mut self) -> Option<usize>;

    /// The others stay free for the rest of the programs.
    fn uses_shortcut(&self, shortcut: Shortcut) -> bool;

    /// Whether there was a step to undo before leaving the Start menu.
    fn step_back_in_start(&mut self) -> bool;

    /// `room` is the height there is above the bar.
    fn clipboard_panel(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<Scene>;

    fn clipboard_panel_shown(&mut self, shown: bool);

    fn typed_in_clipboard(&mut self, edit: &TextEdit);

    /// Whether there was a step to undo before leaving the clipboard panel.
    fn step_back_in_clipboard(&mut self) -> bool;

    /// Whether the chosen item is in the clipboard already, told once.
    fn take_ready_to_paste(&mut self) -> Option<ReadyToPaste>;

    fn shown_changed(&mut self, shown: bool);

    /// A pill without anything to show yet counts as in sight when its bar is.
    fn pills_in_sight(&mut self, bar_in_sight: bool, in_sight: &[bool]);

    fn clock_changed(&mut self);

    /// Whether something drawn depends on what changed.
    fn windows_settings_changed(&mut self) -> bool;

    fn act(&mut self, action: &Action);

    fn take_cards(&mut self, metrics: &dyn TextMetrics) -> Vec<PillView>;

    /// The card of a session that waits, and the pill it comes from. `room` is the height there is
    /// above the bar.
    fn request_card(&mut self, metrics: &dyn TextMetrics, room: f32) -> Option<(usize, PillView)>;

    fn request_card_hovered(&mut self, hovered: bool);

    fn tick(&self) -> Option<Duration>;

    fn color_mode_changed(&mut self, mode: ColorMode);

    fn hotkey_recording(&mut self, recording: Option<Shortcut>);

    fn panel_opened(&mut self, pill: Option<usize>, elapsed: Duration);

    fn panel_closed(&mut self);

    fn hotkey_changed(&mut self, shortcut: Shortcut, hotkey: Hotkey, registered: bool);

    fn space_action(&self, pill: usize) -> Option<Action>;

    fn own_taskbar(&mut self) -> bool;

    fn taskbar_islands(&self) -> bool;

    fn dock_outdated(&self) -> bool;

    fn docks(
        &mut self,
        metrics: &dyn TextMetrics,
        flashing: &[u64],
        spaces: &[DockSpace],
    ) -> Vec<PillView>;

    fn dock_preview(
        &mut self,
        dock: usize,
        point: Point,
        metrics: &dyn TextMetrics,
    ) -> Option<DockPreview>;

    fn dock_menu(&mut self, dock: usize, point: Point) -> Option<DockMenu>;

    fn band_menu(&mut self, metrics: &dyn TextMetrics) -> Option<Scene>;

    fn dock_new_window(&mut self, dock: usize, point: Point) -> Option<Action>;

    fn status(&mut self, metrics: &dyn TextMetrics) -> Option<PillView>;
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
