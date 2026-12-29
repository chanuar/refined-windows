use std::time::{Duration, Instant};

use refined_windows_core::scene::Action;

use super::{FLYOUT_TIMER, State, schedule_dock_refresh};
use crate::foreground::{close_windows_flyout, program_in_front, windows_flyout_in_front};

const LOOK_EVERY_MS: u32 = 30;
const LONGEST_WAIT: Duration = Duration::from_millis(500);
const LONGEST_HOLD: Duration = Duration::from_secs(3);

pub(super) struct ClosingFlyout {
    since: Instant,
    /// Not while the user still holds the keys of the shortcut that opened the panel.
    is_asked: bool,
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
        if covered && windows_flyout_in_front() {
            let is_asked = close_windows_flyout();
            self.wait_for_flyout(AfterFlyout::FocusPanel, is_asked);
        }
    }

    pub(super) fn act_on_dock(&mut self, action: &Action) {
        self.close_panel();
        let toggles_a_flyout = matches!(
            action,
            Action::Dock(command) if command.toggles_a_windows_flyout()
        );
        if !toggles_a_flyout && close_windows_flyout() {
            self.wait_for_flyout(AfterFlyout::Perform(action.clone()), true);
            return;
        }
        self.presenter.act(action);
        schedule_dock_refresh(self.control);
    }

    fn wait_for_flyout(&mut self, then: AfterFlyout, is_asked: bool) {
        self.closing_flyout = Some(ClosingFlyout {
            since: Instant::now(),
            is_asked,
            then,
        });
        self.schedule(FLYOUT_TIMER, LOOK_EVERY_MS);
    }

    pub(super) fn follow_closing_flyout(&mut self) {
        let Some(closing) = self.closing_flyout.take() else {
            return;
        };
        let is_for_a_panel = matches!(closing.then, AfterFlyout::FocusPanel);
        if is_for_a_panel && self.panel.is_none() {
            return;
        }
        let longest = if closing.is_asked {
            LONGEST_WAIT
        } else {
            LONGEST_HOLD
        };
        if windows_flyout_in_front() && closing.since.elapsed() < longest {
            if closing.is_asked || !close_windows_flyout() {
                self.closing_flyout = Some(closing);
                self.schedule(FLYOUT_TIMER, LOOK_EVERY_MS);
            } else {
                self.wait_for_flyout(closing.then, true);
            }
            return;
        }
        match closing.then {
            AfterFlyout::FocusPanel => {
                self.program_before = program_in_front().or(self.program_before);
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
