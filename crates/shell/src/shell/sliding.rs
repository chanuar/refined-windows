use windows::Win32::Foundation::{LPARAM, WPARAM};

use refined_windows_core::scene::Action;

use super::State;
use super::dragging::LEFT_THE_WINDOW;
use crate::panel_window::{Click, PanelWindow};
use crate::win32::{client_point, wheel_turn};

impl State {
    pub(super) fn hold_slider(&mut self, sender: WPARAM, lparam: LPARAM) {
        let action = self
            .panel_sent(sender)
            .and_then(|panel| panel.hold(client_point(lparam)));
        self.perform_if_any(action);
    }

    pub(super) fn drag_slider(&mut self, sender: WPARAM, lparam: LPARAM) -> bool {
        let Some(panel) = self.panel_sent(sender).filter(|panel| panel.is_held()) else {
            return false;
        };
        if lparam != LEFT_THE_WINDOW {
            let action = panel.dragged_to(client_point(lparam));
            self.perform_if_any(action);
        }
        true
    }

    pub(super) fn release_slider(&mut self, sender: WPARAM, lparam: LPARAM) -> bool {
        let dragged = self.drag_slider(sender, lparam);
        if dragged {
            if let Some(panel) = self.panel.as_mut() {
                panel.let_go();
            }
            self.hover_panel(sender, lparam);
        }
        dragged
    }

    pub(super) fn slider_capture_lost(&mut self, sender: WPARAM) {
        if let Some(panel) = self.panel_sent(sender) {
            panel.capture_lost();
        }
    }

    pub(super) fn wheel_on_panel(&mut self, sender: WPARAM, turned: LPARAM) {
        let point = client_point(turned);
        let delta = wheel_turn(turned);
        let scroll = self
            .panel_sent(sender)
            .and_then(|panel| panel.scroll(point, delta));
        if scroll.is_some() {
            self.perform_if_any(scroll);
            self.hover_panel(sender, turned);
            return;
        }
        let notches = self.wheel.turn(delta);
        let Some(panel) = self.panel_sent(sender) else {
            return;
        };
        let on_control = match panel.click(point) {
            Click::Action(action) => action.on_wheel(notches),
            _ => None,
        };
        if on_control.is_some() {
            self.perform_if_any(on_control);
            return;
        }
        let Some(action) = panel.wheel(point, notches) else {
            return;
        };
        for _ in 0..notches.unsigned_abs() {
            self.presenter.act(&action);
        }
        self.turn_panel(&action);
        self.refresh_panel();
        self.hover_panel(sender, turned);
    }

    pub(super) fn wheel_on_status(&mut self, sender: WPARAM, turned: LPARAM) {
        let action = self
            .status_sent(sender)
            .and_then(|status| status.action_at(client_point(turned)));
        self.turn_wheel(action.as_ref(), turned);
    }

    fn turn_wheel(&mut self, over: Option<&Action>, turned: LPARAM) {
        let notches = self.wheel.turn(wheel_turn(turned));
        let action = over.and_then(|action| action.on_wheel(notches));
        self.perform_if_any(action);
    }

    fn panel_sent(&mut self, sender: WPARAM) -> Option<&mut PanelWindow> {
        self.panel.as_mut().filter(|panel| panel.sent(sender))
    }

    fn perform_if_any(&mut self, action: Option<Action>) {
        if let Some(action) = action {
            self.perform(&action);
        }
    }
}
