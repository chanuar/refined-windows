use windows::Win32::Foundation::{LPARAM, WPARAM};

use refined_windows_core::scene::Action;
use refined_windows_core::start::StartCommand;

use super::State;
use super::dragging::LEFT_THE_WINDOW;
use crate::panel_window::{Click, PanelWindow, TileRelease};
use crate::win32::{client_point, pointer_place, wheel_turn};

impl State {
    pub(super) fn hold_slider(&mut self, sender: WPARAM, lparam: LPARAM) {
        if self
            .panel
            .as_ref()
            .is_some_and(PanelWindow::has_loose_tiles)
        {
            self.settle_panel();
        }
        let action = self
            .panel_sent(sender)
            .and_then(|panel| panel.hold(client_point(lparam)));
        self.perform_if_any(action);
    }

    pub(super) fn drag_slider(&mut self, sender: WPARAM, lparam: LPARAM) -> bool {
        let held = |panel: &&mut PanelWindow| panel.sent(sender) && panel.is_held();
        let Some(panel) = self.panel.as_mut().filter(held) else {
            return false;
        };
        if lparam != LEFT_THE_WINDOW {
            let anchor =
                pointer_place().and_then(|at| panel.carried_to(&self.glass, (at.left, at.top)));
            let moved = match &anchor {
                Some(anchor) => panel.carry(&self.glass, anchor),
                None => panel.drag_tile(&self.glass, client_point(lparam)),
            };
            if moved.is_err() {
                self.close_panel();
                return true;
            }
            if anchor.is_some() {
                self.clipboard.leave_at(anchor);
                return true;
            }
            let action = panel.dragged_to(client_point(lparam));
            self.perform_if_any(action);
        }
        true
    }

    pub(super) fn release_slider(&mut self, sender: WPARAM, lparam: LPARAM) -> bool {
        let dragged = self.drag_slider(sender, lparam);
        let release = self
            .panel
            .as_mut()
            .filter(|_| dragged)
            .map_or(TileRelease::NoTile, |panel| panel.release_tile(&self.glass));
        match release {
            TileRelease::NoTile => {}
            TileRelease::Click => return false,
            TileRelease::Dropped(spot) => {
                if let Some(spot) = spot {
                    self.presenter
                        .act(&Action::Start(StartCommand::MovePin(spot)));
                }
                self.settle_panel_soon();
                return true;
            }
        }
        if dragged {
            if let Some(panel) = self.panel.as_mut() {
                panel.let_go();
            }
            self.hover_panel(sender, lparam);
        }
        dragged
    }

    pub(super) fn slider_capture_lost(&mut self, sender: WPARAM) {
        if let Some(panel) = self.panel.as_mut().filter(|panel| panel.sent(sender)) {
            panel.capture_lost(&self.glass);
            if panel.has_loose_tiles() {
                self.settle_panel_soon();
            }
        }
    }

    pub(super) fn is_dragging_tile(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(PanelWindow::is_dragging_tile)
    }

    pub(super) fn give_tile_back(&mut self) {
        if let Some(panel) = self.panel.as_mut() {
            panel.give_tile_back(&self.glass);
            self.settle_panel_soon();
        }
    }

    pub(super) fn wheel_on_panel(&mut self, sender: WPARAM, turned: LPARAM) {
        if self.is_dragging_tile() {
            return;
        }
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
