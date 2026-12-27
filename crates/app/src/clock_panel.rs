use std::collections::HashSet;

use refined_windows_core::clock_panel::ClockPanelCommand;
use refined_windows_core::scene::Action;

use crate::scrolled_list::ListLayout;

const FARTHEST_MONTH: i32 = 1_200;
const MONTHS_PER_YEAR: i32 = 12;

/// What the user moved in the panel, forgotten when it closes.
#[derive(Debug, Default)]
pub(crate) struct ClockPanelState {
    pub(crate) months_away: i32,
    this_month: Option<i32>,
    pub(crate) open_apps: HashSet<String>,
    pub(crate) list: ListLayout,
}

impl ClockPanelState {
    pub(crate) fn run(&mut self, command: &ClockPanelCommand) {
        match command {
            ClockPanelCommand::MoveMonths(months) => {
                self.months_away =
                    (self.months_away + months).clamp(-FARTHEST_MONTH, FARTHEST_MONTH);
            }
            ClockPanelCommand::ShowThisMonth => self.months_away = 0,
            ClockPanelCommand::ToggleApp(app) => {
                if !self.open_apps.remove(app) {
                    self.open_apps.insert(app.clone());
                }
            }
            ClockPanelCommand::Scroll(distance) => {
                self.list.scroll(*distance);
            }
            ClockPanelCommand::ToggleCalendar => {}
        }
    }

    /// The month on screen stays when the current one ends with the panel open.
    pub(crate) fn follow_today(&mut self, year: i32, month: u8) {
        let this_month = year * MONTHS_PER_YEAR + i32::from(month);
        if let Some(before) = self.this_month.replace(this_month)
            && self.months_away != 0
        {
            self.months_away -= this_month - before;
        }
    }

    pub(crate) fn reveal(&mut self, action: &Action) {
        self.list.reveal(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scrolled_list::Place;
    use refined_windows_core::notifications::{NotificationCommand, NotificationId};

    fn open(id: u32) -> Action {
        Action::Notifications(NotificationCommand::Open(NotificationId(id)))
    }

    fn with_rows() -> ClockPanelState {
        let list = ListLayout {
            places: [(1, 0.0), (2, 50.0), (3, 100.0), (4, 150.0)]
                .map(|(id, top)| Place {
                    action: open(id),
                    top,
                    height: 50.0,
                })
                .to_vec(),
            scrolled: 0.0,
            in_view: 100.0,
        };
        ClockPanelState {
            list,
            ..ClockPanelState::default()
        }
    }

    #[test]
    fn a_row_out_of_sight_is_scrolled_into_view_just_enough() {
        let mut state = with_rows();
        state.reveal(&open(2));
        assert!(state.list.scrolled.abs() < f32::EPSILON);
        state.reveal(&open(4));
        assert!((state.list.scrolled - 100.0).abs() < f32::EPSILON);
        state.reveal(&open(3));
        assert!((state.list.scrolled - 100.0).abs() < f32::EPSILON);
        state.reveal(&open(1));
        assert!(state.list.scrolled.abs() < f32::EPSILON);
    }

    #[test]
    fn something_outside_the_list_does_not_scroll_it() {
        let mut state = with_rows();
        state.reveal(&open(4));
        state.reveal(&Action::ShowTray);
        assert!((state.list.scrolled - 100.0).abs() < f32::EPSILON);
    }

    #[test]
    fn an_app_opens_and_closes_and_the_calendar_comes_back_to_today() {
        let mut state = ClockPanelState::default();
        let toggle = ClockPanelCommand::ToggleApp("chat".to_owned());
        state.run(&toggle);
        assert!(state.open_apps.contains("chat"));
        state.run(&toggle);
        assert!(state.open_apps.is_empty());
        state.run(&ClockPanelCommand::MoveMonths(-3));
        assert_eq!(state.months_away, -3);
        state.run(&ClockPanelCommand::ShowThisMonth);
        assert_eq!(state.months_away, 0);
    }

    #[test]
    fn the_month_on_screen_stays_when_the_year_ends() {
        let mut state = ClockPanelState::default();
        state.follow_today(2026, 12);
        state.run(&ClockPanelCommand::MoveMonths(2));
        state.follow_today(2027, 1);
        assert_eq!(state.months_away, 1);
        state.run(&ClockPanelCommand::ShowThisMonth);
        state.follow_today(2027, 2);
        assert_eq!(state.months_away, 0);
    }

    #[test]
    fn the_list_never_scrolls_above_its_top() {
        let mut state = ClockPanelState::default();
        state.run(&ClockPanelCommand::Scroll(-56));
        assert!(state.list.scrolled.abs() < f32::EPSILON);
        state.run(&ClockPanelCommand::Scroll(56));
        assert!((state.list.scrolled - 56.0).abs() < f32::EPSILON);
    }
}
