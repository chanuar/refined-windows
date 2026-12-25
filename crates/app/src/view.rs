use std::sync::mpsc::Receiver;

use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scene::{Scene, TextMetrics};
use refined_windows_core::time::{Clock, Timestamp};
use refined_windows_core::usage::{UsageLimits, UsageWindow, WindowState};
use refined_windows_shell::{PillView, Pills, Presenter};
use refined_windows_sources::github::{CheckState, GitHubSnapshot};

use crate::data_thread::Update;
use crate::format;
use crate::local_time::{LocalDateTime, to_local};
use crate::panel_scenes::{Note, ServiceSection, WindowRow, limits_panel};
use crate::pill_scenes::{ActivityPill, Gauge, github_pill, limits_pill};
use crate::theme::{AMBER, RED, TRANSPARENT, level_color};

pub(crate) const GITHUB_PILL: usize = 0;
pub(crate) const LIMITS_PILL: usize = 1;
pub(crate) const PILL_PRIORITIES: [u8; 4] = [3, 4, 2, 1];
const MINI_GRID_WEEKS: usize = 8;
const FIVE_HOURS: std::time::Duration = std::time::Duration::from_hours(5);

pub(crate) struct AppPresenter<C> {
    inbox: Receiver<Update>,
    view: View,
    clock: C,
}

impl<C: Clock> AppPresenter<C> {
    pub(crate) fn new(inbox: Receiver<Update>, clock: C) -> Self {
        Self {
            inbox,
            view: View::default(),
            clock,
        }
    }
}

impl<C: Clock> Presenter for AppPresenter<C> {
    fn refresh(&mut self, pills: &mut Pills<'_>) {
        for update in self.inbox.try_iter() {
            self.view.apply(update);
        }
        let now = self.clock.now();
        let limits = self.view.limits_pill(now, pills.metrics());
        let github =
            to_local(now).and_then(|local| self.view.github_pill(now, local, pills.metrics()));
        pills.set(LIMITS_PILL, limits);
        pills.set(GITHUB_PILL, github);
    }

    fn panel(&mut self, pill: usize, metrics: &dyn TextMetrics) -> Option<Scene> {
        let now = self.clock.now();
        let local = to_local(now)?;
        match pill {
            LIMITS_PILL => self.view.limits_panel(now, local, metrics),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct View {
    codex: Option<Reading<UsageLimits>>,
    codex_plan: Option<String>,
    claude: Option<Reading<UsageLimits>>,
    github: Option<Reading<GitHubSnapshot>>,
    github_failed: bool,
}

impl View {
    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Codex(reading) => self.codex = Some(reading),
            Update::CodexPlan(plan) => self.codex_plan = Some(plan),
            Update::Claude(reading) => self.claude = Some(reading),
            Update::GitHub(reading) => {
                self.github = Some(reading);
                self.github_failed = false;
            }
            Update::Failed(Source::GitHub, _) => self.github_failed = true,
            Update::Failed(Source::Codex | Source::Claude, _) => {}
        }
    }

    fn limits_pill(&self, now: Timestamp, metrics: &dyn TextMetrics) -> Option<PillView> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let gauges = [
            gauge("Codex", self.codex.as_ref(), Source::Codex, now),
            gauge("Claude", self.claude.as_ref(), Source::Claude, now),
        ];
        Some(PillView {
            scene: limits_pill(&gauges, metrics),
            name: limits_name(&gauges),
        })
    }

    fn limits_panel(
        &self,
        now: Timestamp,
        local: LocalDateTime,
        metrics: &dyn TextMetrics,
    ) -> Option<Scene> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let sections = [
            ServiceSection {
                name: "Codex",
                plan: self.codex_plan.as_ref().map(|plan| format!("plan {plan}")),
                windows: window_rows(self.codex.as_ref(), now, local),
                note: service_note(self.codex.as_ref(), Source::Codex, now, local),
            },
            ServiceSection {
                name: "Claude Code",
                plan: None,
                windows: window_rows(self.claude.as_ref(), now, local),
                note: service_note(self.claude.as_ref(), Source::Claude, now, local),
            },
        ];
        Some(limits_panel(&sections, metrics))
    }

    fn github_pill(
        &self,
        now: Timestamp,
        local: LocalDateTime,
        metrics: &dyn TextMetrics,
    ) -> Option<PillView> {
        let reading = self.github.as_ref()?;
        let snapshot = &reading.value;
        let stale = reading.freshness(Source::GitHub, now) == Freshness::Stale;
        let offline = self.github_failed && stale;
        let count = snapshot.month_commits.total.to_string();
        let caption = if offline {
            format::last_read_github(local, to_local(reading.read_at)?, reading.age(now), false)
        } else {
            format::commits_this_month_short(local.month())
        };
        let pill = ActivityPill {
            weeks: if offline {
                Vec::new()
            } else {
                last_weeks(snapshot)
            },
            count: count.clone(),
            caption,
            dot: attention_dot(snapshot),
            dimmed: stale,
        };
        Some(PillView {
            scene: github_pill(&pill, metrics),
            name: format!(
                "Actividad en GitHub: {count} {}",
                format::commits_this_month(local.month())
            ),
        })
    }
}

fn gauge(
    name: &'static str,
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    now: Timestamp,
) -> Gauge {
    let window = reading.and_then(|reading| reading.value.short.or(reading.value.weekly));
    let (Some(reading), Some(window)) = (reading, window) else {
        return Gauge {
            name,
            value: "sin datos".to_owned(),
            fraction: None,
            color: TRANSPARENT,
            stale: false,
        };
    };
    let state = window.state_at(now);
    let shown = state.shown_percent().value();
    Gauge {
        name,
        value: format::percent(shown),
        fraction: Some(percent_fraction(shown)),
        color: level_color(state.level()),
        stale: reading.freshness(source, now) == Freshness::Stale
            || state.is_pending_confirmation(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a percent between 0 and 100 fits in f32 without meaningful loss"
)]
fn percent_fraction(percent: f64) -> f32 {
    (percent / 100.0) as f32
}

fn limits_name(gauges: &[Gauge]) -> String {
    let parts: Vec<String> = gauges
        .iter()
        .map(|gauge| match gauge.fraction {
            None => format!("{} sin datos", gauge.name),
            Some(_) if gauge.stale => format!(
                "{} {} por ciento, dato desactualizado",
                gauge.name,
                gauge.value.trim_end_matches('%')
            ),
            Some(_) => format!(
                "{} {} por ciento",
                gauge.name,
                gauge.value.trim_end_matches('%')
            ),
        })
        .collect();
    format!("Límites de uso: {}", parts.join(", "))
}

fn window_rows(
    reading: Option<&Reading<UsageLimits>>,
    now: Timestamp,
    local: LocalDateTime,
) -> Vec<WindowRow> {
    let Some(reading) = reading else {
        return Vec::new();
    };
    let short = reading
        .value
        .short
        .map(|window| (short_label(&window), window));
    let weekly = reading.value.weekly.map(|window| ("Semana", window));
    short
        .into_iter()
        .chain(weekly)
        .map(|(label, window)| window_row(label, &window, now, local))
        .collect()
}

fn short_label(window: &UsageWindow) -> &'static str {
    if window.length == FIVE_HOURS {
        "Ventana de 5 horas"
    } else {
        "Ventana corta"
    }
}

fn window_row(
    label: &'static str,
    window: &UsageWindow,
    now: Timestamp,
    local: LocalDateTime,
) -> WindowRow {
    let state = window.state_at(now);
    let shown = state.shown_percent().value();
    let reset = match (state, to_local(window.resets_at)) {
        (WindowState::Active { time_left, .. }, Some(reset)) => {
            format::reset_text(local, reset, time_left)
        }
        (WindowState::Active { .. }, None) => String::new(),
        (WindowState::Expired, _) => "Reiniciada, pendiente de confirmar".to_owned(),
    };
    WindowRow {
        label,
        percent: format::percent(shown),
        fraction: percent_fraction(shown),
        color: level_color(state.level()),
        reset,
    }
}

fn service_note(
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    now: Timestamp,
    local: LocalDateTime,
) -> Option<Note> {
    let Some(reading) = reading else {
        return Some(Note {
            text: match source {
                Source::Claude => "Sin datos todavía. Llegan al usar Claude Code.",
                _ => "Sin datos todavía.",
            }
            .to_owned(),
            warning: false,
        });
    };
    let fresh = reading.freshness(source, now) != Freshness::Stale;
    Some(Note {
        text: format::updated_text(local, to_local(reading.read_at)?, reading.age(now), fresh),
        warning: !fresh,
    })
}

fn last_weeks(snapshot: &GitHubSnapshot) -> Vec<[Option<u32>; 7]> {
    let weeks = &snapshot.calendar.weeks;
    weeks[weeks.len().saturating_sub(MINI_GRID_WEEKS)..]
        .iter()
        .map(|week| {
            let mut days = [None; 7];
            for (slot, day) in days.iter_mut().zip(&week.days) {
                *slot = Some(day.count);
            }
            days
        })
        .collect()
}

fn attention_dot(snapshot: &GitHubSnapshot) -> Option<refined_windows_core::scene::Color> {
    if snapshot
        .default_branches
        .iter()
        .any(|branch| branch.checks == CheckState::Failure)
    {
        Some(RED)
    } else if snapshot.review_requests.total > 0 {
        Some(AMBER)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use refined_windows_core::scene::Shape;
    use refined_windows_core::usage::Percent;

    use super::*;
    use crate::pill_scenes::tests::FixedWidthText;

    const NOW: i64 = 1_900_000_000;

    fn now() -> Timestamp {
        Timestamp::from_unix_seconds(NOW)
    }

    fn limits(used: f64, resets_in: i64, read_ago: i64) -> Reading<UsageLimits> {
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
            Timestamp::from_unix_seconds(NOW - read_ago),
        )
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn panel(view: &View) -> Vec<String> {
        let local = to_local(now()).expect("local time");
        texts(
            &view
                .limits_panel(now(), local, &FixedWidthText)
                .expect("panel"),
        )
    }

    #[test]
    fn nothing_known_shows_no_limits() {
        let view = View::default();
        assert_eq!(view.limits_pill(now(), &FixedWidthText), None);
        let local = to_local(now()).expect("local time");
        assert_eq!(view.limits_panel(now(), local, &FixedWidthText), None);
    }

    #[test]
    fn the_pill_names_both_services_for_screen_readers() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(93.6, 600, 30)));
        let pill = view.limits_pill(now(), &FixedWidthText).expect("pill");
        assert_eq!(
            pill.name,
            "Límites de uso: Codex 94 por ciento, Claude sin datos"
        );
    }

    #[test]
    fn an_expired_window_shows_zero_pending_confirmation() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(94.0, -60, 30)));
        let shown = panel(&view);
        assert!(shown.contains(&"0%".to_owned()));
        assert!(shown.contains(&"Reiniciada, pendiente de confirmar".to_owned()));
    }

    #[test]
    fn the_codex_plan_appears_next_to_its_name() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        view.apply(Update::CodexPlan("Plus".to_owned()));
        assert!(panel(&view).contains(&"plan Plus".to_owned()));
    }

    #[test]
    fn old_data_is_flagged_in_the_pill_and_the_panel() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 6000, 3 * 60 * 60)));
        let pill = view.limits_pill(now(), &FixedWidthText).expect("pill");
        assert!(pill.name.contains("dato desactualizado"));
        assert!(
            panel(&view)
                .iter()
                .any(|text| text.starts_with("Sin datos nuevos desde"))
        );
    }

    #[test]
    fn claude_without_data_explains_where_it_comes_from() {
        let mut view = View::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        assert!(
            panel(&view).contains(&"Sin datos todavía. Llegan al usar Claude Code.".to_owned())
        );
    }
}
