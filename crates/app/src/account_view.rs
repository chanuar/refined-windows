use std::time::Duration;

use refined_windows_core::claude_tasks::{FailedPart, Failure, address_of};
use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scene::{Color, Scene, TextMetrics};
use refined_windows_core::time::Timestamp;
use refined_windows_core::usage::{Percent, UsageLimits, UsageWindow, WindowState};
use refined_windows_shell::PillView;
use refined_windows_sources::github::{
    CheckState, ContributionWeek, GitHubSnapshot, PullRequest, PullRequestList, RunConclusion,
    WorkflowRun,
};
use refined_windows_sources::gitlab::GitLabSnapshot;

use crate::activity_panel::{
    ActivityLook, ActivityPanel, MAX_ROWS, MonthStart, RepositoryBar, Row, RowList, Tile,
    activity_panel,
};
use crate::data_thread::Update;
use crate::failure::Cause;
use crate::format;
use crate::gitlab_view;
use crate::language::{Language, Locale};
use crate::local_time::{LocalDateTime, calendar_date, to_local};
use crate::panel_scenes::{Note, ServiceSection, WindowRow, limits_panel};
use crate::pill_scenes::{ActivityIcon, ActivityPill, Gauge, activity_pill, limits_pill};
use crate::theme::{Palette, TRANSPARENT};
use crate::view::{GITHUB_PILL, GITLAB_PILL, LIMITS_PILL};

const MINI_GRID_WEEKS: usize = 8;
const MIN_WEEKS_FOR_FIRST_MONTH: usize = 3;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const EPOCH_WEEKDAY_FROM_SUNDAY: i64 = 4;
const PULLS_URL: &str = "https://github.com/pulls";
const REVIEWS_URL: &str = "https://github.com/pulls/review-requested";
const NO_CHECKS_ALPHA: u8 = 89;
const FIVE_HOURS: Duration = Duration::from_hours(5);
const DAY: Duration = Duration::from_hours(24);
const HALF_DAY: Duration = Duration::from_hours(12);

#[derive(Debug, Default)]
pub(crate) struct AccountView {
    pub(crate) codex: Option<Reading<UsageLimits>>,
    codex_plan: Option<String>,
    pub(crate) claude: Option<Reading<UsageLimits>>,
    github: Option<Reading<GitHubSnapshot>>,
    gitlab: Option<Reading<GitLabSnapshot>>,
    codex_failure: Option<Cause>,
    claude_failure: Option<Cause>,
    github_failure: Option<Cause>,
    gitlab_failure: Option<Cause>,
}

pub(crate) struct Site {
    pub(crate) name: &'static str,
    pub(crate) number_mark: char,
}

const GITHUB: Site = Site {
    name: "GitHub",
    number_mark: '#',
};

impl AccountView {
    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Codex(reading) => {
                self.codex = Some(reading);
                self.codex_failure = None;
            }
            Update::CodexPlan(plan) => self.codex_plan = plan,
            Update::Claude(reading) => {
                self.claude = Some(reading);
                self.claude_failure = None;
            }
            Update::GitHub(reading) => {
                self.github = Some(reading);
                self.github_failure = None;
            }
            Update::GitHubAccountChanged => self.github = None,
            Update::GitLab(reading) => {
                self.gitlab = Some(reading);
                self.gitlab_failure = None;
            }
            Update::Release(_) => {}
            Update::Failed(Source::Codex, cause) => self.codex_failure = Some(cause),
            Update::Failed(Source::Claude, cause) => self.claude_failure = Some(cause),
            Update::Failed(Source::GitHub, cause) => {
                if cause == Cause::NotSignedIn {
                    self.github = None;
                }
                self.github_failure = Some(cause);
            }
            Update::Failed(Source::GitLab, cause) => {
                if cause == Cause::NotSignedIn {
                    self.gitlab = None;
                }
                self.gitlab_failure = Some(cause);
            }
        }
    }

    pub(crate) fn missing_data(&self, pill: usize, locale: Locale) -> Vec<String> {
        match pill {
            GITHUB_PILL if self.github.is_none() => {
                no_data(self.github_failure, Source::GitHub, locale)
            }
            GITLAB_PILL if self.gitlab.is_none() => {
                no_data(self.gitlab_failure, Source::GitLab, locale)
            }
            LIMITS_PILL if self.codex.is_none() && self.claude.is_none() => [
                (self.codex_failure, Source::Codex),
                (self.claude_failure, Source::Claude),
            ]
            .into_iter()
            .filter_map(|(failure, source)| Some(failure?.text(source, locale).to_owned()))
            .collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn limits_pill(
        &self,
        now: Timestamp,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<PillView> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let gauges = [
            gauge(
                "Codex",
                self.codex.as_ref(),
                Source::Codex,
                now,
                palette,
                locale,
            ),
            gauge(
                "Claude",
                self.claude.as_ref(),
                Source::Claude,
                now,
                palette,
                locale,
            ),
        ];
        Some(PillView {
            scene: limits_pill(&gauges, palette, metrics),
            name: limits_name(&gauges, locale),
        })
    }

    pub(crate) fn limits_panel(
        &self,
        now: Timestamp,
        local: LocalDateTime,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<Scene> {
        if self.codex.is_none() && self.claude.is_none() {
            return None;
        }
        let sections = [
            ServiceSection {
                name: "Codex",
                plan: self.codex_plan.as_ref().map(|plan| match locale.language {
                    Language::Spanish => format!("plan {plan}"),
                    Language::English => format!("{plan} plan"),
                }),
                windows: window_rows(self.codex.as_ref(), now, local, palette, locale),
                note: service_note(
                    self.codex.as_ref(),
                    Source::Codex,
                    self.codex_failure,
                    now,
                    local,
                    locale,
                ),
            },
            ServiceSection {
                name: "Claude Code",
                plan: None,
                windows: window_rows(self.claude.as_ref(), now, local, palette, locale),
                note: service_note(
                    self.claude.as_ref(),
                    Source::Claude,
                    self.claude_failure,
                    now,
                    local,
                    locale,
                ),
            },
        ];
        Some(limits_panel(&sections, palette, metrics, locale))
    }

    pub(crate) fn failing_in_github(&self) -> Vec<String> {
        self.github.as_ref().map_or_default(|reading| {
            let snapshot = &reading.value;
            let runs = snapshot.actions.failed_runs.iter();
            let branches = snapshot.failing_default_branches();
            runs.filter_map(|run| address_of(&run.url, &run.repository))
                .chain(
                    branches.filter_map(|branch| {
                        address_of(&branch.repository_url, &branch.repository)
                    }),
                )
                .collect()
        })
    }

    pub(crate) fn failing_in_gitlab(&self) -> Vec<String> {
        self.gitlab.as_ref().map_or_default(|reading| {
            let runs = reading.value.pipelines.failed_runs.iter();
            runs.filter_map(|run| address_of(&run.url, &run.repository))
                .collect()
        })
    }

    pub(crate) fn github_panel(&self, look: &ActivityLook<'_>) -> Option<Scene> {
        let ActivityLook {
            now,
            local,
            palette,
            metrics,
            locale,
            ..
        } = *look;
        let reading = self.github.as_ref()?;
        let snapshot = &reading.value;
        let stale = reading.freshness(Source::GitHub, now) == Freshness::Stale;
        let failure = self
            .github_failure
            .map(|cause| cause.text(Source::GitHub, locale));
        let read = format::last_read(
            local,
            to_local(reading.read_at)?,
            reading.age(now),
            failure,
            locale,
        );
        let partial = !snapshot.warnings.is_empty();
        let scope = if partial {
            locale.pick(" · datos incompletos", " · incomplete data")
        } else {
            ""
        };
        let month = month_of(reading);
        let panel = ActivityPanel {
            title: locale.pick("Actividad en GitHub", "GitHub activity"),
            status: format!("{}{scope} · {read}", snapshot.login),
            status_warning: stale || partial,
            tiles: github_tiles(snapshot, month, locale),
            weeks: snapshot.calendar.weeks.iter().map(week_slots).collect(),
            months: month_starts(&snapshot.calendar.weeks, locale),
            left_lists: vec![
                pull_request_list(
                    &GITHUB,
                    locale.pick("Pendientes de tu revisión", "Waiting for your review"),
                    &snapshot.review_requests,
                    REVIEWS_URL,
                    now,
                    |_| (palette.amber, None),
                    locale,
                ),
                pull_request_list(
                    &GITHUB,
                    locale.pick("Tus PRs abiertas", "Your open PRs"),
                    &snapshot.authored_pull_requests,
                    PULLS_URL,
                    now,
                    |pull| {
                        (
                            check_color(pull.checks, palette),
                            check_text(pull.checks, locale),
                        )
                    },
                    locale,
                ),
            ],
            right_lists: vec![failure_list(snapshot, look), last_run_list(snapshot, look)],
            repositories_title: format::repositories_with_most_commits(month, locale),
            no_repositories: format::no_commits(month, locale),
            repositories: snapshot
                .month_commits
                .top_repositories
                .iter()
                .map(|repository| RepositoryBar {
                    name: repository.repository.clone(),
                    count: repository.commits,
                    url: format!("https://github.com/{}", repository.repository),
                })
                .collect(),
        };
        Some(activity_panel(&panel, palette, metrics, locale))
    }

    pub(crate) fn gitlab_panel(&self, look: &ActivityLook<'_>) -> Option<Scene> {
        gitlab_view::panel(self.gitlab.as_ref()?, self.gitlab_failure, look)
    }

    pub(crate) fn gitlab_pill(
        &self,
        now: Timestamp,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<PillView> {
        let reading = self.gitlab.as_ref()?;
        let failure = self.gitlab_failure;
        Some(gitlab_view::pill(
            reading, failure, now, palette, metrics, locale,
        ))
    }

    pub(crate) fn github_pill(
        &self,
        now: Timestamp,
        palette: &Palette,
        metrics: &dyn TextMetrics,
        locale: Locale,
    ) -> Option<PillView> {
        let reading = self.github.as_ref()?;
        let snapshot = &reading.value;
        let stale = reading.freshness(Source::GitHub, now) == Freshness::Stale;
        let failure = self.github_failure.filter(|_| stale);
        let month = month_of(reading);
        let count = snapshot.month_commits.total.to_string();
        let caption = match failure {
            Some(cause @ Cause::Offline) => format!(
                "{}, {}",
                cause.text(Source::GitHub, locale),
                format::data_age(reading.age(now), locale)
            ),
            Some(_) => format::data_age(reading.age(now), locale),
            None => format::commits_this_month_short(snapshot.month_commits.total, month, locale),
        };
        let pill = ActivityPill {
            icon: ActivityIcon::Commit,
            weeks: if failure.is_some() {
                Vec::new()
            } else {
                last_weeks(&snapshot.calendar.weeks)
            },
            count: count.clone(),
            caption,
            dot: attention_dot(snapshot, palette),
            dimmed: stale,
        };
        Some(PillView {
            scene: activity_pill(&pill, palette, metrics),
            name: format!(
                "{}: {count} {}{}",
                locale.pick("Actividad en GitHub", "GitHub activity"),
                format::commits_this_month(snapshot.month_commits.total, month, locale),
                spoken_marks(
                    has_failed_checks(snapshot)
                        .then(|| locale.pick("hay checks fallidos", "some checks failed")),
                    snapshot.review_requests.total,
                    stale.then(|| reading.age(now)),
                    locale
                )
            ),
        })
    }
}

/// What the dot of a pill and its dimmed look say to who sees them.
pub(crate) fn spoken_marks(
    failing: Option<&str>,
    reviews: u32,
    old: Option<Duration>,
    locale: Locale,
) -> String {
    let reviews =
        (reviews > 0).then(|| format!("{reviews} {}", format::pending_reviews(reviews, locale)));
    let marks = [
        failing.map(str::to_owned),
        reviews,
        old.map(|age| format::data_age(age, locale)),
    ];
    marks
        .into_iter()
        .flatten()
        .fold(String::new(), |spoken, mark| spoken + ", " + &mark)
}

fn no_data(failure: Option<Cause>, source: Source, locale: Locale) -> Vec<String> {
    failure
        .map(|cause| {
            format!(
                "{}: {}",
                locale.pick("Sin datos", "No data"),
                cause.text(source, locale)
            )
        })
        .into_iter()
        .collect()
}

fn gauge(
    name: &'static str,
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    now: Timestamp,
    palette: &Palette,
    locale: Locale,
) -> Gauge {
    let window = reading.and_then(|reading| reading.value.short.or(reading.value.weekly));
    let (Some(reading), Some(window)) = (reading, window) else {
        return Gauge {
            name,
            value: locale.pick("sin datos", "no data").to_owned(),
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
        color: palette.level(state.level()),
        stale: reading.freshness(source, now) == Freshness::Stale
            || state.is_pending_confirmation(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a percent between 0 and 100 fits in f32 without meaningful loss"
)]
pub(crate) fn percent_fraction(percent: f64) -> f32 {
    (percent / 100.0) as f32
}

fn limits_name(gauges: &[Gauge], locale: Locale) -> String {
    let parts: Vec<String> = gauges
        .iter()
        .map(|gauge| match gauge.fraction {
            None => format!("{} {}", gauge.name, locale.pick("sin datos", "no data")),
            Some(_) if gauge.stale => format!(
                "{} {} {}",
                gauge.name,
                gauge.value.trim_end_matches('%'),
                locale.pick("por ciento, dato desactualizado", "percent, outdated")
            ),
            Some(_) => format!(
                "{} {} {}",
                gauge.name,
                gauge.value.trim_end_matches('%'),
                locale.pick("por ciento", "percent")
            ),
        })
        .collect();
    format!(
        "{}: {}",
        locale.pick("Límites de uso", "Usage limits"),
        parts.join(", ")
    )
}

fn window_rows(
    reading: Option<&Reading<UsageLimits>>,
    now: Timestamp,
    local: LocalDateTime,
    palette: &Palette,
    locale: Locale,
) -> Vec<WindowRow> {
    let Some(reading) = reading else {
        return Vec::new();
    };
    let short = reading
        .value
        .short
        .map(|window| (short_label(&window, locale), window));
    let weekly = reading
        .value
        .weekly
        .map(|window| (long_label(&window, locale), window));
    short
        .into_iter()
        .chain(weekly)
        .map(|(label, window)| window_row(label, &window, now, local, palette, locale))
        .collect()
}

pub(crate) fn short_label(window: &UsageWindow, locale: Locale) -> &'static str {
    if window.length == FIVE_HOURS {
        locale.pick("Ventana de 5 horas", "5-hour window")
    } else {
        locale.pick("Ventana corta", "Short window")
    }
}

pub(crate) fn long_label(window: &UsageWindow, locale: Locale) -> &'static str {
    let days = (window.length + HALF_DAY).as_secs() / DAY.as_secs();
    if days == 7 {
        locale.pick("Semana", "Week")
    } else {
        locale.pick("Ventana larga", "Long window")
    }
}

fn window_row(
    label: &'static str,
    window: &UsageWindow,
    now: Timestamp,
    local: LocalDateTime,
    palette: &Palette,
    locale: Locale,
) -> WindowRow {
    let state = window.state_at(now);
    let shown = state.shown_percent().value();
    let reset = match (state, window.resets_at.and_then(to_local)) {
        (WindowState::Active { time_left, .. }, Some(reset)) => {
            format::reset_text(local, reset, time_left, locale)
        }
        (WindowState::Active { .. }, None) => String::new(),
        (WindowState::Undated { used }, _) if used == Percent::ZERO => {
            locale.pick("Sin uso todavía", "Not used yet").to_owned()
        }
        (WindowState::Undated { .. }, _) => locale
            .pick("Sin hora de reinicio", "No reset time")
            .to_owned(),
        (WindowState::Expired, _) => locale
            .pick(
                "Reiniciada, pendiente de confirmar",
                "Reset, waiting for confirmation",
            )
            .to_owned(),
    };
    WindowRow {
        label,
        percent: format::percent(shown),
        fraction: percent_fraction(shown),
        color: palette.level(state.level()),
        reset,
    }
}

pub(crate) fn month_of<T>(reading: &Reading<T>) -> u8 {
    calendar_date(reading.read_at).month()
}

fn service_note(
    reading: Option<&Reading<UsageLimits>>,
    source: Source,
    failure: Option<Cause>,
    now: Timestamp,
    local: LocalDateTime,
    locale: Locale,
) -> Option<Note> {
    let detail = failure
        .map(|cause| cause.text(source, locale))
        .or_else(|| {
            (source == Source::Claude).then_some(locale.pick(
                "Llegan desde Claude Code o la app de Claude",
                "They come from Claude Code or the Claude app",
            ))
        })
        .map(str::to_owned);
    let Some(reading) = reading else {
        return Some(Note {
            text: locale.pick("Sin datos todavía", "No data yet").to_owned(),
            detail,
            warning: false,
        });
    };
    let fresh = reading.freshness(source, now) != Freshness::Stale;
    let read_at = to_local(reading.read_at)?;
    Some(Note {
        text: format::updated_text(local, read_at, reading.age(now), fresh, locale),
        detail: detail.filter(|_| !fresh),
        warning: !fresh,
    })
}

pub(crate) fn last_weeks(weeks: &[ContributionWeek]) -> Vec<[Option<u32>; 7]> {
    weeks[weeks.len().saturating_sub(MINI_GRID_WEEKS)..]
        .iter()
        .map(week_slots)
        .collect()
}

pub(crate) fn week_slots(week: &ContributionWeek) -> [Option<u32>; 7] {
    let mut days = [None; 7];
    for day in &week.days {
        let days_since_epoch = day
            .date
            .start_utc()
            .unix_seconds()
            .div_euclid(SECONDS_PER_DAY);
        let sunday_first = (days_since_epoch + EPOCH_WEEKDAY_FROM_SUNDAY).rem_euclid(7);
        if let Some(slot) = usize::try_from(sunday_first)
            .ok()
            .and_then(|index| days.get_mut(index))
        {
            *slot = Some(day.count);
        }
    }
    days
}

pub(crate) fn month_starts(weeks: &[ContributionWeek], locale: Locale) -> Vec<MonthStart> {
    let mut starts: Vec<MonthStart> = Vec::new();
    let mut previous = None;
    for (index, week) in weeks.iter().enumerate() {
        let Some(first) = week.days.first() else {
            continue;
        };
        let month = first.date.month();
        if previous != Some(month) {
            starts.push(MonthStart {
                week: index,
                label: format::month_label(month, locale),
            });
            previous = Some(month);
        }
    }
    if let [first, second, ..] = starts.as_slice()
        && second.week - first.week < MIN_WEEKS_FOR_FIRST_MONTH
    {
        starts.remove(0);
    }
    starts
}

pub(crate) fn tile(value: u32, caption: String, url: &str, highlight: bool) -> Tile {
    Tile {
        value: value.to_string(),
        caption,
        url: url.to_owned(),
        highlight,
    }
}

pub(crate) fn pull_request_list(
    site: &Site,
    title: &'static str,
    list: &PullRequestList,
    all_url: &str,
    now: Timestamp,
    mark: impl Fn(&PullRequest) -> (Color, Option<&'static str>),
    locale: Locale,
) -> RowList {
    let rows: Vec<Row> = list
        .items
        .iter()
        .take(MAX_ROWS)
        .map(|pull| {
            let (dot, checks) = mark(pull);
            Row {
                title: pull.title.clone(),
                meta: pull_request_meta(site, pull, checks, now, locale),
                dot,
                url: pull.url.clone(),
                fix: None,
            }
        })
        .collect();
    let shown = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    RowList {
        title: title.to_owned(),
        more: (list.total > shown).then(|| Row {
            title: match locale.language {
                Language::Spanish => format!("Ver las {} en {}", list.total, site.name),
                Language::English => format!("See all {} on {}", list.total, site.name),
            },
            meta: String::new(),
            dot: TRANSPARENT,
            url: all_url.to_owned(),
            fix: None,
        }),
        rows,
        empty: locale.pick("Ninguna", "None"),
    }
}

fn pull_request_meta(
    site: &Site,
    pull: &PullRequest,
    checks: Option<&str>,
    now: Timestamp,
    locale: Locale,
) -> String {
    let updated = pull
        .updated_at
        .map(|at| format::ago(now.elapsed_since(Timestamp::from_unix_seconds(at)), locale));
    [
        Some(format!(
            "{} {}{}",
            pull.repository, site.number_mark, pull.number
        )),
        checks.map(str::to_owned),
        updated,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn github_tiles(snapshot: &GitHubSnapshot, month: u8, locale: Locale) -> Vec<Tile> {
    let profile = format!("https://github.com/{}", snapshot.login);
    vec![
        tile(
            snapshot.calendar.total,
            format::contributions_in_a_year(snapshot.calendar.total, locale).to_owned(),
            &profile,
            false,
        ),
        tile(
            snapshot.month_commits.total,
            format::commits_this_month(snapshot.month_commits.total, month, locale),
            &profile,
            false,
        ),
        tile(
            snapshot.authored_pull_requests.total,
            format::open_pull_requests(snapshot.authored_pull_requests.total, locale),
            PULLS_URL,
            false,
        ),
        tile(
            snapshot.review_requests.total,
            format::pending_reviews(snapshot.review_requests.total, locale),
            REVIEWS_URL,
            snapshot.review_requests.total > 0,
        ),
    ]
}

fn failure_list(snapshot: &GitHubSnapshot, look: &ActivityLook<'_>) -> RowList {
    let locale = look.locale;
    let runs: Vec<Row> = snapshot
        .actions
        .failed_runs
        .iter()
        .take(MAX_ROWS)
        .map(|run| {
            let part = FailedPart::Workflow {
                name: run.workflow.clone(),
                job: run.failed_job.clone(),
            };
            failed_run_row(run, part, look)
        })
        .collect();
    let failed = if runs.is_empty() {
        snapshot.failing_default_branches().count()
    } else {
        snapshot.actions.failed_runs.len()
    };
    let rows = if runs.is_empty() {
        snapshot
            .failing_default_branches()
            .take(MAX_ROWS)
            .map(|branch| Row {
                title: branch.repository.clone(),
                meta: format!("{} {}", locale.pick("falló en", "failed on"), branch.branch),
                dot: look.palette.red,
                url: format!("{}/actions", branch.repository_url),
                fix: look.offers_fixes.then(|| Failure {
                    part: FailedPart::DefaultBranch(branch.branch.clone()),
                    repository: branch.repository.clone(),
                    url: format!("{}/actions", branch.repository_url),
                }),
            })
            .collect()
    } else {
        runs
    };
    let title = locale.pick("GitHub Actions fallidas", "Failed GitHub Actions");
    RowList {
        title: if failed > rows.len() {
            format!(
                "{title}: {} {} {failed}",
                rows.len(),
                locale.pick("de", "of")
            )
        } else {
            title.to_owned()
        },
        rows,
        empty: none_in_recent_repositories(locale),
        more: None,
    }
}

const fn none_in_recent_repositories(locale: Locale) -> &'static str {
    locale.pick(
        "Ninguna en los últimos commits",
        "None in the latest commits",
    )
}

fn last_run_list(snapshot: &GitHubSnapshot, look: &ActivityLook<'_>) -> RowList {
    let locale = look.locale;
    RowList {
        title: locale.pick("Última ejecución", "Latest run").to_owned(),
        rows: snapshot
            .actions
            .latest_run
            .iter()
            .map(|run| run_row(run, look))
            .collect(),
        empty: none_in_recent_repositories(locale),
        more: None,
    }
}

pub(crate) fn run_row(run: &WorkflowRun, look: &ActivityLook<'_>) -> Row {
    Row {
        title: run.workflow.clone(),
        meta: run_meta(run, &run.repository, look),
        dot: conclusion_color(run.conclusion, look.palette),
        url: run.url.clone(),
        fix: None,
    }
}

/// The button takes the room of the owner.
pub(crate) fn failed_run_row(run: &WorkflowRun, part: FailedPart, look: &ActivityLook<'_>) -> Row {
    let row = run_row(run, look);
    if !look.offers_fixes {
        return row;
    }
    let failure = Failure {
        part,
        repository: run.repository.clone(),
        url: run.url.clone(),
    };
    Row {
        meta: run_meta(run, failure.project(), look),
        fix: Some(failure),
        ..row
    }
}

fn run_meta(run: &WorkflowRun, repository: &str, look: &ActivityLook<'_>) -> String {
    let ActivityLook { now, locale, .. } = *look;
    let when = format::ago(
        now.elapsed_since(Timestamp::from_unix_seconds(run.updated_at)),
        locale,
    );
    let outcome = match run.conclusion {
        RunConclusion::Success => locale.pick("correcta", "passed"),
        RunConclusion::Failure => locale.pick("falló", "failed"),
        RunConclusion::Cancelled => locale.pick("cancelada", "canceled"),
        RunConclusion::Skipped => locale.pick("omitida", "skipped"),
        RunConclusion::InProgress => locale.pick("en curso", "in progress"),
        RunConclusion::Other => locale.pick("terminada", "finished"),
    };
    let failed_job = run
        .failed_job
        .as_ref()
        .filter(|_| run.conclusion == RunConclusion::Failure);
    let job = failed_job.map_or_else(String::new, |job| {
        format!(" {} {job}", locale.pick("en", "in"))
    });
    format!("{repository} · {outcome}{job} {when}")
}

pub(crate) fn conclusion_color(conclusion: RunConclusion, palette: &Palette) -> Color {
    match conclusion {
        RunConclusion::Success => palette.mint,
        RunConclusion::Failure => palette.red,
        RunConclusion::InProgress => palette.amber,
        RunConclusion::Cancelled | RunConclusion::Skipped | RunConclusion::Other => {
            palette.ink(NO_CHECKS_ALPHA)
        }
    }
}

pub(crate) fn check_color(checks: CheckState, palette: &Palette) -> Color {
    match checks {
        CheckState::Success => palette.mint,
        CheckState::Failure => palette.red,
        CheckState::Pending => palette.amber,
        CheckState::NoChecks => palette.ink(NO_CHECKS_ALPHA),
    }
}

const fn check_text(checks: CheckState, locale: Locale) -> Option<&'static str> {
    match checks {
        CheckState::Failure => Some(locale.pick("checks fallidos", "checks failed")),
        CheckState::Pending => Some(locale.pick("checks en curso", "checks running")),
        CheckState::Success | CheckState::NoChecks => None,
    }
}

fn has_failed_checks(snapshot: &GitHubSnapshot) -> bool {
    snapshot
        .default_branches
        .iter()
        .any(|branch| branch.checks == CheckState::Failure)
}

fn attention_dot(snapshot: &GitHubSnapshot, palette: &Palette) -> Option<Color> {
    if has_failed_checks(snapshot) {
        Some(palette.red)
    } else if snapshot.review_requests.total > 0 {
        Some(palette.amber)
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use refined_windows_core::scene::Shape;
    use refined_windows_sources::github::{
        ActionsSummary, CalendarDate, ContributionCalendar, MonthCommits,
    };

    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;

    const NOW: i64 = 1_900_000_000;

    pub(crate) fn now() -> Timestamp {
        Timestamp::from_unix_seconds(NOW)
    }

    pub(crate) fn limits(used: f64, resets_in: i64, read_ago: i64) -> Reading<UsageLimits> {
        let window = UsageWindow {
            used: Percent::new(used).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(NOW + resets_in)),
        };
        Reading::new(
            UsageLimits {
                short: Some(window),
                weekly: None,
            },
            Timestamp::from_unix_seconds(NOW - read_ago),
        )
    }

    pub(crate) fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn panel(view: &AccountView, locale: Locale) -> Vec<String> {
        let local = to_local(now()).expect("local time");
        texts(
            &view
                .limits_panel(now(), local, &Palette::dark(), &FixedWidthText, locale)
                .expect("panel"),
        )
    }

    #[test]
    fn nothing_known_shows_no_limits() {
        let view = AccountView::default();
        assert_eq!(
            view.limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH),
            None
        );
        let local = to_local(now()).expect("local time");
        assert_eq!(
            view.limits_panel(now(), local, &Palette::dark(), &FixedWidthText, SPANISH),
            None
        );
    }

    #[test]
    fn the_pill_names_both_services_for_screen_readers() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(93.6, 600, 30)));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert_eq!(
            pill.name,
            "Límites de uso: Codex 94 por ciento, Claude sin datos"
        );
    }

    #[test]
    fn every_text_of_the_usage_panels_has_an_english_version() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(93.6, 600, 30)));
        view.apply(Update::CodexPlan(Some("Plus".to_owned())));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, ENGLISH)
            .expect("pill");
        assert_eq!(pill.name, "Usage limits: Codex 94 percent, Claude no data");
        let shown = panel(&view, ENGLISH);
        for text in [
            "Usage limits",
            "Plus plan",
            "5-hour window",
            "No data yet",
            "They come from Claude Code or the Claude app",
        ] {
            assert!(shown.contains(&text.to_owned()), "{text}: {shown:?}");
        }
    }

    #[test]
    fn an_expired_window_shows_zero_pending_confirmation() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(94.0, -60, 30)));
        let shown = panel(&view, SPANISH);
        assert!(shown.contains(&"0%".to_owned()));
        assert!(shown.contains(&"Reiniciada, pendiente de confirmar".to_owned()));
    }

    #[test]
    fn a_window_without_a_reset_time_is_not_replaced_by_the_weekly_one() {
        let mut reading = limits(0.0, 600, 30);
        reading.value.weekly = reading.value.short.map(|window| UsageWindow {
            used: Percent::new(60.0).expect("finite"),
            ..window
        });
        reading.value.short = reading.value.short.map(|window| UsageWindow {
            resets_at: None,
            ..window
        });
        let mut view = AccountView::default();
        view.apply(Update::Claude(reading));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert_eq!(
            pill.name,
            "Límites de uso: Codex sin datos, Claude 0 por ciento"
        );
        assert!(panel(&view, SPANISH).contains(&"Sin uso todavía".to_owned()));
    }

    #[test]
    fn only_a_window_of_seven_days_is_called_a_week() {
        let window = |minutes| UsageWindow {
            used: Percent::ZERO,
            length: Duration::from_mins(minutes),
            resets_at: None,
        };
        assert_eq!(long_label(&window(10_080), SPANISH), "Semana");
        assert_eq!(long_label(&window(10_079), SPANISH), "Semana");
        assert_eq!(long_label(&window(43_200), SPANISH), "Ventana larga");
    }

    #[test]
    fn the_codex_plan_appears_next_to_its_name() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        view.apply(Update::CodexPlan(Some("Plus".to_owned())));
        assert!(panel(&view, SPANISH).contains(&"plan Plus".to_owned()));
    }

    #[test]
    fn old_data_is_flagged_in_the_pill_and_the_panel() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(40.0, 6000, 3 * 60 * 60)));
        let pill = view
            .limits_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH)
            .expect("pill");
        assert!(pill.name.contains("dato desactualizado"));
        assert!(
            panel(&view, SPANISH)
                .iter()
                .any(|text| text.starts_with("Sin datos nuevos desde"))
        );
    }

    fn week(dates: &[(i64, u8, u8)]) -> ContributionWeek {
        ContributionWeek {
            days: dates
                .iter()
                .map(
                    |&(year, month, day)| refined_windows_sources::github::ContributionDay {
                        date: CalendarDate::new(year, month, day).expect("valid date"),
                        count: u32::from(day),
                    },
                )
                .collect(),
        }
    }

    #[test]
    fn days_land_on_their_weekday_row_with_sunday_first() {
        let partial = week(&[(2026, 12, 23), (2026, 12, 24), (2026, 12, 25)]);
        assert_eq!(
            week_slots(&partial),
            [None, None, None, Some(23), Some(24), Some(25), None]
        );
    }

    #[test]
    fn a_month_starting_too_close_to_the_first_label_replaces_it() {
        let weeks = [
            week(&[(2026, 11, 22)]),
            week(&[(2026, 11, 29)]),
            week(&[(2026, 12, 6)]),
            week(&[(2026, 12, 13)]),
            week(&[(2026, 12, 20)]),
            week(&[(2026, 12, 27)]),
            week(&[(2027, 1, 3)]),
        ];
        assert_eq!(
            month_starts(&weeks, SPANISH),
            vec![
                MonthStart {
                    week: 2,
                    label: "dic"
                },
                MonthStart {
                    week: 6,
                    label: "ene"
                },
            ]
        );
    }

    #[test]
    fn claude_without_data_explains_where_it_comes_from() {
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(40.0, 600, 30)));
        assert!(
            panel(&view, SPANISH)
                .contains(&"Llegan desde Claude Code o la app de Claude".to_owned())
        );
    }

    #[test]
    fn a_failure_is_explained_only_while_the_data_is_old_or_missing() {
        let signed_out = "Inicia sesión en Codex con codex login".to_owned();
        let mut view = AccountView::default();
        view.apply(Update::Codex(limits(40.0, 6000, 30)));
        view.apply(Update::Failed(Source::Codex, Cause::NotSignedIn));
        view.apply(Update::Failed(Source::Claude, Cause::NotInstalled));
        let shown = panel(&view, SPANISH);
        assert!(!shown.contains(&signed_out));
        assert!(shown.contains(&"No se ha encontrado Claude Code".to_owned()));

        view.apply(Update::Codex(limits(40.0, 6000, 3 * 60 * 60)));
        view.apply(Update::Failed(Source::Codex, Cause::NotSignedIn));
        assert!(panel(&view, SPANISH).contains(&signed_out));
    }

    const LAST_MINUTE_OF_2026_UTC: i64 = 1_798_761_540;

    pub(crate) fn github(read_at: i64, warnings: &[&str]) -> Reading<GitHubSnapshot> {
        Reading::new(snapshot(warnings), Timestamp::from_unix_seconds(read_at))
    }

    pub(crate) fn snapshot(warnings: &[&str]) -> GitHubSnapshot {
        let nothing = PullRequestList {
            total: 0,
            items: Vec::new(),
        };
        GitHubSnapshot {
            login: "ana-sample".to_owned(),
            calendar: ContributionCalendar {
                total: 0,
                weeks: Vec::new(),
            },
            month_commits: MonthCommits {
                total: 7,
                top_repositories: Vec::new(),
            },
            authored_pull_requests: nothing.clone(),
            review_requests: nothing,
            default_branches: Vec::new(),
            actions: ActionsSummary::default(),
            warnings: warnings.iter().map(|&text| text.to_owned()).collect(),
        }
    }

    fn github_texts(view: &AccountView, at: i64) -> (Vec<String>, Vec<String>) {
        let now = Timestamp::from_unix_seconds(at);
        let local = to_local(now).expect("local time");
        let palette = Palette::dark();
        let pill = view
            .github_pill(now, &palette, &FixedWidthText, SPANISH)
            .expect("pill");
        let panel = view
            .github_panel(&ActivityLook {
                now,
                local,
                palette: &palette,
                metrics: &FixedWidthText,
                locale: SPANISH,
                offers_fixes: false,
            })
            .expect("panel");
        (texts(&pill.scene), texts(&panel))
    }

    #[test]
    fn commits_keep_the_month_they_were_read_in() {
        let mut view = AccountView::default();
        view.apply(Update::GitHub(github(LAST_MINUTE_OF_2026_UTC, &[])));
        let two_days_later = LAST_MINUTE_OF_2026_UTC + 2 * SECONDS_PER_DAY;
        let (pill, panel) = github_texts(&view, two_days_later);
        assert!(pill.contains(&"commits en dic.".to_owned()));
        assert!(panel.contains(&"commits en diciembre".to_owned()));
        assert!(panel.contains(&"Repos con más commits en diciembre".to_owned()));
    }

    #[test]
    fn a_partial_github_answer_is_flagged() {
        let mut view = AccountView::default();
        view.apply(Update::GitHub(github(NOW, &["protected by SAML"])));
        let (_, panel) = github_texts(&view, NOW);
        assert!(
            panel
                .iter()
                .any(|text| text.starts_with("ana-sample · datos incompletos · "))
        );
    }

    #[test]
    fn github_says_why_it_failed() {
        let mut view = AccountView::default();
        view.apply(Update::GitHub(github(NOW, &[])));
        view.apply(Update::Failed(Source::GitHub, Cause::RateLimited));
        let (pill, panel) = github_texts(&view, NOW + 7_200);
        assert!(pill.contains(&"dato de hace 2 h".to_owned()));
        assert!(panel.contains(
            &"ana-sample · límite de consultas a GitHub alcanzado, dato de hace 2 h".to_owned()
        ));
        view.apply(Update::Failed(Source::GitHub, Cause::Offline));
        let (pill, _) = github_texts(&view, NOW + 7_200);
        assert!(pill.contains(&"sin conexión, dato de hace 2 h".to_owned()));
    }

    #[test]
    fn signing_out_of_github_takes_its_data_away() {
        let mut view = AccountView::default();
        view.apply(Update::GitHub(github(NOW, &[])));
        view.apply(Update::Failed(Source::GitHub, Cause::NotSignedIn));
        let pill = view.github_pill(now(), &Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(pill, None);
        assert_eq!(
            view.missing_data(GITHUB_PILL, SPANISH),
            ["Sin datos: inicia sesión con gh auth login"]
        );
    }

    #[test]
    fn the_failed_actions_title_says_how_many_are_hidden() {
        let mut snapshot = github(NOW, &[]).value;
        let run = WorkflowRun {
            workflow: "Checks".to_owned(),
            repository: "ana-sample/lantern".to_owned(),
            conclusion: RunConclusion::Failure,
            updated_at: NOW,
            url: "https://github.com/ana-sample/lantern/actions/runs/1".to_owned(),
            failed_job: Some("test".to_owned()),
        };
        let list = |snapshot: &GitHubSnapshot| {
            failure_list(
                snapshot,
                &ActivityLook {
                    now: now(),
                    local: to_local(now()).expect("local time"),
                    palette: &Palette::default(),
                    metrics: &FixedWidthText,
                    locale: SPANISH,
                    offers_fixes: true,
                },
            )
        };
        snapshot.actions.failed_runs = vec![run.clone(); MAX_ROWS];
        let shown = list(&snapshot);
        assert_eq!(shown.title, "GitHub Actions fallidas");
        assert_eq!(
            shown.rows[0].meta,
            "lantern · falló en test hace menos de 1 min"
        );
        let fix = shown.rows[0].fix.as_ref().expect("Claude can fix it");
        assert_eq!(fix.repository, "ana-sample/lantern");
        snapshot.actions.failed_runs.push(run);
        assert_eq!(list(&snapshot).title, "GitHub Actions fallidas: 4 de 5");
    }

    #[test]
    fn a_pull_request_says_when_its_checks_failed_or_are_running() {
        let now = Timestamp::from_unix_seconds(1_900_000_000);
        let pull = |updated_at| PullRequest {
            title: "Add a sample".to_owned(),
            repository: "ana-sample/demo".to_owned(),
            number: 7,
            url: "https://github.com/ana-sample/demo/pull/7".to_owned(),
            checks: CheckState::NoChecks,
            updated_at,
        };
        let meta = |checks| {
            pull_request_meta(
                &GITHUB,
                &pull(Some(1_899_996_400)),
                check_text(checks, SPANISH),
                now,
                SPANISH,
            )
        };
        assert_eq!(
            meta(CheckState::Failure),
            "ana-sample/demo #7 · checks fallidos · hace 1 h"
        );
        assert_eq!(
            meta(CheckState::Pending),
            "ana-sample/demo #7 · checks en curso · hace 1 h"
        );
        assert_eq!(meta(CheckState::Success), "ana-sample/demo #7 · hace 1 h");
        assert_eq!(
            pull_request_meta(&GITHUB, &pull(None), None, now, SPANISH),
            "ana-sample/demo #7"
        );
    }
}
