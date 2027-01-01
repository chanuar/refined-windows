use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::{Duration, Instant};

use refined_windows_core::media::Artwork;

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_mins(1);

/// Windows can fail to give an icon that it gives a moment later, so a failure is only kept for a
/// while.
pub(crate) struct IconCache<K> {
    found: HashMap<K, Artwork>,
    failed: HashMap<K, Failure>,
    pending: HashSet<K>,
}

struct Failure {
    retry_at: Instant,
    wait: Duration,
}

impl<K> Default for IconCache<K> {
    fn default() -> Self {
        Self {
            found: HashMap::new(),
            failed: HashMap::new(),
            pending: HashSet::new(),
        }
    }
}

impl<K: Eq + Hash + Clone> IconCache<K> {
    pub(crate) fn get(&self, key: &K) -> Option<Artwork> {
        self.found.get(key).cloned()
    }

    pub(crate) fn should_load(&self, key: &K, now: Instant) -> bool {
        !self.found.contains_key(key)
            && !self.pending.contains(key)
            && self
                .failed
                .get(key)
                .is_none_or(|failure| now >= failure.retry_at)
    }

    pub(crate) fn asked(&mut self, key: K) {
        self.pending.insert(key);
    }

    pub(crate) fn answered(&mut self, key: K, icon: Option<Artwork>, now: Instant) {
        self.pending.remove(&key);
        if let Some(icon) = icon {
            self.failed.remove(&key);
            self.found.insert(key, icon);
            return;
        }
        let wait = self
            .failed
            .get(&key)
            .map_or(FIRST_RETRY, |failure| (failure.wait * 2).min(LONGEST_WAIT));
        self.failed.insert(
            key,
            Failure {
                retry_at: now + wait,
                wait,
            },
        );
    }

    pub(crate) fn is_waiting_for(&self, key: &K) -> bool {
        self.pending.contains(key)
    }

    /// The rest can be asked for again.
    pub(crate) fn wait_only_for(&mut self, is_wanted: impl Fn(&K) -> bool) {
        self.pending.retain(is_wanted);
    }

    pub(crate) fn forget(&mut self, is_open: impl Fn(&K) -> bool, closed_to_keep: usize) {
        self.failed.retain(|key, _| is_open(key));
        let closed = self.found.keys().filter(|key| !is_open(key)).count();
        if closed > closed_to_keep {
            self.found.retain(|key, _| is_open(key));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn picture() -> Option<Artwork> {
        Artwork::from_premultiplied_bgra(1, 1, Arc::from([0u8; 4].as_slice()))
    }

    #[test]
    fn a_failed_icon_is_asked_for_again_after_a_moment() {
        let mut icons = IconCache::default();
        let start = Instant::now();
        assert!(icons.should_load(&"chat", start));
        icons.asked("chat");
        assert!(!icons.should_load(&"chat", start));
        icons.answered("chat", None, start);
        assert!(!icons.should_load(&"chat", start));
        assert!(icons.should_load(&"chat", start + FIRST_RETRY));
        icons.answered("chat", picture(), start + FIRST_RETRY);
        assert!(icons.get(&"chat").is_some());
        assert!(!icons.should_load(&"chat", start + LONGEST_WAIT * 10));
    }

    #[test]
    fn an_app_without_an_icon_is_asked_for_less_and_less() {
        let mut icons = IconCache::default();
        let mut now = Instant::now();
        let mut waits = Vec::new();
        for _ in 0..9 {
            icons.answered("odd", None, now);
            let wait = icons.failed["odd"].wait;
            now += wait;
            waits.push(wait.as_secs());
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn closed_apps_lose_their_failure_and_keep_their_icon_while_there_are_few() {
        let mut icons = IconCache::default();
        let now = Instant::now();
        icons.answered("open", picture(), now);
        icons.answered("closed", picture(), now);
        icons.answered("closed without icon", None, now);
        icons.forget(|key| *key == "open", 1);
        assert!(icons.get(&"closed").is_some());
        assert!(icons.should_load(&"closed without icon", now));
        icons.forget(|key| *key == "open", 0);
        assert!(icons.get(&"closed").is_none());
        assert!(icons.get(&"open").is_some());
    }
}
