use std::time::{Duration, Instant};

use refined_windows_core::scene::Action;

use super::{FLYOUT_TIMER, State, schedule_dock_refresh};
use crate::foreground::{close_windows_flyout, windows_flyout_in_front};

const LOOK_EVERY_MS: u32 = 30;
const LONGEST_WAIT: Duration = Duration::from_millis(500);

pub(super) struct ClosingFlyout {
    asked: Instant,
    then: AfterFlyout,
}

enum AfterFlyout {
    FocusPanel,
    Perform(Action),
}

impl State {
    pub(super) fn empty_band_clicked(&mut self) {
        self.close_panel();
        close_windows_flyout();
    }

    pub(super) fn focus_panel_over_flyout(&mut self) {
        let covered = self
            .panel
            .as_ref()
            .is_some_and(|panel| !panel.is_in_front());
        if covered && close_windows_flyout() {
            self.wait_for_flyout(AfterFlyout::FocusPanel);
        }
    }

    pub(super) fn act_on_dock(&mut self, action: &Action) {
        self.close_panel();
        let toggles_a_flyout = matches!(
            action,
            Action::Dock(command) if command.toggles_a_windows_flyout()
        );
        if !toggles_a_flyout && close_windows_flyout() {
            self.wait_for_flyout(AfterFlyout::Perform(action.clone()));
            return;
        }
        self.presenter.act(action);
        schedule_dock_refresh(self.control);
    }

    fn wait_for_flyout(&mut self, then: AfterFlyout) {
        self.closing_flyout = Some(ClosingFlyout {
            asked: Instant::now(),
            then,
        });
        self.schedule(FLYOUT_TIMER, LOOK_EVERY_MS);
    }

    pub(super) fn follow_closing_flyout(&mut self) {
        let Some(closing) = self.closing_flyout.take() else {
            return;
        };
        if windows_flyout_in_front() && closing.asked.elapsed() < LONGEST_WAIT {
            self.closing_flyout = Some(closing);
            self.schedule(FLYOUT_TIMER, LOOK_EVERY_MS);
            return;
        }
        match closing.then {
            AfterFlyout::FocusPanel => {
                if let Some(panel) = self.panel.as_ref() {
                    panel.come_to_front();
                }
            }
            AfterFlyout::Perform(action) => {
                self.presenter.act(&action);
                schedule_dock_refresh(self.control);
            }
        }
    }
}
