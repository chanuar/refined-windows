use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patience {
    pub quiet: Duration,
    pub longest: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wait {
    since: Instant,
    due: Instant,
}

/// Groups a burst of requests into one, without letting an endless burst postpone it forever.
#[derive(Debug, Default)]
pub struct Debounce(Option<Wait>);

impl Debounce {
    /// How long to wait from now, or `None` when the wait already running must not be restarted.
    pub fn request(&mut self, now: Instant, patience: Patience) -> Option<Duration> {
        let since = self.0.map_or(now, |wait| wait.since);
        let due = (now + patience.quiet).min(since + patience.longest);
        if self.0.is_some_and(|wait| wait.due == due) {
            return None;
        }
        self.0 = Some(Wait { since, due });
        Some(due.saturating_duration_since(now))
    }

    pub const fn finish(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATIENCE: Patience = Patience {
        quiet: Duration::from_millis(40),
        longest: Duration::from_millis(200),
    };

    const fn after(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn a_request_waits_for_quiet_and_a_later_one_starts_the_wait_again() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        assert_eq!(debounce.request(start, PATIENCE), Some(after(40)));
        assert_eq!(
            debounce.request(start + after(30), PATIENCE),
            Some(after(40))
        );
    }

    #[test]
    fn an_endless_burst_is_served_after_the_longest_wait() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        let mut due = start;
        for elapsed in (0..1_000).step_by(5) {
            let now = start + after(elapsed);
            if let Some(delay) = debounce.request(now, PATIENCE) {
                due = now + delay;
            }
        }
        assert_eq!(due, start + after(200));
    }

    #[test]
    fn the_next_burst_waits_from_its_own_start() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        debounce.request(start, PATIENCE);
        debounce.finish();
        assert_eq!(
            debounce.request(start + after(5_000), PATIENCE),
            Some(after(40))
        );
    }
}
