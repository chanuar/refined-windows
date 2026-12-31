use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_APPS, VK_DOWN, VK_END, VK_ESCAPE, VK_F4, VK_F10, VK_HOME, VK_LEFT, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use refined_windows_core::focus::FocusStep;
use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::scene::Action;
use refined_windows_core::slider::{LARGE_STEP, SMALL_STEP};

use super::{BandClick, State};

use crate::panel_window::{PanelContent, PanelSpot};
use crate::pill_window::PillWindow;
use crate::taskbar::Band;

impl State {
    pub(super) fn panel_key(&mut self, sender: WPARAM, pressed: LPARAM) {
        if !self.panel.as_ref().is_some_and(|panel| panel.sent(sender)) {
            return;
        }
        let key = u16::try_from(pressed.0 & 0xFFFF).unwrap_or_default();
        let modifiers =
            Modifiers::from_bits(u8::try_from((pressed.0 >> 16) & 0xFF).unwrap_or_default());
        if key == VK_F4.0 && modifiers.contains(Modifiers::ALT) {
            self.close_panel();
            return;
        }
        if self.is_dragging_tile() {
            if key == VK_ESCAPE.0 {
                self.give_tile_back();
            }
            return;
        }
        if self.shortcuts.is_recording() {
            if key == VK_ESCAPE.0 {
                self.stop_recording();
                self.refresh_panel();
            } else {
                self.record_key(modifiers, key);
            }
            return;
        }
        if self.panel_searches() {
            self.search_key(VIRTUAL_KEY(key), modifiers);
            return;
        }
        if self.field_key(VIRTUAL_KEY(key), modifiers) {
            return;
        }
        let shift = modifiers.contains(Modifiers::SHIFT);
        match VIRTUAL_KEY(key) {
            VK_ESCAPE => self.dismiss_panel(),
            VK_TAB if shift => self.move_focus(FocusStep::Previous),
            VK_UP => self.move_focus(FocusStep::Previous),
            VK_TAB | VK_DOWN => self.move_focus(FocusStep::Next),
            VK_HOME => self.move_focus(FocusStep::First),
            VK_END => self.move_focus(FocusStep::Last),
            VK_RETURN => self.press_focused(),
            VK_SPACE if self.has_focus() => self.press_focused(),
            VK_SPACE => self.press_space(),
            VK_APPS => self.open_focused_menu(),
            VK_F10 if shift => self.open_focused_menu(),
            VK_LEFT if self.step_slider(-SMALL_STEP) => {}
            VK_RIGHT if self.step_slider(SMALL_STEP) => {}
            VK_NEXT if self.step_slider(-LARGE_STEP) => {}
            VK_PRIOR if self.step_slider(LARGE_STEP) => {}
            VK_LEFT => self.show_neighbor_panel(-1),
            VK_RIGHT => self.show_neighbor_panel(1),
            _ => {}
        }
    }

    pub(super) fn move_focus(&mut self, step: FocusStep) {
        if let Some(panel) = self.panel.as_mut() {
            panel.move_focus(&self.glass, step);
        }
        self.reveal_focused();
    }

    pub(super) fn reveal_focused(&mut self) {
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        if let Some(action) = focused.cloned()
            && self.focused_panel_scrolls()
        {
            self.presenter.focused(&action);
            self.refresh_panel();
        }
    }

    fn focused_panel_scrolls(&self) -> bool {
        self.panel_searches()
            || self.panel.as_ref().is_some_and(|panel| {
                matches!(panel.content, PanelContent::Clock | PanelContent::Pill(_))
            })
    }

    pub(super) fn panel_shows(&self, content: PanelContent) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.content == content)
    }

    /// Whether what the user writes looks for something in the panel.
    pub(super) fn panel_searches(&self) -> bool {
        self.panel_shows(PanelContent::Start) || self.panel_shows(PanelContent::Clipboard)
    }

    fn step_slider(&mut self, step: i8) -> bool {
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        let Some(Action::Slide(level)) = focused else {
            return false;
        };
        let action = Action::StepLevel(level.clone(), step);
        self.perform(&action);
        true
    }

    fn has_focus(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.focused_action().is_some())
    }

    pub(super) fn press_focused(&mut self) {
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        if let Some(action) = focused.cloned() {
            self.perform(&action);
        }
    }

    pub(super) fn open_focused_menu(&mut self) {
        let focused = self.panel.as_ref().and_then(|panel| panel.focused_action());
        if let Some(action) = focused.and_then(Action::on_right_click) {
            self.perform(&action);
        }
    }

    fn press_space(&mut self) {
        let Some(PanelContent::Pill(pill)) = self.panel.as_ref().map(|panel| panel.content) else {
            return;
        };
        if let Some(action) = self.presenter.space_action(pill) {
            self.presenter.act(&action);
        }
    }

    fn show_neighbor_panel(&mut self, step: isize) {
        let Some(current) = self.panel.as_ref().map(|panel| panel.content) else {
            return;
        };
        if matches!(current, PanelContent::Pill(_)) {
            self.clicked_status = None;
            self.band_click = None;
        }
        let stops = self.panel_stops();
        let Some(position) = stops.iter().position(|stop| is_same_panel(*stop, current)) else {
            return;
        };
        let count = isize::try_from(stops.len()).unwrap_or(1);
        let next = (isize::try_from(position).unwrap_or(0) + step).rem_euclid(count);
        if let Some(&stop) = usize::try_from(next)
            .ok()
            .and_then(|index| stops.get(index))
            && !is_same_panel(stop, current)
        {
            self.close_panel();
            self.open_panel(stop);
        }
    }

    fn panel_stops(&mut self) -> Vec<PanelContent> {
        let mut stops: Vec<PanelContent> = self
            .panel_pills()
            .into_iter()
            .map(PanelContent::Pill)
            .collect();
        if self.clicked_status.is_none() {
            self.clicked_status = self.status.as_ref().map(PillWindow::hwnd);
        }
        if self.status_anchor().is_some() {
            if self.presenter.tray(self.glass.text()).is_some() {
                stops.push(PanelContent::Tray);
            }
            if self.presenter.connections(self.glass.text()).is_some() {
                stops.push(PanelContent::Connections);
            }
            if self.presenter.sound(self.glass.text()).is_some() {
                stops.push(PanelContent::Sound);
            }
            if self.panel_parts(PanelContent::Clock).is_some() {
                stops.push(PanelContent::Clock);
            }
        }
        if self.band_click.is_none() {
            self.band_click = self
                .band()
                .map(Band::docked)
                .map(|band| BandClick::on_band(band.rect, band.dpi, 0));
        }
        if self.band_click.is_some() {
            stops.push(PanelContent::Settings {
                above: PanelSpot::BandClick,
            });
        }
        stops
    }

    pub(super) fn panel_pills(&mut self) -> Vec<usize> {
        let shown: Vec<usize> = (0..self.pills.len())
            .filter(|index| {
                self.pills
                    .get(*index)
                    .is_some_and(|pill| pill.shown_rect().is_some())
            })
            .collect();
        shown
            .into_iter()
            .filter(|pill| self.presenter.panel(*pill, self.glass.text()).is_some())
            .collect()
    }
}

fn is_same_panel(first: PanelContent, second: PanelContent) -> bool {
    match (first, second) {
        (PanelContent::Settings { .. }, PanelContent::Settings { .. }) => true,
        _ => first == second,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_the_same_panel_wherever_they_open() {
        let from_pill = PanelContent::Settings {
            above: PanelSpot::Pill(1),
        };
        let from_band = PanelContent::Settings {
            above: PanelSpot::BandClick,
        };
        assert!(is_same_panel(from_pill, from_band));
        assert!(!is_same_panel(PanelContent::Pill(0), PanelContent::Pill(1)));
        assert!(!is_same_panel(from_band, PanelContent::Tray));
    }
}
