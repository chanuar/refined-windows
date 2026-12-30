use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_APPS, VK_DOWN, VK_END, VK_ESCAPE, VK_F10, VK_HOME, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use refined_windows_core::clipboard::ClipboardCommand;
use refined_windows_core::focus::{Direction, FocusStep};
use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Action, Scene};
use refined_windows_core::start::StartCommand;

use super::clipboard_panel::is_item;
use super::{State, schedule_dock_refresh, whole_pixels};
use crate::panel_visual::scale_of;
use crate::panel_window::{Anchor, PanelContent, fitting_dpi, room_for_panels};

const EDIT_SEARCH: Action = Action::Start(StartCommand::EditSearch);
const EDIT_CLIPBOARD_SEARCH: Action = Action::Clipboard(ClipboardCommand::EditSearch);

#[derive(Default)]
pub(super) struct StartState {
    dock: usize,
    follows_search: bool,
    menu_opener: Option<Action>,
}

impl State {
    pub(super) fn toggle_start(&mut self, dock: usize) {
        self.start = StartState {
            dock,
            ..StartState::default()
        };
        self.toggle(PanelContent::Start);
    }

    pub(super) const fn start_dock(&self) -> usize {
        self.start.dock
    }

    pub(super) fn start_parts(&mut self) -> Option<(Anchor, Scene)> {
        let placed = self.dock_spot(self.start.dock)?;
        let mut anchor = Anchor {
            pill: placed.band,
            band: placed.band,
            dpi: placed.dpi.value(),
            beside_text: None,
        };
        let room = room_for_panels(&self.glass, &anchor);
        let scene = self.presenter.start_menu(self.glass.text(), room)?;
        let dpi = fitting_dpi(&self.glass, scene.size, &anchor);
        let width = whole_pixels(scene.size.width * scale_of(dpi));
        let left = placed_in_the_middle(anchor.band, width);
        anchor.pill = Rect {
            left,
            right: left + width,
            ..anchor.band
        };
        Some((anchor, scene))
    }

    pub(super) fn act_on_start(&mut self, command: &StartCommand) {
        let action = Action::Start(command.clone());
        let opener = self.opener_of(&action);
        if command.closes_the_panel() {
            self.close_panel();
        }
        self.presenter.act(&action);
        self.turn_panel(&action);
        self.refresh_panel();
        match command {
            StartCommand::ShowMenu(_) | StartCommand::ShowMenuAt(..) => self.focus_menu(opener),
            StartCommand::CloseMenu
            | StartCommand::Pin(_)
            | StartCommand::Unpin(_)
            | StartCommand::PinToTaskbar(_) => self.focus_menu_opener(),
            StartCommand::EditSearch
            | StartCommand::SetSearch(_)
            | StartCommand::ShowPinned
            | StartCommand::ShowAllApps => self.focus_search(),
            _ => {}
        }
        if matches!(command, StartCommand::PinToTaskbar(_)) {
            schedule_dock_refresh(self.control);
        }
    }

    /// What had the keyboard, when `action` comes from there.
    pub(super) fn opener_of(&self, action: &Action) -> Option<Action> {
        let focused = self.panel.as_ref()?.focused_action()?;
        let opened = focused == action || focused.on_right_click().as_ref() == Some(action);
        opened.then(|| focused.clone())
    }

    /// The keyboard goes to the menu only when it was the keyboard that opened it.
    pub(super) fn focus_menu(&mut self, opener: Option<Action>) {
        let by_keyboard = opener.is_some();
        self.start.menu_opener = opener;
        if let Some(panel) = self.panel.as_mut() {
            panel.focus_first(&self.glass, |action| by_keyboard && !action.closes_a_menu());
        }
    }

    pub(super) const fn menu_has_opener(&self) -> bool {
        self.start.menu_opener.is_some()
    }

    pub(super) fn focus_menu_opener(&mut self) {
        let opener = self.start.menu_opener.take().unwrap_or(EDIT_SEARCH);
        if let Some(panel) = self.panel.as_mut() {
            panel.focus_first(&self.glass, |action| *action == opener);
            if panel.focused_action().is_none() {
                panel.focus_first(&self.glass, is_search_field);
            }
        }
    }

    pub(super) fn focus_after_stepping_back(&mut self) {
        if self.menu_has_opener() {
            self.focus_menu_opener();
        } else {
            self.focus_search();
        }
    }

    pub(super) fn focus_search(&mut self) {
        self.start.menu_opener = None;
        if self.panel_searches() {
            self.start.follows_search = true;
            self.follow_search();
        }
    }

    /// Return opens the best result while the user has not moved to another one. The last thing
    /// copied is one before the user writes anything.
    pub(super) fn follow_search(&mut self) {
        if !self.start.follows_search || !self.panel_searches() || self.shows_preview() {
            return;
        }
        let in_clipboard = self.panel_shows(PanelContent::Clipboard);
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        let has_result = in_clipboard || !panel.typed().trim().is_empty();
        if has_result {
            panel.focus_first(&self.glass, is_result);
        }
        if !has_result || panel.focused_action().is_none() {
            panel.focus_first(&self.glass, is_search_field);
        }
    }

    pub(super) fn search_key(&mut self, key: VIRTUAL_KEY, modifiers: Modifiers) {
        let shift = modifiers.contains(Modifiers::SHIFT);
        let moves_app = shift && modifiers.contains(Modifiers::ALT);
        if let Some(direction) = direction_of(key).filter(|_| moves_app) {
            self.move_focused_app(direction);
            return;
        }
        let writing = self.is_writing();
        self.typing.pressed_with_space = key == VK_SPACE && !writing;
        if self.clipboard_key(key, modifiers) {
            return;
        }
        if self.edit_with(key, modifiers, writing) {
            return;
        }
        match key {
            VK_ESCAPE => self.step_back_in_search(),
            VK_RETURN if shift => self.press_focused_without_format(),
            VK_RETURN => self.press_focused(),
            VK_SPACE if !writing => self.press_focused(),
            VK_APPS => self.open_focused_menu(),
            VK_F10 if shift => self.open_focused_menu(),
            VK_TAB if shift => self.walk_start(|state| state.move_focus(FocusStep::Previous)),
            VK_TAB => self.walk_start(|state| state.move_focus(FocusStep::Next)),
            VK_HOME => self.walk_start(|state| state.move_focus(FocusStep::First)),
            VK_END => self.walk_start(|state| state.move_focus(FocusStep::Last)),
            _ => {
                if let Some(direction) = direction_of(key) {
                    self.walk_across(direction);
                }
            }
        }
    }

    fn move_focused_app(&mut self, direction: Direction) {
        let panel = self.panel.as_ref();
        let Some(spot) = panel.and_then(|panel| panel.place_beside_focused(direction)) else {
            return;
        };
        self.stop_following_search();
        self.presenter
            .act(&Action::Start(StartCommand::MovePin(spot)));
        self.refresh_panel();
        self.reveal_focused();
    }

    pub(super) fn is_writing(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| {
            !panel.typed().is_empty() || panel.focused_action().is_none_or(is_search_field)
        })
    }

    pub(super) fn press_focused_without_format(&mut self) {
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        match focused {
            Some(Action::Clipboard(command)) => {
                let action = Action::Clipboard(command.without_format());
                self.perform(&action);
            }
            _ => self.press_focused(),
        }
    }

    fn step_back_in_search(&mut self) {
        let stepped_back = if self.panel_shows(PanelContent::Clipboard) {
            self.presenter.step_back_in_clipboard()
        } else {
            self.presenter.step_back_in_start()
        };
        if !stepped_back {
            self.dismiss_panel();
            return;
        }
        self.turn_panel(&Action::Start(StartCommand::CloseMenu));
        self.refresh_panel();
        self.focus_after_stepping_back();
    }

    fn walk_across(&mut self, direction: Direction) {
        self.walk_start(|state| {
            if let Some(panel) = state.panel.as_mut() {
                panel.move_focus_across(&state.glass, direction);
            }
            state.reveal_focused();
        });
    }

    pub(super) const fn stop_following_search(&mut self) {
        self.start.follows_search = false;
    }

    fn walk_start(&mut self, walk: impl FnOnce(&mut Self)) {
        self.stop_following_search();
        walk(self);
    }
}

fn direction_of(key: VIRTUAL_KEY) -> Option<Direction> {
    match key {
        VK_UP => Some(Direction::Up),
        VK_DOWN => Some(Direction::Down),
        VK_LEFT => Some(Direction::Left),
        VK_RIGHT => Some(Direction::Right),
        _ => None,
    }
}

const fn is_result(action: &Action) -> bool {
    is_item(action)
        || matches!(
            action,
            Action::Start(StartCommand::OpenApp(_) | StartCommand::OpenFile(_))
                | Action::Clipboard(ClipboardCommand::OpenWindowsSettings)
        )
}

fn is_search_field(action: &Action) -> bool {
    *action == EDIT_SEARCH || *action == EDIT_CLIPBOARD_SEARCH
}

const fn placed_in_the_middle(band: Rect, width: i32) -> i32 {
    band.left + (band.right - band.left - width) / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_opens_in_the_middle_of_its_screen() {
        let band = Rect {
            left: -1920,
            top: 1032,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(placed_in_the_middle(band, 660), -1290);
    }
}
