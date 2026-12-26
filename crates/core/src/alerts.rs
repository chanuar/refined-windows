use std::time::Duration;

use crate::freshness::Freshness;
use crate::time::Timestamp;
use crate::usage::{Level, Percent, UsageWindow, WindowState};

const RESET_TIME_TOLERANCE: Duration = Duration::from_mins(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Codex,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    Short,
    Weekly,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alert {
    pub service: Service,
    pub window: WindowKind,
    pub level: Level,
    pub percent: Percent,
    pub resets_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notified {
    pub service: Service,
    pub window: WindowKind,
    pub resets_at: Timestamp,
    pub level: Level,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlertMemory {
    notified: Vec<Notified>,
}

impl AlertMemory {
    pub fn from_records(records: impl IntoIterator<Item = Notified>) -> Self {
        let mut memory = Self::default();
        for record in records {
            memory.remember(record);
        }
        memory
    }

    pub fn records(&self) -> &[Notified] {
        &self.notified
    }

    pub fn check(
        &mut self,
        service: Service,
        window: WindowKind,
        usage: &UsageWindow,
        now: Timestamp,
        freshness: Freshness,
    ) -> Option<Alert> {
        if freshness == Freshness::Stale {
            return None;
        }
        let (WindowState::Active { used, .. }, Some(resets_at)) =
            (usage.state_at(now), usage.resets_at)
        else {
            return None;
        };
        let level = Level::of(used);
        if level == Level::Normal || self.already_notified(service, window, resets_at, level) {
            return None;
        }
        self.remember(Notified {
            service,
            window,
            resets_at,
            level,
        });
        Some(Alert {
            service,
            window,
            level,
            percent: used,
            resets_at,
        })
    }

    fn already_notified(
        &self,
        service: Service,
        window: WindowKind,
        resets_at: Timestamp,
        level: Level,
    ) -> bool {
        self.find(service, window).is_some_and(|record| {
            same_reset(record.resets_at, resets_at) && severity(record.level) >= severity(level)
        })
    }

    fn find(&self, service: Service, window: WindowKind) -> Option<&Notified> {
        self.notified
            .iter()
            .find(|record| record.service == service && record.window == window)
    }

    fn remember(&mut self, record: Notified) {
        self.notified
            .retain(|kept| kept.service != record.service || kept.window != record.window);
        self.notified.push(record);
    }
}

fn same_reset(first: Timestamp, second: Timestamp) -> bool {
    first.elapsed_since(second).max(second.elapsed_since(first)) <= RESET_TIME_TOLERANCE
}

const fn severity(level: Level) -> u8 {
    match level {
        Level::Normal => 0,
        Level::Warning => 1,
        Level::Critical => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_900_000_000;
    const RESETS_AT: i64 = NOW + 3_600;

    fn window(used: f64, resets_at: i64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(resets_at)),
        }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(seconds)
    }

    fn check_codex_short(memory: &mut AlertMemory, used: f64, resets_at: i64) -> Option<Alert> {
        memory.check(
            Service::Codex,
            WindowKind::Short,
            &window(used, resets_at),
            at(NOW),
            Freshness::Fresh,
        )
    }

    fn level_of(alert: Option<Alert>) -> Option<Level> {
        alert.map(|alert| alert.level)
    }

    #[test]
    fn below_eighty_does_not_notify() {
        let mut memory = AlertMemory::default();
        assert_eq!(check_codex_short(&mut memory, 79.9, RESETS_AT), None);
        assert_eq!(memory.records(), []);
    }

    #[test]
    fn crossing_eighty_notifies_with_the_window_details() {
        let mut memory = AlertMemory::default();
        assert_eq!(
            check_codex_short(&mut memory, 81.0, RESETS_AT),
            Some(Alert {
                service: Service::Codex,
                window: WindowKind::Short,
                level: Level::Warning,
                percent: Percent::new(81.0).expect("finite test value"),
                resets_at: at(RESETS_AT),
            })
        );
    }

    #[test]
    fn the_warning_is_sent_only_once_per_window() {
        let mut memory = AlertMemory::default();
        assert!(check_codex_short(&mut memory, 80.0, RESETS_AT).is_some());
        assert_eq!(check_codex_short(&mut memory, 85.0, RESETS_AT), None);
        assert_eq!(check_codex_short(&mut memory, 91.9, RESETS_AT), None);
    }

    #[test]
    fn crossing_ninety_two_notifies_once_more() {
        let mut memory = AlertMemory::default();
        assert!(check_codex_short(&mut memory, 85.0, RESETS_AT).is_some());
        assert_eq!(
            level_of(check_codex_short(&mut memory, 92.0, RESETS_AT)),
            Some(Level::Critical)
        );
        assert_eq!(check_codex_short(&mut memory, 99.0, RESETS_AT), None);
    }

    #[test]
    fn a_first_reading_above_ninety_two_notifies_once_as_critical() {
        let mut memory = AlertMemory::default();
        assert_eq!(
            level_of(check_codex_short(&mut memory, 95.0, RESETS_AT)),
            Some(Level::Critical)
        );
        assert_eq!(check_codex_short(&mut memory, 85.0, RESETS_AT), None);
    }

    #[test]
    fn a_new_reset_time_is_a_new_window_that_notifies_again() {
        let mut memory = AlertMemory::default();
        assert!(check_codex_short(&mut memory, 95.0, RESETS_AT).is_some());
        let next_window = RESETS_AT + 5 * 3_600;
        assert_eq!(
            level_of(check_codex_short(&mut memory, 82.0, next_window)),
            Some(Level::Warning)
        );
    }

    #[test]
    fn a_reset_time_that_drifts_a_few_seconds_is_the_same_window() {
        let mut memory = AlertMemory::default();
        assert!(check_codex_short(&mut memory, 82.0, RESETS_AT).is_some());
        assert_eq!(check_codex_short(&mut memory, 83.0, RESETS_AT + 1), None);
        assert_eq!(check_codex_short(&mut memory, 84.0, RESETS_AT - 30), None);
    }

    #[test]
    fn stale_data_never_notifies() {
        let mut memory = AlertMemory::default();
        let alert = memory.check(
            Service::Claude,
            WindowKind::Weekly,
            &window(95.0, RESETS_AT),
            at(NOW),
            Freshness::Stale,
        );
        assert_eq!(alert, None);
        assert_eq!(memory.records(), []);
    }

    #[test]
    fn an_expired_window_never_notifies() {
        let mut memory = AlertMemory::default();
        let alert = memory.check(
            Service::Claude,
            WindowKind::Short,
            &window(95.0, NOW),
            at(NOW),
            Freshness::Fresh,
        );
        assert_eq!(alert, None);
    }

    #[test]
    fn services_and_window_kinds_are_tracked_apart() {
        let mut memory = AlertMemory::default();
        let usage = window(85.0, RESETS_AT);
        let mut notify = |service, kind| {
            memory
                .check(service, kind, &usage, at(NOW), Freshness::Fresh)
                .is_some()
        };
        assert!(notify(Service::Codex, WindowKind::Short));
        assert!(notify(Service::Codex, WindowKind::Weekly));
        assert!(notify(Service::Claude, WindowKind::Short));
        assert!(notify(Service::Claude, WindowKind::Weekly));
        assert!(!notify(Service::Codex, WindowKind::Short));
        assert_eq!(memory.records().len(), 4);
    }

    #[test]
    fn memory_keeps_one_record_per_service_and_window() {
        let mut memory = AlertMemory::default();
        check_codex_short(&mut memory, 85.0, RESETS_AT);
        check_codex_short(&mut memory, 93.0, RESETS_AT);
        check_codex_short(&mut memory, 85.0, RESETS_AT + 18_000);
        assert_eq!(
            memory.records(),
            [Notified {
                service: Service::Codex,
                window: WindowKind::Short,
                resets_at: at(RESETS_AT + 18_000),
                level: Level::Warning,
            }]
        );
    }

    #[test]
    fn restored_memory_suppresses_alerts_already_sent() {
        let mut original = AlertMemory::default();
        check_codex_short(&mut original, 93.0, RESETS_AT);
        let mut restored = AlertMemory::from_records(original.records().iter().copied());
        assert_eq!(restored, original);
        assert_eq!(check_codex_short(&mut restored, 96.0, RESETS_AT), None);
    }
}
