use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;

use refined_windows_core::clipboard::{ClipboardCommand, PANEL_HEIGHT};
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Action, Scene};

use super::{BandClick, CARET_TIMER, PASTE_TIMER, State};
use crate::foreground::{can_press_keys, press_nothing, press_paste, program_in_front};
use crate::notifier::Notifier;
use crate::panel_window::{Anchor, PanelContent, room_for_panels};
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
    /// Where it opened. It stays there until it closes.
    anchor: Option<Anchor>,
    caret: Option<Receiver<Option<Rect>>>,
    pasting: Option<Pasting>,
}

#[derive(Clone, Copy)]
struct Pasting {
    into: HWND,
    asked_at: Instant,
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
                });
                self.dismiss_panel();
            }
            ClipboardCommand::OpenWindowsSettings => {
                self.close_panel();
                self.presenter.act(&action);
            }
            ClipboardCommand::Delete(item) => {
                self.close_item_menu();
                let next = self.item_after(item);
                self.show_after(&action);
                if let (Some(next), Some(panel)) = (next, self.panel.as_mut()) {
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
            ClipboardCommand::DeleteAll
            | ClipboardCommand::KeepAll
            | ClipboardCommand::EditSearch
            | ClipboardCommand::SetSearch(_) => {
                self.show_after(&action);
                self.focus_search();
            }
        }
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
            .is_some_and(|panel| panel.focused_action().is_some());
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
            Some(true) => self.follow_paste(),
            Some(false) => self.clipboard.pasting = None,
            None => {}
        }
    }

    pub(super) fn follow_paste(&mut self) {
        let Some(pasting) = self.clipboard.pasting else {
            return;
        };
        if pasting.asked_at.elapsed() > LONGEST_WAIT {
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
    matches!(
        action,
        Action::Clipboard(ClipboardCommand::Paste { item, .. } | ClipboardCommand::Delete(item))
            if item == wanted
    )
}
