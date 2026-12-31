use refined_windows_core::claude_tasks::FailedPart;
use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scene::{Color, Scene, TextMetrics};
use refined_windows_core::time::Timestamp;
use refined_windows_shell::PillView;
use refined_windows_sources::github::{CheckState, WorkflowRun};
use refined_windows_sources::gitlab::GitLabSnapshot;

use crate::account_view::{
    Site, check_color, failed_run_row, last_weeks, month_of, month_starts, pull_request_list,
    run_row, spoken_marks, tile, week_slots,
};
use crate::activity_panel::{
    ActivityLook, ActivityPanel, MAX_ROWS, RepositoryBar, Row, RowList, Tile, activity_panel,
};
use crate::failure::Cause;
use crate::format;
use crate::language::Locale;
use crate::local_time::to_local;
use crate::pill_scenes::{ActivityIcon, ActivityPill, activity_pill};
use crate::theme::Palette;

const GITLAB: Site = Site {
    name: "GitLab",
    number_mark: '!',
};

pub(crate) fn pill(
    reading: &Reading<GitLabSnapshot>,
    failure: Option<Cause>,
    now: Timestamp,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> PillView {
    let snapshot = &reading.value;
    let stale = reading.freshness(Source::GitLab, now) == Freshness::Stale;
    let is_failing = stale && failure.is_some();
    let month = month_of(reading);
    let contributions = snapshot.month.contributions;
    let pill = ActivityPill {
        icon: ActivityIcon::MergeRequest,
        weeks: if is_failing {
            Vec::new()
        } else {
            last_weeks(&snapshot.calendar.weeks)
        },
        count: contributions.to_string(),
        caption: if is_failing {
            format::data_age(reading.age(now), locale)
        } else {
            format::contributions_this_month_short(month, locale)
        },
        dot: attention_dot(snapshot, palette),
        dimmed: stale,
    };
    PillView {
        scene: activity_pill(&pill, palette, metrics),
        name: format!(
            "{}: {contributions} {}{}",
            title(locale),
            format::contributions_this_month(contributions, month, locale),
            spoken_marks(
                snapshot
                    .has_failing_merge_request()
                    .then(|| locale.pick("hay pipelines fallidas", "some pipelines failed")),
                snapshot.review_requests.total,
                stale.then(|| reading.age(now)),
                locale
            )
        ),
    }
}

pub(crate) fn panel(
    reading: &Reading<GitLabSnapshot>,
    failure: Option<Cause>,
    look: &ActivityLook<'_>,
) -> Option<Scene> {
    let ActivityLook {
        now,
        local,
        palette,
        metrics,
        locale,
        ..
    } = *look;
    let snapshot = &reading.value;
    let stale = reading.freshness(Source::GitLab, now) == Freshness::Stale;
    let read = format::last_read(
        local,
        to_local(reading.read_at)?,
        reading.age(now),
        failure.map(|cause| cause.text(Source::GitLab, locale)),
        locale,
    );
    let scope = if snapshot.is_partial {
        locale.pick(" · datos incompletos", " · incomplete data")
    } else {
        ""
    };
    let month = month_of(reading);
    let panel = ActivityPanel {
        title: title(locale),
        status: format!("{}{scope} · {read}", snapshot.username),
        status_warning: stale || snapshot.is_partial,
        tiles: tiles(snapshot, month, locale),
        weeks: snapshot.calendar.weeks.iter().map(week_slots).collect(),
        months: month_starts(&snapshot.calendar.weeks, locale),
        left_lists: vec![
            pull_request_list(
                &GITLAB,
                locale.pick("Pendientes de tu revisión", "Waiting for your review"),
                &snapshot.review_requests,
                &merge_requests_url(snapshot, "reviewer_username"),
                now,
                |_| (palette.amber, None),
                locale,
            ),
            pull_request_list(
                &GITLAB,
                locale.pick("Tus MRs abiertas", "Your open MRs"),
                &snapshot.authored_merge_requests,
                &merge_requests_url(snapshot, "author_username"),
                now,
                |request| {
                    (
                        check_color(request.checks, palette),
                        pipeline_text(request.checks, locale),
                    )
                },
                locale,
            ),
        ],
        right_lists: pipeline_lists(snapshot, look),
        repositories_title: format::most_active_projects(month, locale),
        no_repositories: format::no_contributions(month, locale),
        repositories: snapshot
            .month
            .top_projects
            .iter()
            .map(|project| RepositoryBar {
                name: project.project.clone(),
                count: project.contributions,
                url: project.url.clone(),
            })
            .collect(),
    };
    Some(activity_panel(&panel, palette, metrics, locale))
}

const fn title(locale: Locale) -> &'static str {
    locale.pick("Actividad en GitLab", "GitLab activity")
}

fn tiles(snapshot: &GitLabSnapshot, month: u8, locale: Locale) -> Vec<Tile> {
    let profile = format!("{}/{}", snapshot.site_url, snapshot.username);
    let reviews = snapshot.review_requests.total;
    let authored = snapshot.authored_merge_requests.total;
    vec![
        tile(
            snapshot.calendar.total,
            if snapshot.is_whole_year {
                format::contributions_in_a_year(snapshot.calendar.total, locale).to_owned()
            } else {
                format::contributions_since(snapshot.calendar.total, snapshot.calendar_from, locale)
            },
            &profile,
            false,
        ),
        tile(
            snapshot.month.contributions,
            format::contributions_in_tile(snapshot.month.contributions, month, locale),
            &profile,
            false,
        ),
        tile(
            authored,
            format::open_merge_requests(authored, locale),
            &merge_requests_url(snapshot, "author_username"),
            false,
        ),
        tile(
            reviews,
            format::pending_reviews(reviews, locale),
            &merge_requests_url(snapshot, "reviewer_username"),
            reviews > 0,
        ),
    ]
}

fn merge_requests_url(snapshot: &GitLabSnapshot, role: &str) -> String {
    format!(
        "{}/dashboard/merge_requests?{role}={}&state=opened",
        snapshot.site_url, snapshot.username
    )
}

fn pipeline_lists(snapshot: &GitLabSnapshot, look: &ActivityLook<'_>) -> Vec<RowList> {
    let locale = look.locale;
    let unread = locale.pick(
        "GitLab no ha dejado leerlas todas",
        "GitLab did not give all of them",
    );
    vec![
        pipeline_list(
            locale.pick("Pipelines fallidas", "Failed pipelines"),
            &snapshot.pipelines.failed_runs,
            if snapshot.is_partial {
                unread
            } else {
                locale.pick("Ninguna de tus ramas falla", "None of your branches fail")
            },
            |run| {
                let branch = run.workflow.clone();
                failed_run_row(run, FailedPart::Pipeline { branch }, look)
            },
            locale,
        ),
        pipeline_list(
            locale.pick("Última pipeline", "Latest pipeline"),
            snapshot
                .pipelines
                .latest_run
                .as_deref()
                .map_or(&[], std::slice::from_ref),
            if snapshot.is_partial {
                unread
            } else {
                locale.pick(
                    "Ninguna tuya en los últimos 7 días",
                    "None of yours in the last 7 days",
                )
            },
            |run| run_row(run, look),
            locale,
        ),
    ]
}

fn pipeline_list(
    title: &'static str,
    runs: &[WorkflowRun],
    empty: &'static str,
    row: impl Fn(&WorkflowRun) -> Row,
    locale: Locale,
) -> RowList {
    let shown = runs.len().min(MAX_ROWS);
    RowList {
        title: if runs.len() > shown {
            format!(
                "{title}: {shown} {} {}",
                locale.pick("de", "of"),
                runs.len()
            )
        } else {
            title.to_owned()
        },
        rows: runs.iter().take(shown).map(row).collect(),
        empty,
        more: None,
    }
}

const fn pipeline_text(checks: CheckState, locale: Locale) -> Option<&'static str> {
    match checks {
        CheckState::Failure => Some(locale.pick("pipeline fallida", "pipeline failed")),
        CheckState::Pending => Some(locale.pick("pipeline en curso", "pipeline running")),
        CheckState::Success | CheckState::NoChecks => None,
    }
}

fn attention_dot(snapshot: &GitLabSnapshot, palette: &Palette) -> Option<Color> {
    if snapshot.has_failing_merge_request() {
        Some(palette.red)
    } else if snapshot.review_requests.total > 0 {
        Some(palette.amber)
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use refined_windows_core::scene::{Action, Shape};
    use refined_windows_sources::github::{
        ActionsSummary, CalendarDate, ContributionCalendar, ContributionDay, ContributionWeek,
        PullRequest, PullRequestList, RunConclusion,
    };
    use refined_windows_sources::gitlab::{MonthActivity, ProjectActivity};

    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;

    const NOW: i64 = 1_798_200_000;
    const SITE: &str = "https://gitlab.example.com";

    fn request(title: &str, number: u32, checks: CheckState) -> PullRequest {
        PullRequest {
            title: title.to_owned(),
            repository: "lantern/app".to_owned(),
            number,
            url: format!("{SITE}/lantern/app/-/merge_requests/{number}"),
            checks,
            updated_at: Some(NOW - 3_600),
        }
    }

    fn list(items: Vec<PullRequest>) -> PullRequestList {
        PullRequestList {
            total: u32::try_from(items.len()).expect("few items"),
            items,
        }
    }

    fn run(branch: &str, conclusion: RunConclusion) -> WorkflowRun {
        WorkflowRun {
            workflow: branch.to_owned(),
            repository: "lantern/app".to_owned(),
            url: format!("{SITE}/lantern/app/-/pipelines/9"),
            conclusion,
            updated_at: NOW - 7_200,
            failed_job: None,
        }
    }

    pub(crate) fn gitlab() -> Reading<GitLabSnapshot> {
        let day = CalendarDate::new(2026, 12, 25).expect("valid date");
        let snapshot = GitLabSnapshot {
            username: "ana.sample".to_owned(),
            site_url: SITE.to_owned(),
            calendar: ContributionCalendar {
                total: 410,
                weeks: vec![ContributionWeek {
                    days: vec![ContributionDay {
                        date: day,
                        count: 6,
                    }],
                }],
            },
            calendar_from: day.days_before(364),
            is_whole_year: true,
            month: MonthActivity {
                contributions: 38,
                top_projects: vec![ProjectActivity {
                    project: "lantern/app".to_owned(),
                    url: format!("{SITE}/lantern/app"),
                    contributions: 30,
                }],
            },
            authored_merge_requests: list(vec![request(
                "Add dark theme toggle",
                42,
                CheckState::Failure,
            )]),
            review_requests: list(vec![request(
                "Split the billing module",
                51,
                CheckState::Success,
            )]),
            pipelines: ActionsSummary {
                failed_runs: vec![run("!42", RunConclusion::Failure)],
                latest_run: Some(Box::new(run("main", RunConclusion::Success))),
            },
            is_partial: false,
        };
        Reading::new(snapshot, Timestamp::from_unix_seconds(NOW))
    }

    fn draw(
        reading: &Reading<GitLabSnapshot>,
        failure: Option<Cause>,
        after: i64,
        locale: Locale,
    ) -> (PillView, Scene) {
        let now = Timestamp::from_unix_seconds(NOW + after);
        let local = to_local(now).expect("local time");
        let palette = Palette::dark();
        (
            pill(reading, failure, now, &palette, &FixedWidthText, locale),
            panel(
                reading,
                failure,
                &ActivityLook {
                    now,
                    local,
                    palette: &palette,
                    metrics: &FixedWidthText,
                    locale,
                    offers_fixes: true,
                },
            )
            .expect("panel"),
        )
    }

    fn texts(scene: &Scene) -> Vec<&str> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_pill_and_the_panel_say_what_happened_this_month() {
        let (pill, panel) = draw(&gitlab(), None, 0, SPANISH);
        assert_eq!(
            pill.name,
            "Actividad en GitLab: 38 contribuciones en diciembre, hay pipelines fallidas, 1 pendiente de tu revisión"
        );
        assert_eq!(texts(&pill.scene), ["38", "contrib. en dic."]);
        let shown = texts(&panel);
        for text in [
            "Actividad en GitLab",
            "MR tuya abierta",
            "lantern/app !42 · pipeline fallida · hace 1 h",
            "Pipelines fallidas",
            "app · falló hace 2 h",
            "Última pipeline",
            "Proyectos con más actividad en diciembre",
        ] {
            assert!(shown.contains(&text), "{text}: {shown:?}");
        }
    }

    #[test]
    fn every_text_has_an_english_version() {
        let (pill, panel) = draw(&gitlab(), None, 0, ENGLISH);
        assert_eq!(
            pill.name,
            "GitLab activity: 38 contributions in December, some pipelines failed, 1 waiting for your review"
        );
        let shown = texts(&panel);
        for text in [
            "contributions in a year",
            "open MR of yours",
            "lantern/app !42 · pipeline failed · 1 h ago",
            "Projects with the most activity in December",
        ] {
            assert!(shown.contains(&text), "{text}: {shown:?}");
        }
    }

    #[test]
    fn everything_opens_in_the_site_of_the_account() {
        let (_, panel) = draw(&gitlab(), None, 0, SPANISH);
        let urls: Vec<&str> = panel
            .hits
            .iter()
            .filter_map(|hit| match &hit.action {
                Action::OpenUrl(url) => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(urls.len(), 9);
        assert!(urls.iter().all(|url| url.starts_with(SITE)), "{urls:?}");
    }

    #[test]
    fn each_empty_list_of_pipelines_says_what_it_means() {
        let mut reading = gitlab();
        reading.value.pipelines = ActionsSummary::default();
        let (_, panel) = draw(&reading, None, 0, SPANISH);
        for text in [
            "Ninguna de tus ramas falla",
            "Ninguna tuya en los últimos 7 días",
        ] {
            assert!(texts(&panel).contains(&text), "{text}");
        }
        reading.value.is_partial = true;
        let (_, panel) = draw(&reading, None, 0, SPANISH);
        assert!(texts(&panel).contains(&"GitLab no ha dejado leerlas todas"));
        assert!(!texts(&panel).contains(&"Ninguna de tus ramas falla"));
    }

    #[test]
    fn a_shorter_history_says_since_when() {
        let mut reading = gitlab();
        reading.value.is_whole_year = false;
        reading.value.calendar_from = CalendarDate::new(2026, 3, 9).expect("valid date");
        let (_, panel) = draw(&reading, None, 0, SPANISH);
        assert!(texts(&panel).contains(&"contribs. desde el 9 mar"));
        let (_, panel) = draw(&reading, None, 0, ENGLISH);
        assert!(texts(&panel).contains(&"contributions since Mar 9"));
    }

    #[test]
    fn old_data_says_why_there_is_nothing_newer() {
        let (pill, panel) = draw(&gitlab(), Some(Cause::Unreachable), 7_200, SPANISH);
        assert!(texts(&pill.scene).contains(&"dato de hace 2 h"));
        assert!(
            texts(&panel)
                .contains(&"ana.sample · no se ha podido conectar con GitLab, dato de hace 2 h")
        );
    }

    #[test]
    fn the_dot_warns_of_a_failed_pipeline_before_a_review() {
        let palette = Palette::dark();
        let mut snapshot = gitlab().value;
        assert_eq!(attention_dot(&snapshot, &palette), Some(palette.red));
        snapshot.authored_merge_requests = list(Vec::new());
        assert_eq!(attention_dot(&snapshot, &palette), Some(palette.amber));
        snapshot.review_requests = list(Vec::new());
        assert_eq!(attention_dot(&snapshot, &palette), None);
    }
}
