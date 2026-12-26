use std::time::Duration;

use refined_windows_core::usage::{UsageLimits, UsageWindow};

const SHORTEST_LONG_WINDOW: Duration = Duration::from_hours(24);

pub(super) fn sorted_by_length(
    primary: Option<UsageWindow>,
    secondary: Option<UsageWindow>,
) -> UsageLimits {
    let (short, weekly) = match (primary, secondary) {
        (Some(first), Some(second)) if first.length > second.length => (Some(second), Some(first)),
        (Some(only), None) | (None, Some(only)) if only.length >= SHORTEST_LONG_WINDOW => {
            (None, Some(only))
        }
        (Some(only), None) | (None, Some(only)) => (Some(only), None),
        in_order => in_order,
    };
    UsageLimits { short, weekly }
}

#[cfg(test)]
mod tests {
    use refined_windows_core::usage::Percent;

    use super::*;

    fn window(hours: u64) -> UsageWindow {
        UsageWindow {
            used: Percent::ZERO,
            length: Duration::from_hours(hours),
            resets_at: None,
        }
    }

    fn sorted(primary: Option<u64>, secondary: Option<u64>) -> (Option<u64>, Option<u64>) {
        let limits = sorted_by_length(primary.map(window), secondary.map(window));
        let hours = |window: UsageWindow| window.length.as_secs() / 3_600;
        (limits.short.map(hours), limits.weekly.map(hours))
    }

    #[test]
    fn two_windows_are_placed_by_length_in_any_order() {
        assert_eq!(sorted(Some(5), Some(168)), (Some(5), Some(168)));
        assert_eq!(sorted(Some(168), Some(5)), (Some(5), Some(168)));
    }

    #[test]
    fn a_single_window_goes_where_its_length_says() {
        assert_eq!(sorted(Some(168), None), (None, Some(168)));
        assert_eq!(sorted(None, Some(168)), (None, Some(168)));
        assert_eq!(sorted(Some(720), None), (None, Some(720)));
        assert_eq!(sorted(None, Some(5)), (Some(5), None));
        assert_eq!(sorted(None, None), (None, None));
    }
}
