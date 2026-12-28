use refined_windows_core::freshness::Source;
use refined_windows_core::time::Timestamp;
use refined_windows_core::version::Version;

use crate::failure::Cause;
use crate::format;
use crate::language::{Language, Locale};
use crate::local_time::to_local;

pub(crate) const DOWNLOAD_PAGE: &str = "https://github.com/chanuar/refined-windows/releases/latest";
pub(crate) const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub(crate) fn is_newer(version: Version) -> bool {
    Version::parse(CURRENT).is_some_and(|current| version > current)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseAnswer {
    pub(crate) outcome: Result<Version, Cause>,
    pub(crate) at: Timestamp,
    /// Each new version is announced once, also after the app starts again.
    pub(crate) announce: bool,
}

#[derive(Debug, Default)]
pub(crate) struct AppUpdates {
    latest: Option<Version>,
    last: Option<ReleaseAnswer>,
    checking: bool,
}

impl AppUpdates {
    pub(crate) const fn asked(&mut self) {
        self.checking = true;
    }

    /// Gives the version to announce. Whoever asked is already looking at the answer.
    pub(crate) fn answered(&mut self, answer: ReleaseAnswer) -> Option<Version> {
        let asked = std::mem::take(&mut self.checking);
        let latest = answer.outcome.ok();
        self.latest = latest.or(self.latest);
        let announced = latest.filter(|_| answer.announce && !asked);
        self.last = Some(answer);
        announced
    }

    pub(crate) fn newer(&self) -> Option<Version> {
        self.latest.filter(|latest| is_newer(*latest))
    }

    pub(crate) fn failed(&self) -> bool {
        !self.checking && self.last.as_ref().is_some_and(|last| last.outcome.is_err())
    }

    pub(crate) fn note(&self, now: Timestamp, locale: Locale) -> Option<String> {
        if self.checking {
            return Some(locale.pick("Comprobando…", "Checking…").to_owned());
        }
        let last = self.last.as_ref()?;
        if let Err(cause) = last.outcome {
            let why = cause.text(Source::GitHub, locale);
            return Some(match locale.language {
                Language::Spanish => format!("No se ha podido comprobar: {why}."),
                Language::English => format!("Could not check: {why}."),
            });
        }
        let checked = format::checked_text(to_local(now)?, to_local(last.at)?, locale);
        Some(if self.newer().is_some() {
            checked
        } else {
            format!(
                "{} {checked}",
                locale.pick("Es la más reciente.", "It is the latest.")
            )
        })
    }
}

pub(crate) fn announcement(version: Version, locale: Locale) -> (String, String) {
    let title = match locale.language {
        Language::Spanish => format!("Refined Windows {version} disponible"),
        Language::English => format!("Refined Windows {version} is available"),
    };
    let body = locale.pick(
        "Descárgala desde los ajustes: clic derecho en una píldora.",
        "Download it from the settings: right click a pill.",
    );
    (title, body.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;

    const NOW: Timestamp = Timestamp::from_unix_seconds(1_900_000_000);

    fn version(text: &str) -> Version {
        Version::parse(text).expect("version")
    }

    fn answer(outcome: Result<Version, Cause>) -> ReleaseAnswer {
        ReleaseAnswer {
            outcome,
            at: NOW,
            announce: true,
        }
    }

    #[test]
    fn this_version_is_one_that_can_be_compared() {
        assert!(Version::parse(CURRENT).is_some());
        assert!(!is_newer(version(CURRENT)));
        assert!(is_newer(version("999.0.0")));
    }

    #[test]
    fn a_new_version_is_offered_and_announced() {
        let mut updates = AppUpdates::default();
        let newest = version("999.0.0");
        assert_eq!(updates.answered(answer(Ok(newest))), Some(newest));
        assert_eq!(updates.newer(), Some(newest));
    }

    #[test]
    fn whoever_asked_gets_the_answer_only_in_the_settings() {
        let mut updates = AppUpdates::default();
        updates.asked();
        assert_eq!(updates.note(NOW, SPANISH).as_deref(), Some("Comprobando…"));
        assert_eq!(updates.answered(answer(Ok(version("999.0.0")))), None);
        assert!(updates.newer().is_some());
    }

    #[test]
    fn a_failed_check_keeps_the_version_found_before() {
        let mut updates = AppUpdates::default();
        let _announced = updates.answered(answer(Ok(version("999.0.0"))));
        assert!(!updates.failed());
        assert_eq!(updates.answered(answer(Err(Cause::Offline))), None);
        assert!(updates.failed());
        assert!(updates.newer().is_some());
        assert_eq!(
            updates.note(NOW, SPANISH).as_deref(),
            Some("No se ha podido comprobar: sin conexión.")
        );
    }

    #[test]
    fn having_the_latest_is_said_with_the_time_of_the_check() {
        let mut updates = AppUpdates::default();
        assert_eq!(updates.note(NOW, SPANISH), None);
        let _announced = updates.answered(answer(Ok(version(CURRENT))));
        assert_eq!(updates.newer(), None);
        let note = updates.note(NOW, SPANISH).expect("note");
        assert!(
            note.starts_with("Es la más reciente. Comprobado a la"),
            "{note}"
        );
    }
}
