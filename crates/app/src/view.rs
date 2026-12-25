use refined_windows_core::freshness::{Reading, Source};
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::UsageLimits;
use refined_windows_shell::Labels;
use refined_windows_sources::github::GitHubSnapshot;

use crate::data_thread::Update;

pub(crate) const GITHUB_PILL: usize = 0;
pub(crate) const LIMITS_PILL: usize = 1;

#[derive(Debug, Default)]
pub(crate) struct View {
    codex: Option<Reading<UsageLimits>>,
    claude: Option<Reading<UsageLimits>>,
    github: Option<Reading<GitHubSnapshot>>,
    codex_failed: bool,
    github_failed: bool,
}

impl View {
    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Codex(reading) => {
                self.codex = Some(reading);
                self.codex_failed = false;
            }
            Update::Claude(reading) => self.claude = Some(reading),
            Update::GitHub(reading) => {
                self.github = Some(reading);
                self.github_failed = false;
            }
            Update::Failed(Source::Codex, _) => self.codex_failed = true,
            Update::Failed(Source::GitHub, _) => self.github_failed = true,
            Update::Failed(Source::Claude, _) => {}
        }
    }

    pub(crate) fn write_labels(&self, labels: &mut Labels<'_>, now: Timestamp) {
        labels.set(LIMITS_PILL, &self.limits_text(now));
        labels.set(GITHUB_PILL, &self.github_text());
    }

    fn limits_text(&self, now: Timestamp) -> String {
        let codex = service_text("Codex", self.codex.as_ref(), self.codex_failed, now);
        let claude = service_text("Claude", self.claude.as_ref(), false, now);
        [codex, claude]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    fn github_text(&self) -> String {
        match (&self.github, self.github_failed) {
            (Some(_), _) => "GitHub".to_owned(),
            (None, true) => "GitHub ?".to_owned(),
            (None, false) => String::new(),
        }
    }
}

fn service_text(
    name: &str,
    reading: Option<&Reading<UsageLimits>>,
    failed: bool,
    now: Timestamp,
) -> Option<String> {
    let Some(reading) = reading else {
        return failed.then(|| format!("{name} ?"));
    };
    let window = reading.value.short.or(reading.value.weekly)?;
    let shown = window.state_at(now).shown_percent().value().round();
    Some(format!("{name} {shown:.0}"))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use refined_windows_core::usage::{Percent, UsageWindow};

    use super::*;

    const NOW: i64 = 1_900_000_000;

    fn limits(used: f64, resets_in: i64) -> Reading<UsageLimits> {
        let window = UsageWindow {
            used: Percent::new(used).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: Timestamp::from_unix_seconds(NOW + resets_in),
        };
        Reading::new(
            UsageLimits {
                short: Some(window),
                weekly: None,
            },
            Timestamp::from_unix_seconds(NOW - 30),
        )
    }

    fn now() -> Timestamp {
        Timestamp::from_unix_seconds(NOW)
    }

    #[test]
    fn nothing_known_shows_nothing() {
        let view = View::default();
        assert_eq!(view.limits_text(now()), "");
        assert_eq!(view.github_text(), "");
    }

    #[test]
    fn both_services_are_shown_rounded() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(93.6, 600)));
        view.apply(Update::Claude(limits(22.6, 600)));
        assert_eq!(view.limits_text(now()), "Codex 94 · Claude 23");
    }

    #[test]
    fn an_expired_window_shows_zero() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(94.0, -60)));
        assert_eq!(view.limits_text(now()), "Codex 0");
    }

    #[test]
    fn a_failure_without_data_shows_a_question_mark() {
        let mut view = View::default();
        view.apply(Update::Failed(Source::Codex, "not installed".to_owned()));
        view.apply(Update::Failed(Source::GitHub, "offline".to_owned()));
        assert_eq!(view.limits_text(now()), "Codex ?");
        assert_eq!(view.github_text(), "GitHub ?");
    }

    #[test]
    fn a_failure_keeps_the_last_good_value() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 600)));
        view.apply(Update::Failed(Source::Codex, "timed out".to_owned()));
        assert_eq!(view.limits_text(now()), "Codex 40");
    }
}
