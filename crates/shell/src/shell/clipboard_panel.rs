use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;

use refined_windows_core::clipboard::ClipboardCommand;
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Scene};

use super::{BandClick, PASTE_TIMER, State};
use crate::foreground::{can_press_keys, press_nothing, press_paste};
use crate::panel_window::{Anchor, PanelContent};
use crate::win32::is_foreground;

const LOOK_EVERY_MS: u32 = 10;
/// Later than this it would land in whatever the user is doing by then.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct ClipboardState {
    /// The bar whose menu opened it. The main one when it was the keyboard.
    opened_from: Option<BandClick>,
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
        self.reveal_band();
        self.toggle_clipboard(None);
    }

    /// What waits for the program from before would land there after the new panel closes.
    pub(super) const fn forget_paste(&mut self) {
        self.clipboard.pasting = None;
    }

    pub(super) fn toggle_clipboard(&mut self, opened_from: Option<BandClick>) {
        self.clipboard.opened_from = opened_from;
        self.toggle(PanelContent::Clipboard);
    }

    pub(super) fn clipboard_parts(&mut self) -> Option<(Anchor, Scene)> {
        let (band, dpi) = self.clipboard_band()?;
        self.parts_in_the_middle(band, dpi, |presenter, metrics, room| {
            presenter.clipboard_panel(metrics, room)
        })
    }

    fn clipboard_band(&self) -> Option<(Rect, Dpi)> {
        if let Some(click) = self.clipboard.opened_from {
            return Some((click.band, click.dpi));
        }
        let band = self.band().filter(|_| !self.fullscreen)?;
        Some((band.rect, band.dpi))
    }

    pub(super) fn act_on_clipboard(&mut self, command: &ClipboardCommand) {
        let action = Action::Clipboard(command.clone());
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
                let next = self.item_after(item);
                self.show_after(&action);
                if let (Some(next), Some(panel)) = (next, self.panel.as_mut()) {
                    panel.focus_first(&self.glass, |action| *action == next);
                    self.reveal_focused();
                }
            }
            ClipboardCommand::DeleteAll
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
