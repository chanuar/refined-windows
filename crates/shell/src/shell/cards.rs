use windows::Win32::Foundation::WPARAM;

use super::{CARD_TIMER, State};
use crate::band_window::BandWindow;
use crate::card_windows::CardClick;
use crate::panel_visual::animations_enabled;
use crate::panel_window::PanelContent;
use crate::taskbar::Band;

impl State {
    pub(super) fn show_new_cards(&mut self) {
        let (Some(taskbar), Some(band)) = (self.owner, self.band().map(Band::docked)) else {
            return;
        };
        if self.fullscreen || self.tray_menu.is_some() {
            return;
        }
        let views = self.presenter.take_cards(self.glass.text());
        if views.is_empty() {
            return;
        }
        let owner = self.band_window.as_ref().map_or(taskbar, BandWindow::hwnd);
        let look = self.material.current_look();
        for view in &views {
            let _added = self.cards.add(
                self.instance,
                owner,
                &self.glass,
                look,
                view,
                animations_enabled(),
            );
        }
        self.cards.place(&self.glass, band.rect, band.dpi);
        self.schedule_cards();
    }

    pub(super) fn step_cards(&mut self) {
        let next = self.cards.step();
        if let Some(band) = self.band().map(Band::docked) {
            self.cards.place(&self.glass, band.rect, band.dpi);
        }
        if next.is_some() {
            self.schedule_cards();
        }
    }

    pub(super) fn hover_card(&mut self, sender: WPARAM, client: Option<(i32, i32)>) -> bool {
        let hovered = self.cards.hover(&self.glass, sender, client);
        if hovered {
            self.schedule_cards();
        }
        hovered
    }

    pub(super) fn click_card(&mut self, sender: WPARAM, client: (i32, i32)) -> bool {
        match self.cards.click(sender, client, animations_enabled()) {
            CardClick::NotOnACard => return false,
            CardClick::Nothing => {}
            CardClick::Action(action) => {
                self.schedule_cards();
                self.perform(&action);
            }
        }
        true
    }

    pub(super) fn show_pill_panel(&mut self, pill: usize) {
        self.close_panel();
        self.reveal_band();
        self.open_panel(PanelContent::Pill(pill));
    }

    fn schedule_cards(&self) {
        match self.cards.next_step() {
            Some(wait) => {
                let milliseconds = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
                self.schedule(CARD_TIMER, milliseconds);
            }
            None => self.cancel(CARD_TIMER),
        }
    }
}
