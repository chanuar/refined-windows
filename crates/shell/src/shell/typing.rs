use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_A, VK_BACK, VK_DELETE, VK_END, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE,
    VK_V,
};

use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::scene::Action;
use refined_windows_core::text_field::TextEdit;

use super::State;
use crate::clipboard;
use crate::notifier::Notifier;
use crate::panel_window::{PanelContent, PanelWindow};

/// A text that takes longer would land in whatever the user is doing by then.
const LONGEST_PASTE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct TypingState {
    pub(super) pressed_with_space: bool,
    high_surrogate: Option<u16>,
    pasting: Option<Paste>,
}

struct Paste {
    text: Receiver<String>,
    into: PanelContent,
    asked_at: Instant,
}

impl State {
    /// Whether the key belongs to the field that has the focus.
    pub(super) fn field_key(&mut self, key: VIRTUAL_KEY, modifiers: Modifiers) -> bool {
        if writes_text(key, modifiers) {
            self.return_to_field();
        }
        let writing = self.has_focused_field();
        self.typing.pressed_with_space = key == VK_SPACE && !writing;
        if !writing {
            return false;
        }
        if key == VK_RETURN {
            let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
            if let Some(action) = focused.and_then(Action::on_return) {
                self.perform(&action);
            }
            return true;
        }
        key == VK_SPACE || self.edit_with(key, modifiers, true)
    }

    pub(super) fn edit_with(
        &mut self,
        key: VIRTUAL_KEY,
        modifiers: Modifiers,
        writing: bool,
    ) -> bool {
        let control = modifiers.contains(Modifiers::CONTROL);
        let shortcut = control && !modifiers.contains(Modifiers::ALT);
        let edit = match key {
            VK_V if shortcut => {
                self.paste();
                return true;
            }
            VK_A if shortcut => TextEdit::SelectAll,
            VK_BACK if control => TextEdit::DeleteWordBefore,
            VK_BACK => TextEdit::DeleteBefore,
            VK_DELETE => TextEdit::DeleteAfter,
            VK_LEFT if writing => TextEdit::Left,
            VK_RIGHT if writing => TextEdit::Right,
            VK_HOME if writing => TextEdit::Start,
            VK_END if writing => TextEdit::End,
            _ => return false,
        };
        self.write(&edit);
        true
    }

    pub(super) fn panel_character(&mut self, sender: WPARAM, unit: LPARAM) {
        let takes_text = self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.sent(sender) && !panel.is_preview())
            && !self.is_dragging_tile()
            && (self.panel_searches() || self.panel_has_field());
        let Ok(unit) = u16::try_from(unit.0) else {
            return;
        };
        if !takes_text {
            return;
        }
        let Some(character) = whole_character(&mut self.typing.high_surrogate, unit) else {
            return;
        };
        let already_pressed = character == ' ' && self.typing.pressed_with_space;
        if !character.is_control() && !already_pressed {
            self.return_to_field();
            self.write(&TextEdit::Insert(character.to_string()));
        }
    }

    pub(super) fn focus_field_of_a_task(&mut self) {
        if !self.panel_searches() && self.panel_has_field() {
            self.focus_field();
        }
    }

    /// The user writes while the keyboard is on another control.
    fn return_to_field(&mut self) {
        if !self.has_focused_field() {
            self.focus_field_of_a_task();
        }
    }

    /// A text that is still being read was meant for the field from before.
    pub(super) fn forget_pasted_text(&mut self) {
        self.typing.pasting = None;
    }

    fn panel_has_field(&self) -> bool {
        self.panel.as_ref().is_some_and(PanelWindow::has_field)
    }

    pub(super) fn focus_field(&mut self) {
        if let Some(panel) = self.panel.as_mut() {
            panel.focus_first(&self.glass, Action::is_field);
        }
    }

    fn has_focused_field(&self) -> bool {
        self.panel
            .as_ref()
            .and_then(|panel| panel.focused_action())
            .is_some_and(Action::is_field)
    }

    fn write(&mut self, edit: &TextEdit) {
        if self.panel_shows(PanelContent::Start) {
            self.presenter.typed_in_start(edit);
        } else if self.panel_shows(PanelContent::Clipboard) {
            self.presenter.typed_in_clipboard(edit);
        } else if self.panel_shows(PanelContent::Connections) {
            self.presenter.typed_in_connections(edit);
        } else {
            self.presenter.typed_in_claude(edit);
        }
        self.refresh_panel();
        self.focus_search();
    }

    fn paste(&mut self) {
        let Some(into) = self.panel.as_ref().map(|panel| panel.content) else {
            return;
        };
        let notifier = Notifier::new(self.control);
        let on_read = move || {
            let _posted = notifier.text_pasted();
        };
        self.typing.pasting = clipboard::read_text(on_read).map(|text| Paste {
            text,
            into,
            asked_at: Instant::now(),
        });
    }

    pub(super) fn text_pasted(&mut self) {
        let Some(paste) = self.typing.pasting.take() else {
            return;
        };
        let takes_text = paste.asked_at.elapsed() < LONGEST_PASTE
            && self.panel_shows(paste.into)
            && !self.shows_preview()
            && (self.panel_searches() || self.has_focused_field());
        match paste.text.try_recv() {
            Ok(text) if takes_text => self.write(&TextEdit::Insert(text)),
            Ok(_) => {}
            Err(_) => self.typing.pasting = Some(paste),
        }
    }
}

fn writes_text(key: VIRTUAL_KEY, modifiers: Modifiers) -> bool {
    let shortcut = modifiers.contains(Modifiers::CONTROL) && !modifiers.contains(Modifiers::ALT);
    key == VK_BACK || (shortcut && matches!(key, VK_V | VK_A))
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
    fn only_the_keys_that_write_go_back_to_the_field() {
        assert!(writes_text(VK_BACK, Modifiers::from_bits(0)));
        assert!(writes_text(VK_V, Modifiers::CONTROL));
        assert!(!writes_text(VK_V, Modifiers::CONTROL.with(Modifiers::ALT)));
        assert!(!writes_text(VK_V, Modifiers::from_bits(0)));
        assert!(!writes_text(VK_RETURN, Modifiers::from_bits(0)));
        assert!(!writes_text(VK_SPACE, Modifiers::from_bits(0)));
    }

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
}
