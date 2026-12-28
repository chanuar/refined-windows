use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_A, VK_APPS, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F10, VK_HOME,
    VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP, VK_V,
};

use refined_windows_core::focus::{Direction, FocusStep};
use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Action, Scene};
use refined_windows_core::start::StartCommand;
use refined_windows_core::text_field::TextEdit;

use super::{State, schedule_dock_refresh, whole_pixels};
use crate::clipboard;
use crate::panel_visual::scale_of;
use crate::panel_window::{Anchor, PanelContent, PanelWindow, fitting_dpi, room_for_panels};

const EDIT_SEARCH: Action = Action::Start(StartCommand::EditSearch);

#[derive(Default)]
pub(super) struct StartState {
    dock: usize,
    follows_search: bool,
    menu_opener: Option<Action>,
    pressed_with_space: bool,
    high_surrogate: Option<u16>,
}

impl State {
    pub(super) fn toggle_start(&mut self, dock: usize) {
        self.start = StartState {
            dock,
            ..StartState::default()
        };
        self.toggle(PanelContent::Start);
    }

    pub(super) fn start_parts(&mut self) -> Option<(Anchor, Scene)> {
        let placed = self.dock_spot(self.start.dock)?;
        let mut anchor = Anchor {
            pill: placed.band,
            band: placed.band,
            dpi: placed.dpi.value(),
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
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        let opener = focused
            .filter(|focused| {
                **focused == action || focused.on_right_click().as_ref() == Some(&action)
            })
            .cloned();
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

    /// The keyboard goes to the menu only when it was the keyboard that opened it.
    fn focus_menu(&mut self, opener: Option<Action>) {
        let by_keyboard = opener.is_some();
        self.start.menu_opener = opener;
        if let Some(panel) = self.panel.as_mut() {
            panel.focus_first(&self.glass, |action| {
                by_keyboard && *action != Action::Start(StartCommand::CloseMenu)
            });
        }
    }

    fn focus_menu_opener(&mut self) {
        let opener = self.start.menu_opener.take().unwrap_or(EDIT_SEARCH);
        if let Some(panel) = self.panel.as_mut() {
            panel.focus_first(&self.glass, |action| *action == opener);
            if panel.focused_action().is_none() {
                panel.focus_first(&self.glass, |action| *action == EDIT_SEARCH);
            }
        }
    }

    pub(super) fn focus_search(&mut self) {
        if self.panel_shows(PanelContent::Start) {
            self.start.follows_search = true;
            self.follow_search();
        }
    }

    /// Return opens the best result while the user has not moved to another one.
    pub(super) fn follow_search(&mut self) {
        if !self.start.follows_search || !self.panel_shows(PanelContent::Start) {
            return;
        }
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        if !panel.typed().trim().is_empty() {
            panel.focus_first(&self.glass, is_result);
        }
        if panel.typed().trim().is_empty() || panel.focused_action().is_none() {
            panel.focus_first(&self.glass, |action| *action == EDIT_SEARCH);
        }
    }

    pub(super) fn start_key(&mut self, key: VIRTUAL_KEY, modifiers: Modifiers) {
        let shift = modifiers.contains(Modifiers::SHIFT);
        let control = modifiers.contains(Modifiers::CONTROL);
        let shortcut = control && !modifiers.contains(Modifiers::ALT);
        let writing = self.is_writing();
        self.start.pressed_with_space = key == VK_SPACE && !writing;
        match key {
            VK_ESCAPE => self.step_back_in_start(),
            VK_RETURN => self.press_focused(),
            VK_SPACE if !writing => self.press_focused(),
            VK_APPS => self.open_focused_menu(),
            VK_F10 if shift => self.open_focused_menu(),
            VK_TAB if shift => self.walk_start(|state| state.move_focus(FocusStep::Previous)),
            VK_TAB => self.walk_start(|state| state.move_focus(FocusStep::Next)),
            VK_UP => self.walk_across(Direction::Up),
            VK_DOWN => self.walk_across(Direction::Down),
            VK_A if shortcut => self.write(&TextEdit::SelectAll),
            VK_V if shortcut => self.paste(),
            VK_BACK if control => self.write(&TextEdit::DeleteWordBefore),
            VK_BACK => self.write(&TextEdit::DeleteBefore),
            VK_DELETE => self.write(&TextEdit::DeleteAfter),
            VK_LEFT if writing => self.write(&TextEdit::Left),
            VK_RIGHT if writing => self.write(&TextEdit::Right),
            VK_HOME if writing => self.write(&TextEdit::Start),
            VK_END if writing => self.write(&TextEdit::End),
            VK_LEFT => self.walk_across(Direction::Left),
            VK_RIGHT => self.walk_across(Direction::Right),
            VK_HOME => self.walk_start(|state| state.move_focus(FocusStep::First)),
            VK_END => self.walk_start(|state| state.move_focus(FocusStep::Last)),
            _ => {}
        }
    }

    pub(super) fn panel_character(&mut self, sender: WPARAM, unit: LPARAM) {
        let is_start = self.panel_shows(PanelContent::Start)
            && self.panel.as_ref().is_some_and(|panel| panel.sent(sender));
        let Ok(unit) = u16::try_from(unit.0) else {
            return;
        };
        if !is_start {
            return;
        }
        let Some(character) = whole_character(&mut self.start.high_surrogate, unit) else {
            return;
        };
        let already_pressed = character == ' ' && self.start.pressed_with_space;
        if !character.is_control() && !already_pressed {
            self.write(&TextEdit::Insert(character.to_string()));
        }
    }

    fn is_writing(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| {
            !panel.typed().is_empty()
                || panel
                    .focused_action()
                    .is_none_or(|action| *action == EDIT_SEARCH)
        })
    }

    fn write(&mut self, edit: &TextEdit) {
        self.presenter.typed(edit);
        self.refresh_panel();
        self.focus_search();
    }

    fn paste(&mut self) {
        let window = self.panel.as_ref().map(PanelWindow::hwnd);
        if let Some(text) = window.and_then(clipboard::text) {
            self.write(&TextEdit::Insert(text));
        }
    }

    fn step_back_in_start(&mut self) {
        if !self.presenter.step_back_in_start() {
            self.dismiss_panel();
            return;
        }
        self.turn_panel(&Action::Start(StartCommand::CloseMenu));
        self.refresh_panel();
        if self.start.menu_opener.is_some() {
            self.focus_menu_opener();
        } else {
            self.focus_search();
        }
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

const fn is_result(action: &Action) -> bool {
    matches!(
        action,
        Action::Start(StartCommand::OpenApp(_) | StartCommand::OpenFile(_))
    )
}

const fn placed_in_the_middle(band: Rect, width: i32) -> i32 {
    band.left + (band.right - band.left - width) / 2
}

/// Windows sends characters such as emoji in two halves.
fn whole_character(high: &mut Option<u16>, unit: u16) -> Option<char> {
    if (0xD800..0xDC00).contains(&unit) {
        *high = Some(unit);
        return None;
    }
    let units = high.take().into_iter().chain([unit]);
    char::decode_utf16(units).last()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_in_two_halves_is_put_together() {
        let mut high = None;
        assert_eq!(whole_character(&mut high, 0x00F1), Some('ñ'));
        assert_eq!(whole_character(&mut high, 0xD83D), None);
        assert_eq!(whole_character(&mut high, 0xDE00), Some('😀'));
        assert_eq!(whole_character(&mut high, 0xDE00), None);
        assert_eq!(whole_character(&mut high, 0xD83D), None);
        assert_eq!(whole_character(&mut high, 0x0061), Some('a'));
    }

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
