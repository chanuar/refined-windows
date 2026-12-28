use std::time::Duration;

use crate::time::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Codex,
    Claude,
    GitHub,
    GitLab,
}

impl Source {
    pub const fn stale_after(self) -> Duration {
        match self {
            Self::Codex => Duration::from_mins(15),
            Self::Claude => Duration::from_mins(30),
            Self::GitHub | Self::GitLab => Duration::from_hours(1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Fresh,
    Stale,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading<T> {
    pub value: T,
    pub read_at: Timestamp,
}

impl<T> Reading<T> {
    pub const fn new(value: T, read_at: Timestamp) -> Self {
        Self { value, read_at }
    }

    pub fn age(&self, now: Timestamp) -> Duration {
        now.elapsed_since(self.read_at)
    }

    pub fn freshness(&self, source: Source, now: Timestamp) -> Freshness {
        if self.age(now) > source.stale_after() {
            Freshness::Stale
        } else {
            Freshness::Fresh
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ_AT: i64 = 1_000_000;

    fn reading() -> Reading<()> {
        Reading::new((), Timestamp::from_unix_seconds(READ_AT))
    }

    fn after(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(READ_AT + seconds)
    }

    #[test]
    fn thresholds_match_each_source() {
        assert_eq!(Source::Codex.stale_after(), Duration::from_mins(15));
        assert_eq!(Source::Claude.stale_after(), Duration::from_mins(30));
        assert_eq!(Source::GitHub.stale_after(), Duration::from_hours(1));
    }

    #[test]
    fn age_is_time_since_the_read() {
        assert_eq!(reading().age(after(125)), Duration::from_secs(125));
    }

    #[test]
    fn a_reading_from_the_future_has_no_age() {
        assert_eq!(reading().age(after(-60)), Duration::ZERO);
        assert_eq!(
            reading().freshness(Source::Codex, after(-60)),
            Freshness::Fresh
        );
    }

    #[test]
    fn reading_exactly_at_the_threshold_is_still_fresh() {
        for source in [
            Source::Codex,
            Source::Claude,
            Source::GitHub,
            Source::GitLab,
        ] {
            let limit = i64::try_from(source.stale_after().as_secs()).expect("small threshold");
            assert_eq!(reading().freshness(source, after(limit)), Freshness::Fresh);
        }
    }

    #[test]
    fn reading_one_second_past_the_threshold_is_stale() {
        for source in [
            Source::Codex,
            Source::Claude,
            Source::GitHub,
            Source::GitLab,
        ] {
            let limit = i64::try_from(source.stale_after().as_secs()).expect("small threshold");
            assert_eq!(
                reading().freshness(source, after(limit + 1)),
                Freshness::Stale
            );
        }
    }

    #[test]
    fn the_same_age_can_be_stale_for_codex_and_fresh_for_github() {
        let twenty_minutes = after(20 * 60);
        assert_eq!(
            reading().freshness(Source::Codex, twenty_minutes),
            Freshness::Stale
        );
        assert_eq!(
            reading().freshness(Source::GitHub, twenty_minutes),
            Freshness::Fresh
        );
    }
}
