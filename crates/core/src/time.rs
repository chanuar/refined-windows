use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const fn from_unix_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    pub const fn unix_seconds(self) -> i64 {
        self.0
    }

    pub fn elapsed_since(self, earlier: Self) -> Duration {
        let seconds = self.0.saturating_sub(earlier.0);
        Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
    }

    #[must_use]
    pub fn plus(self, duration: Duration) -> Self {
        i64::try_from(duration.as_secs()).map_or(Self(i64::MAX), |seconds| {
            Self(self.0.saturating_add(seconds))
        })
    }
}

pub trait Clock {
    fn now(&self) -> Timestamp;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since_epoch| {
                i64::try_from(since_epoch.as_secs()).unwrap_or(i64::MAX)
            });
        Timestamp(seconds)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_since_counts_whole_seconds() {
        let earlier = Timestamp::from_unix_seconds(1_000);
        let later = Timestamp::from_unix_seconds(1_090);
        assert_eq!(later.elapsed_since(earlier), Duration::from_secs(90));
    }

    #[test]
    fn elapsed_since_a_future_time_is_zero() {
        let earlier = Timestamp::from_unix_seconds(1_000);
        let later = Timestamp::from_unix_seconds(1_090);
        assert_eq!(earlier.elapsed_since(later), Duration::ZERO);
    }

    #[test]
    fn plus_adds_seconds() {
        let start = Timestamp::from_unix_seconds(1_000);
        assert_eq!(
            start.plus(Duration::from_secs(60)),
            Timestamp::from_unix_seconds(1_060)
        );
    }

    #[test]
    fn plus_saturates_instead_of_overflowing() {
        let start = Timestamp::from_unix_seconds(i64::MAX - 1);
        assert_eq!(
            start.plus(Duration::from_secs(60)),
            Timestamp::from_unix_seconds(i64::MAX)
        );
    }

    #[test]
    fn system_clock_is_after_2026() {
        let start_of_2026 = Timestamp::from_unix_seconds(1_767_225_600);
        assert!(SystemClock.now() > start_of_2026);
    }

    #[test]
    fn fixed_clock_returns_its_time() {
        let moment = Timestamp::from_unix_seconds(42);
        assert_eq!(FixedClock(moment).now(), moment);
    }
}
