use windows::Win32::Foundation::WPARAM;

use super::State;
use crate::accessibility::Press;
use crate::panel_window::PanelContent;
use crate::pill_window::PillWindow;
use crate::preview_window::PreviewWindow;
use crate::secondary_band::SecondaryBand;
use crate::win32::packed_point;

impl State {
    pub(super) fn pressed_by_screen_reader(&mut self, sender: WPARAM) {
        if let Some(panel) = self.panel.as_ref().filter(|panel| panel.sent(sender)) {
            if let Some(action) = panel.pressed_by_screen_reader() {
                self.perform(&action);
            }
            return;
        }
        if self.request_card_pressed_by_screen_reader(sender) {
            return;
        }
        let Some(window) = self.pill_windows().find(|window| window.sent(sender)) else {
            return;
        };
        match window.pressed_by_screen_reader() {
            Some(Press::Action(action)) => {
                if let Some(center) = window.center_of(&action) {
                    self.pill_clicked(sender, packed_point(center));
                }
            }
            Some(Press::Window) => {
                if let Some(pill) = self.pills.iter().position(|window| window.sent(sender)) {
                    self.toggle(PanelContent::Pill(pill));
                }
            }
            None => {}
        }
    }

    pub(super) fn focused_by_screen_reader(&mut self, sender: WPARAM) {
        if let Some(panel) = self.panel.as_mut().filter(|panel| panel.sent(sender)) {
            panel.focus_wanted_by_screen_reader(&self.glass);
            self.stop_following_search();
        }
        self.reveal_focused();
    }

    fn pill_windows(&self) -> impl Iterator<Item = &PillWindow> {
        self.pills
            .iter()
            .chain(&self.dock)
            .chain(&self.status)
            .chain(self.preview.iter().map(PreviewWindow::window))
            .chain(self.secondaries.iter().map(SecondaryBand::dock))
            .chain(self.secondaries.iter().map(SecondaryBand::status))
            .chain(self.cards.windows())
    }
}
