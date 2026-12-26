use std::time::Duration;

use crate::time::Timestamp;

const RESET_TIME_TOLERANCE: Duration = Duration::from_mins(10);

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Percent(f64);

impl Percent {
    pub const ZERO: Self = Self(0.0);

    pub fn new(value: f64) -> Option<Self> {
        value.is_finite().then(|| Self(value.clamp(0.0, 100.0)))
    }

    pub const fn value(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warning,
    Critical,
}

impl Level {
    pub const WARNING_FROM: f64 = 80.0;
    pub const CRITICAL_FROM: f64 = 92.0;

    pub fn of(used: Percent) -> Self {
        if used.value() >= Self::CRITICAL_FROM {
            Self::Critical
        } else if used.value() >= Self::WARNING_FROM {
            Self::Warning
        } else {
            Self::Normal
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsageWindow {
    pub used: Percent,
    pub length: Duration,
    pub resets_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UsageLimits {
    pub short: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
}

impl UsageLimits {
    pub const fn is_empty(&self) -> bool {
        self.short.is_none() && self.weekly.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowState {
    Active { used: Percent, time_left: Duration },
    Undated { used: Percent },
    Expired,
}

impl UsageWindow {
    pub fn state_at(&self, now: Timestamp) -> WindowState {
        match self.resets_at {
            None => WindowState::Undated { used: self.used },
            Some(resets_at) if now >= resets_at => WindowState::Expired,
            Some(resets_at) => WindowState::Active {
                used: self.used,
                time_left: resets_at.elapsed_since(now),
            },
        }
    }
}

impl WindowState {
    pub fn shown_percent(self) -> Percent {
        match self {
            Self::Active { used, .. } | Self::Undated { used } => used,
            Self::Expired => Percent::ZERO,
        }
    }

    pub fn level(self) -> Level {
        Level::of(self.shown_percent())
    }

    pub fn is_pending_confirmation(self) -> bool {
        matches!(self, Self::Expired)
    }
}

pub(crate) fn same_reset(first: Timestamp, second: Timestamp) -> bool {
    first.elapsed_since(second).max(second.elapsed_since(first)) <= RESET_TIME_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn percent(value: f64) -> Percent {
        Percent::new(value).expect("finite test value")
    }

    fn five_hour_window(used: f64, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: percent(used),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    #[test]
    fn percent_rejects_values_that_are_not_numbers() {
        assert_eq!(Percent::new(f64::NAN), None);
        assert_eq!(Percent::new(f64::INFINITY), None);
    }

    #[test]
    fn percent_clamps_to_zero_and_one_hundred() {
        assert_eq!(percent(-5.0), Percent::ZERO);
        assert_eq!(percent(140.0), percent(100.0));
    }

    #[test]
    fn level_is_normal_below_eighty() {
        assert_eq!(Level::of(percent(0.0)), Level::Normal);
        assert_eq!(Level::of(percent(79.9)), Level::Normal);
    }

    #[test]
    fn level_is_warning_from_eighty_to_below_ninety_two() {
        assert_eq!(Level::of(percent(80.0)), Level::Warning);
        assert_eq!(Level::of(percent(91.9)), Level::Warning);
    }

    #[test]
    fn level_is_critical_from_ninety_two() {
        assert_eq!(Level::of(percent(92.0)), Level::Critical);
        assert_eq!(Level::of(percent(100.0)), Level::Critical);
    }

    #[test]
    fn window_before_reset_is_active_with_time_left() {
        let window = five_hour_window(94.0, 10_000);
        let state = window.state_at(Timestamp::from_unix_seconds(9_000));
        assert_eq!(
            state,
            WindowState::Active {
                used: percent(94.0),
                time_left: Duration::from_secs(1_000),
            }
        );
        assert_eq!(state.level(), Level::Critical);
        assert!(!state.is_pending_confirmation());
    }

    #[test]
    fn a_window_without_a_reset_time_keeps_its_percent() {
        let window = UsageWindow {
            resets_at: None,
            ..five_hour_window(85.0, 0)
        };
        let state = window.state_at(Timestamp::from_unix_seconds(9_000));
        assert_eq!(state.shown_percent(), percent(85.0));
        assert_eq!(state.level(), Level::Warning);
        assert!(!state.is_pending_confirmation());
    }

    #[test]
    fn window_one_second_before_reset_is_still_active() {
        let window = five_hour_window(60.0, 10_000);
        let state = window.state_at(Timestamp::from_unix_seconds(9_999));
        assert_eq!(state.shown_percent(), percent(60.0));
    }

    #[test]
    fn window_at_reset_time_is_expired_and_shows_zero() {
        let window = five_hour_window(94.0, 10_000);
        let state = window.state_at(Timestamp::from_unix_seconds(10_000));
        assert_eq!(state, WindowState::Expired);
        assert_eq!(state.shown_percent(), Percent::ZERO);
        assert_eq!(state.level(), Level::Normal);
        assert!(state.is_pending_confirmation());
    }

    #[test]
    fn limits_without_windows_are_empty() {
        assert!(UsageLimits::default().is_empty());
    }

    #[test]
    fn limits_with_either_window_are_not_empty() {
        let window = five_hour_window(10.0, 10_000);
        let only_short = UsageLimits {
            short: Some(window),
            weekly: None,
        };
        let only_weekly = UsageLimits {
            short: None,
            weekly: Some(window),
        };
        assert!(!only_short.is_empty());
        assert!(!only_weekly.is_empty());
    }

    #[test]
    fn window_after_reset_time_is_expired() {
        let window = five_hour_window(94.0, 10_000);
        let state = window.state_at(Timestamp::from_unix_seconds(50_000));
        assert_eq!(state, WindowState::Expired);
    }
}
