use std::cmp::Ordering;

use crate::freshness::{Freshness, Reading, Source};
use crate::time::Timestamp;
use crate::usage::{UsageLimits, UsageWindow, same_reset};

const ROUNDING_POINTS: f64 = 1.0;

pub fn newer_session_reading(
    known: Option<&Reading<UsageLimits>>,
    offered: Reading<UsageLimits>,
) -> Option<Reading<UsageLimits>> {
    let Some(known) = known.filter(|known| known.read_at <= offered.read_at) else {
        return Some(offered);
    };
    let is_recent = known.freshness(Source::Claude, offered.read_at) == Freshness::Fresh;
    if is_recent && repeats_older_limits(&offered, &known.value) {
        return None;
    }
    let limits = UsageLimits {
        short: offered.value.short.or(known.value.short),
        weekly: offered.value.weekly.or(known.value.weekly),
    };
    Some(Reading::new(limits, offered.read_at))
}

fn repeats_older_limits(offered: &Reading<UsageLimits>, known: &UsageLimits) -> bool {
    let limits = offered.value;
    let order = [(limits.short, known.short), (limits.weekly, known.weekly)]
        .map(|(offered_window, known)| age_order(offered_window?, known?, offered.read_at));
    !order.contains(&Some(Ordering::Greater)) && order.contains(&Some(Ordering::Less))
}

fn age_order(offered: UsageWindow, known: UsageWindow, now: Timestamp) -> Option<Ordering> {
    match (offered.resets_at, known.resets_at) {
        (Some(offered_reset), Some(known_reset)) if !same_reset(offered_reset, known_reset) => {
            Some(offered_reset.cmp(&known_reset))
        }
        (Some(offered_reset), None) => (offered_reset > now).then_some(Ordering::Greater),
        (None, Some(known_reset)) => (known_reset > now).then_some(Ordering::Less),
        _ => Some(usage_order(offered, known)),
    }
}

fn usage_order(offered: UsageWindow, known: UsageWindow) -> Ordering {
    let growth = offered.used.value() - known.used.value();
    if growth >= ROUNDING_POINTS {
        Ordering::Greater
    } else if growth <= -ROUNDING_POINTS {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::usage::Percent;

    const NOW: i64 = 1_900_000_000;
    const SHORT_RESET: i64 = NOW + 3_600;
    const WEEKLY_RESET: i64 = NOW + 300_000;

    fn window(used: f64, resets_at: Option<i64>) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_hours(5),
            resets_at: resets_at.map(Timestamp::from_unix_seconds),
        }
    }

    fn reading(
        short: Option<UsageWindow>,
        weekly: Option<UsageWindow>,
        at: i64,
    ) -> Reading<UsageLimits> {
        Reading::new(
            UsageLimits { short, weekly },
            Timestamp::from_unix_seconds(at),
        )
    }

    fn both(short: f64, weekly: f64, at: i64) -> Reading<UsageLimits> {
        reading(
            Some(window(short, Some(SHORT_RESET))),
            Some(window(weekly, Some(WEEKLY_RESET))),
            at,
        )
    }

    #[test]
    fn the_first_reading_is_taken_as_it_is() {
        let offered = both(20.0, 40.0, NOW);
        assert_eq!(newer_session_reading(None, offered.clone()), Some(offered));
    }

    #[test]
    fn an_idle_session_does_not_bring_back_lower_numbers() {
        let known = both(60.0, 45.0, NOW - 60);
        assert_eq!(
            newer_session_reading(Some(&known), both(20.0, 40.0, NOW)),
            None
        );
        assert_eq!(
            newer_session_reading(Some(&known), both(60.0, 40.0, NOW)),
            None
        );
    }

    #[test]
    fn a_reading_with_more_usage_replaces_the_known_one() {
        let known = both(60.0, 45.0, NOW - 60);
        let offered = both(62.0, 45.0, NOW);
        assert_eq!(
            newer_session_reading(Some(&known), offered.clone()),
            Some(offered)
        );
    }

    #[test]
    fn a_rounding_difference_is_not_an_older_reading() {
        let known = both(60.0, 45.0, NOW - 60);
        let offered = both(59.4, 45.3, NOW);
        assert_eq!(
            newer_session_reading(Some(&known), offered.clone()),
            Some(offered)
        );
    }

    #[test]
    fn a_window_that_resets_later_wins_over_its_lower_usage() {
        let known = both(95.0, 45.0, NOW - 60);
        let next = reading(
            Some(window(2.0, Some(SHORT_RESET + 18_000))),
            Some(window(45.0, Some(WEEKLY_RESET))),
            NOW,
        );
        assert_eq!(
            newer_session_reading(Some(&known), next.clone()),
            Some(next.clone())
        );
        let previous_window = both(95.0, 45.0, NOW + 60);
        assert_eq!(newer_session_reading(Some(&next), previous_window), None);
    }

    #[test]
    fn a_window_the_session_dropped_keeps_its_last_reading() {
        let ended = window(80.0, Some(NOW - 30));
        let known = reading(
            Some(ended),
            Some(window(45.0, Some(WEEKLY_RESET))),
            NOW - 60,
        );
        let offered = reading(None, Some(window(45.0, Some(WEEKLY_RESET))), NOW);
        let kept = newer_session_reading(Some(&known), offered).expect("accepted");
        assert_eq!(kept.value.short, Some(ended));
        assert_eq!(kept.read_at, Timestamp::from_unix_seconds(NOW));
    }

    #[test]
    fn an_ended_window_does_not_bring_back_older_limits() {
        let known = reading(
            Some(window(0.0, None)),
            Some(window(45.0, Some(WEEKLY_RESET))),
            NOW - 60,
        );
        let offered = reading(
            Some(window(80.0, Some(NOW - 30))),
            Some(window(40.0, Some(WEEKLY_RESET))),
            NOW,
        );
        assert_eq!(newer_session_reading(Some(&known), offered), None);
    }

    #[test]
    fn a_window_without_a_reset_time_does_not_replace_a_running_one() {
        let undated = |at| reading(Some(window(0.0, None)), None, at);
        let running = reading(Some(window(30.0, Some(SHORT_RESET))), None, NOW - 60);
        assert_eq!(newer_session_reading(Some(&running), undated(NOW)), None);
        let started = reading(Some(window(1.0, Some(SHORT_RESET))), None, NOW);
        assert_eq!(
            newer_session_reading(Some(&undated(NOW - 60)), started.clone()),
            Some(started)
        );
    }

    #[test]
    fn an_old_or_future_known_reading_does_not_hold_back_a_new_one() {
        let offered = both(20.0, 40.0, NOW);
        for known_at in [NOW - 3_600, NOW + 7_200] {
            let known = both(60.0, 45.0, known_at);
            assert_eq!(
                newer_session_reading(Some(&known), offered.clone()),
                Some(offered.clone())
            );
        }
    }
}
