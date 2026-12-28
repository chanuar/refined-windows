use std::io;
use std::path::Path;
use std::time::Duration;

use refined_windows_core::freshness::Reading;
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow};
use refined_windows_sources::github::GitHubSnapshot;
use serde::{Deserialize, Serialize};

use crate::durable_file;

const VERSION: u32 = 1;
pub(crate) const FILE_NAME: &str = "cache.json";

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Cache {
    pub(crate) codex: Option<Reading<UsageLimits>>,
    pub(crate) codex_plan: Option<String>,
    pub(crate) claude: Option<Reading<UsageLimits>>,
    pub(crate) github: Option<Reading<GitHubSnapshot>>,
    /// How `gh` calls the account of that data. It keeps the old name of a renamed account.
    pub(crate) github_account: Option<String>,
    pub(crate) announced_release: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredCache {
    version: u32,
    codex: Option<StoredLimits>,
    #[serde(default)]
    codex_plan: Option<String>,
    #[serde(default)]
    claude: Option<StoredLimits>,
    github: Option<StoredGitHub>,
    #[serde(default)]
    github_account: Option<String>,
    #[serde(default)]
    announced_release: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredLimits {
    read_at: i64,
    short: Option<StoredWindow>,
    weekly: Option<StoredWindow>,
}

#[derive(Serialize, Deserialize)]
struct StoredWindow {
    used: f64,
    length_seconds: u64,
    resets_at: Option<i64>,
}

#[derive(Debug)]
struct InvalidPercent;

#[derive(Serialize, Deserialize)]
struct StoredGitHub {
    read_at: i64,
    snapshot: GitHubSnapshot,
}

impl Cache {
    pub(crate) fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| Self::decode(&bytes))
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        durable_file::replace(path, &self.encode()?)
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        let stored = StoredCache {
            version: VERSION,
            codex: self.codex.as_ref().map(StoredLimits::from),
            codex_plan: self.codex_plan.clone(),
            claude: self.claude.as_ref().map(StoredLimits::from),
            github: self.github.as_ref().map(|reading| StoredGitHub {
                read_at: reading.read_at.unix_seconds(),
                snapshot: reading.value.clone(),
            }),
            github_account: self.github_account.clone(),
            announced_release: self.announced_release.clone(),
        };
        serde_json::to_vec(&stored).map_err(io::Error::other)
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let stored: StoredCache = serde_json::from_slice(bytes).ok()?;
        (stored.version == VERSION).then(|| Self {
            codex: stored.codex.and_then(StoredLimits::restore),
            codex_plan: stored.codex_plan,
            claude: stored.claude.and_then(StoredLimits::restore),
            github: stored.github.map(|github| {
                Reading::new(
                    github.snapshot,
                    Timestamp::from_unix_seconds(github.read_at),
                )
            }),
            github_account: stored.github_account,
            announced_release: stored.announced_release,
        })
    }
}

impl From<&Reading<UsageLimits>> for StoredLimits {
    fn from(reading: &Reading<UsageLimits>) -> Self {
        Self {
            read_at: reading.read_at.unix_seconds(),
            short: reading.value.short.map(StoredWindow::from),
            weekly: reading.value.weekly.map(StoredWindow::from),
        }
    }
}

impl StoredLimits {
    fn restore(self) -> Option<Reading<UsageLimits>> {
        let limits = UsageLimits {
            short: self.short.map(StoredWindow::restore).transpose().ok()?,
            weekly: self.weekly.map(StoredWindow::restore).transpose().ok()?,
        };
        Some(Reading::new(
            limits,
            Timestamp::from_unix_seconds(self.read_at),
        ))
    }
}

impl From<UsageWindow> for StoredWindow {
    fn from(window: UsageWindow) -> Self {
        Self {
            used: window.used.value(),
            length_seconds: window.length.as_secs(),
            resets_at: window.resets_at.map(Timestamp::unix_seconds),
        }
    }
}

impl StoredWindow {
    fn restore(self) -> Result<UsageWindow, InvalidPercent> {
        Ok(UsageWindow {
            used: Percent::new(self.used).ok_or(InvalidPercent)?,
            length: Duration::from_secs(self.length_seconds),
            resets_at: self.resets_at.map(Timestamp::from_unix_seconds),
        })
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_sources::github::parse_response;

    use super::*;

    const GITHUB_FIXTURE: &str = include_str!("../../sources/fixtures/github/response.json");

    fn limits() -> Reading<UsageLimits> {
        let window = UsageWindow {
            used: Percent::new(42.5).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(1_900_003_600)),
        };
        Reading::new(
            UsageLimits {
                short: Some(window),
                weekly: Some(UsageWindow {
                    resets_at: None,
                    ..window
                }),
            },
            Timestamp::from_unix_seconds(1_900_000_000),
        )
    }

    fn github() -> Reading<GitHubSnapshot> {
        let snapshot = parse_response(GITHUB_FIXTURE.as_bytes(), Timestamp::from_unix_seconds(0))
            .expect("fixture parses");
        assert!(snapshot.actions.latest_run.is_some());
        Reading::new(snapshot, Timestamp::from_unix_seconds(1_900_000_100))
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "refined-windows-cache-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).expect("temp folder");
        folder.join(FILE_NAME)
    }

    #[test]
    fn a_saved_cache_loads_back_unchanged() {
        let path = temp_path("roundtrip");
        let cache = Cache {
            codex: Some(limits()),
            codex_plan: Some("Plus".to_owned()),
            claude: Some(limits()),
            github: Some(github()),
            github_account: Some("octocat".to_owned()),
            announced_release: Some("0.7.0".to_owned()),
        };
        cache.save(&path).expect("saved");
        assert_eq!(Cache::load(&path), cache);
        let leftovers = std::fs::read_dir(path.parent().expect("folder"))
            .expect("listing")
            .count();
        assert_eq!(leftovers, 1);
        std::fs::remove_dir_all(path.parent().expect("folder")).expect("cleanup");
    }

    #[test]
    fn a_cache_saved_before_actions_and_update_times_still_loads() {
        let bytes = br#"{"version":1,"codex":null,"github":{"read_at":1900000100,"snapshot":{
            "login":"ana-sample",
            "calendar":{"total":0,"weeks":[]},
            "month_commits":{"total":0,"top_repositories":[]},
            "authored_pull_requests":{"total":1,"items":[{"title":"Add dark theme toggle",
                "repository":"ana-sample/lantern","number":42,
                "url":"https://github.com/ana-sample/lantern/pull/42","checks":"Success"}]},
            "review_requests":{"total":0,"items":[]},
            "default_branches":[],
            "warnings":[]}}}"#;
        let github = Cache::decode(bytes)
            .and_then(|cache| cache.github)
            .expect("old github snapshot loads");
        assert_eq!(
            github.value.authored_pull_requests.items[0].updated_at,
            None
        );
        assert_eq!(github.value.actions.failed_runs, []);
        assert_eq!(github.value.actions.latest_run, None);
    }

    #[test]
    fn a_missing_file_gives_an_empty_cache() {
        assert_eq!(
            Cache::load(Path::new(r"Z:\missing\cache.json")),
            Cache::default()
        );
    }

    #[test]
    fn a_corrupt_file_gives_an_empty_cache() {
        assert_eq!(Cache::decode(b"{ not json"), None);
    }

    #[test]
    fn another_version_is_ignored() {
        assert_eq!(
            Cache::decode(br#"{"version":99,"codex":null,"github":null}"#),
            None
        );
    }

    #[test]
    fn a_file_with_the_wrong_kind_of_value_is_ignored() {
        let bytes = br#"{"version":1,"codex":{"read_at":1,"short":{"used":"x","length_seconds":1,"resets_at":2},"weekly":null},"github":null}"#;
        assert_eq!(Cache::decode(bytes), None);
    }
}
