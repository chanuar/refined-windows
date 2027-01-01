use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_P, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use refined_windows_core::clipboard::{ClipboardCommand, PANEL_HEIGHT, Step};
use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Action, Scene};

use super::{BandClick, CARET_TIMER, PASTE_TIMER, State};
use crate::clipboard::ClipboardVersion;
use crate::foreground::{can_press_keys, press_nothing, press_paste, program_in_front};
use crate::notifier::Notifier;
use crate::panel_window::{Anchor, PanelContent, PanelWindow, room_for_panels};
use crate::presenter::ReadyToPaste;
use crate::text_caret;
use crate::win32::{is_foreground, pointer_place};

const LOOK_EVERY_MS: u32 = 10;
/// Later than this the panel would seem slow to open.
const LONGEST_CARET_WAIT_MS: u32 = 150;
/// Later than this it would land in whatever the user is doing by then.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

const KEEP_ALL: Action = Action::Clipboard(ClipboardCommand::KeepAll);

#[derive(Default)]
pub(super) struct ClipboardState {
    /// Where it opened, or where the user left it. It stays there until it closes.
    anchor: Option<Anchor>,
    caret: Option<Receiver<Option<Rect>>>,
    pasting: Option<Pasting>,
}

#[derive(Clone, Copy)]
struct Pasting {
    into: HWND,
    asked_at: Instant,
    /// What the clipboard has once the item is in it.
    version: Option<ClipboardVersion>,
}

impl ClipboardState {
    pub(super) const fn leave_at(&mut self, anchor: Option<Anchor>) {
        self.anchor = anchor;
    }
}

impl State {
    pub(super) fn clipboard_hotkey_pressed(&mut self) {
        press_nothing();
        if self.panel_shows(PanelContent::Clipboard) {
            self.dismiss_panel();
        } else if !self.fullscreen && self.clipboard.caret.is_none() {
            self.look_for_caret();
        }
    }

    fn look_for_caret(&mut self) {
        let notifier = Notifier::new(self.control);
        let on_answer = move || {
            let _posted = notifier.caret_answered();
        };
        self.clipboard.caret =
            program_in_front().and_then(|program| text_caret::look_for(program, on_answer));
        if self.clipboard.caret.is_some() {
            self.schedule(CARET_TIMER, LONGEST_CARET_WAIT_MS);
        } else {
            self.open_clipboard_beside(None);
        }
    }

    pub(super) fn caret_answered(&mut self) {
        let answer = self.clipboard.caret.as_ref();
        if let Some(caret) = answer.and_then(|answer| answer.try_recv().ok()) {
            self.open_clipboard_beside(caret);
        }
    }

    pub(super) fn stop_waiting_for_caret(&mut self) {
        if self.clipboard.caret.is_some() {
            self.open_clipboard_beside(None);
        }
    }

    /// Next to the pointer when the program does not say where its text cursor is.
    fn open_clipboard_beside(&mut self, caret: Option<Rect>) {
        self.cancel(CARET_TIMER);
        let anchor = caret
            .or_else(pointer_place)
            .and_then(|line| Anchor::beside_line(&self.glass, line, PANEL_HEIGHT));
        press_nothing();
        self.toggle_clipboard(anchor);
    }

    /// What waits for the program from before would land there after the new panel closes.
    pub(super) const fn forget_paste(&mut self) {
        self.clipboard.pasting = None;
    }

    pub(super) fn toggle_clipboard_at_band_click(&mut self) {
        self.toggle_clipboard(self.band_click.map(BandClick::anchor));
    }

    fn toggle_clipboard(&mut self, anchor: Option<Anchor>) {
        self.clipboard.caret = None;
        self.clipboard.anchor = anchor;
        self.toggle(PanelContent::Clipboard);
    }

    pub(super) fn clipboard_parts(&mut self) -> Option<(Anchor, Scene)> {
        let anchor = self.clipboard.anchor?;
        let room = room_for_panels(&self.glass, &anchor);
        let scene = self.presenter.clipboard_panel(self.glass.text(), room)?;
        Some((anchor, scene))
    }

    pub(super) fn act_on_clipboard(&mut self, command: &ClipboardCommand) {
        let action = Action::Clipboard(command.clone());
        let opener = self.opener_of(&action);
        match command {
            ClipboardCommand::Paste { .. } => {
                self.presenter.act(&action);
                self.clipboard.pasting = self.program_before.map(|into| Pasting {
                    into,
                    asked_at: Instant::now(),
                    version: None,
                });
                self.dismiss_panel();
            }
            ClipboardCommand::OpenWindowsSettings => {
                self.close_panel();
                self.presenter.act(&action);
            }
            ClipboardCommand::Delete(item) | ClipboardCommand::TogglePin(item) => {
                self.close_item_menu();
                let next = self.item_after(item);
                self.show_after(&action);
                let is_gone = !self.shows_item(item);
                if let (Some(next), Some(panel)) = (next.filter(|_| is_gone), self.panel.as_mut()) {
                    panel.focus_first(&self.glass, |action| *action == next);
                    self.reveal_focused();
                }
                self.focus_search_if_nothing_is();
            }
            ClipboardCommand::ShowMenu(_) | ClipboardCommand::ShowMenuAt(..) => {
                self.show_after(&action);
                self.focus_menu(opener);
            }
            ClipboardCommand::CloseMenu => {
                self.show_after(&action);
                self.focus_after_stepping_back();
            }
            ClipboardCommand::AskDeleteAll => {
                self.show_after(&action);
                self.stop_following_search();
                if let Some(panel) = self.panel.as_mut() {
                    panel.focus_first(&self.glass, |action| *action == KEEP_ALL);
                }
            }
            ClipboardCommand::Preview(_) | ClipboardCommand::StepPreview(_) => {
                self.show_after(&action);
            }
            ClipboardCommand::ClosePreview => self.close_preview(),
            ClipboardCommand::DeleteAll
            | ClipboardCommand::KeepAll
            | ClipboardCommand::ShowView(_)
            | ClipboardCommand::StepView(_)
            | ClipboardCommand::EditSearch
            | ClipboardCommand::SetSearch(_) => {
                self.show_after(&action);
                self.focus_search();
            }
        }
    }

    /// Whether the key means something here that it does not mean in the other panels.
    pub(super) fn clipboard_key(&mut self, key: VIRTUAL_KEY, modifiers: Modifiers) -> bool {
        if !self.panel_shows(PanelContent::Clipboard) {
            return false;
        }
        if self.shows_preview() {
            return self.preview_key(key, modifiers);
        }
        let control = modifiers.contains(Modifiers::CONTROL);
        let command = match key {
            VK_TAB if control => Some(ClipboardCommand::StepView(tab_step(modifiers))),
            VK_P if control => self.focused_item().map(ClipboardCommand::TogglePin),
            VK_SPACE if self.typing.pressed_with_space => {
                self.focused_item().map(ClipboardCommand::Preview)
            }
            _ => None,
        };
        if let Some(command) = &command {
            self.act_on_clipboard(command);
        }
        command.is_some()
    }

    /// Return pastes what the preview shows, unless the user moved to one of its buttons.
    fn preview_key(&mut self, key: VIRTUAL_KEY, modifiers: Modifiers) -> bool {
        self.typing.pressed_with_space = key == VK_SPACE;
        let shift = modifiers.contains(Modifiers::SHIFT);
        let shown = self.panel.as_ref().and_then(|panel| {
            let mut items = panel.actions().filter(|action| is_item(action));
            items.next().cloned()
        });
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        let on_button = focused.is_some_and(|action| !is_item(action));
        let command = match key {
            VK_RETURN | VK_SPACE if on_button => {
                self.press_focused();
                return true;
            }
            VK_RETURN => match shown {
                Some(Action::Clipboard(paste)) if shift => Some(paste.without_format()),
                Some(Action::Clipboard(paste)) => Some(paste),
                _ => None,
            },
            VK_ESCAPE | VK_SPACE => Some(ClipboardCommand::ClosePreview),
            VK_UP | VK_LEFT => Some(ClipboardCommand::StepPreview(Step::Previous)),
            VK_DOWN | VK_RIGHT => Some(ClipboardCommand::StepPreview(Step::Next)),
            VK_P if modifiers.contains(Modifiers::CONTROL) => shown
                .as_ref()
                .and_then(item_of)
                .map(ClipboardCommand::TogglePin),
            VK_TAB => return false,
            _ => None,
        };
        if let Some(command) = &command {
            self.act_on_clipboard(command);
        }
        true
    }

    pub(super) fn shows_preview(&self) -> bool {
        self.panel.as_ref().is_some_and(PanelWindow::is_preview)
    }

    fn shows_item(&self, item: &str) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.actions().any(|action| is_about(action, item)))
    }

    fn focused_item(&self) -> Option<String> {
        item_of(self.panel.as_ref()?.focused_action()?)
    }

    /// The keyboard goes back to the item that was shown.
    fn close_preview(&mut self) {
        let shown = self
            .panel
            .as_ref()
            .and_then(|panel| panel.actions().find(|action| is_item(action)).cloned());
        self.show_after(&Action::Clipboard(ClipboardCommand::ClosePreview));
        self.stop_following_search();
        if let (Some(shown), Some(panel)) = (shown, self.panel.as_mut()) {
            panel.focus_first(&self.glass, |action| *action == shown);
            self.reveal_focused();
        }
        self.focus_search_if_nothing_is();
    }

    fn show_after(&mut self, action: &Action) {
        self.presenter.act(action);
        self.turn_panel(action);
        self.refresh_panel();
    }

    /// The menu hides the rows, and the keyboard has to be on one of them.
    fn close_item_menu(&mut self) {
        let has_menu = self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.actions().any(Action::closes_a_menu));
        if has_menu {
            self.presenter
                .act(&Action::Clipboard(ClipboardCommand::CloseMenu));
            self.refresh_panel();
            self.focus_after_stepping_back();
        }
    }

    fn focus_search_if_nothing_is(&mut self) {
        let is_focused = self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.is_preview() || panel.focused_action().is_some());
        if !is_focused {
            self.focus_search();
        }
    }

    /// The one that takes the place of a deleted item, when the keyboard was on it.
    fn item_after(&self, deleted: &str) -> Option<Action> {
        let panel = self.panel.as_ref()?;
        if !panel
            .focused_action()
            .is_some_and(|focused| is_about(focused, deleted))
        {
            return None;
        }
        let items: Vec<&Action> = panel.actions().filter(|action| is_item(action)).collect();
        let place = items.iter().position(|item| is_about(item, deleted))?;
        let next = items
            .get(place + 1)
            .or_else(|| items.get(place.checked_sub(1)?));
        let next = next.filter(|next| !is_about(next, deleted));
        next.copied().cloned()
    }

    /// The item is in the clipboard. It goes to the program once it has the keyboard again.
    pub(super) fn paste_if_ready(&mut self) {
        match self.presenter.take_ready_to_paste() {
            Some(ReadyToPaste::Yes(version)) => {
                if let Some(pasting) = self.clipboard.pasting.as_mut() {
                    pasting.version = Some(version);
                }
                self.follow_paste();
            }
            Some(ReadyToPaste::No) => self.clipboard.pasting = None,
            None => {}
        }
    }

    pub(super) fn follow_paste(&mut self) {
        let Some(pasting) = self.clipboard.pasting else {
            return;
        };
        let has_changed = pasting.version != Some(ClipboardVersion::current());
        if has_changed || pasting.asked_at.elapsed() > LONGEST_WAIT {
            self.clipboard.pasting = None;
        } else if is_foreground(pasting.into) && can_press_keys() {
            self.clipboard.pasting = None;
            press_paste();
        } else {
            self.schedule(PASTE_TIMER, LOOK_EVERY_MS);
        }
    }
}

pub(super) const fn is_item(action: &Action) -> bool {
    matches!(action, Action::Clipboard(ClipboardCommand::Paste { .. }))
}

fn is_about(action: &Action, wanted: &str) -> bool {
    matches!(action, Action::Clipboard(command) if command.item() == Some(wanted))
}

/// The item of a row, when the action is the one of the row itself.
fn item_of(action: &Action) -> Option<String> {
    match action {
        Action::Clipboard(ClipboardCommand::Paste { item, .. }) => Some(item.clone()),
        _ => None,
    }
}

const fn tab_step(modifiers: Modifiers) -> Step {
    if modifiers.contains(Modifiers::SHIFT) {
        Step::Previous
    } else {
        Step::Next
    }
}
