use std::collections::{HashMap, HashSet};

use refined_windows_core::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use super::error::GitLabError;
use crate::github::{
    ActionsSummary, CalendarDate, CheckState, ContributionDay, PullRequest, PullRequestList,
    RunConclusion, WorkflowRun, parse_iso_date_time_utc,
};

const FAILED_PIPELINE_LIMIT: usize = 20;
const NOT_CONTRIBUTIONS: [&str; 4] = ["joined", "left", "expired", "destroyed"];
const MERGE_REQUEST_REF: &str = "refs/merge-requests/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Event {
    id: Option<u64>,
    pub(super) at: Timestamp,
    pub(super) project: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Project {
    pub(super) path: String,
    pub(super) url: String,
}

#[derive(Debug)]
pub(super) struct Work {
    pub(super) username: String,
    pub(super) site_url: String,
    pub(super) authored: PullRequestList,
    pub(super) reviews: PullRequestList,
    pub(super) projects: HashMap<u64, Project>,
    pub(super) pipelines: ActionsSummary,
    pub(super) has_errors: bool,
}

/// An empty page has no events; one that is not empty may still hold none that count.
pub(super) struct EventPage {
    pub(super) is_empty: bool,
    pub(super) events: Vec<Event>,
}

pub(super) enum CalendarAnswer {
    Days(Vec<ContributionDay>),
    NotOffered,
    /// An error of the moment, such as a site that is too busy.
    Failed,
}

/// A page asked for after something new has happened starts with the last one of the page before.
pub(super) fn without_repeated(events: &mut Vec<Event>) {
    let mut seen = HashSet::new();
    events.retain(|event| event.id.is_none_or(|id| seen.insert(id)));
}

pub(super) fn events(body: &[u8]) -> Result<EventPage, GitLabError> {
    let raw: Vec<RawEvent> = parsed(body)?;
    Ok(EventPage {
        is_empty: raw.is_empty(),
        events: raw
            .iter()
            .filter(|event| !NOT_CONTRIBUTIONS.contains(&event.action_name.as_str()))
            .filter_map(|event| {
                Some(Event {
                    id: event.id,
                    at: date_time(&event.created_at)?,
                    project: event.project_id,
                })
            })
            .collect(),
    })
}

pub(super) fn calendar(body: &[u8]) -> Result<CalendarAnswer, GitLabError> {
    let answer: Answer<CalendarData> = parsed(body)?;
    if answer.data.is_none() && answer.errors.is_empty() {
        return Err(GitLabError::Malformed);
    }
    let without_days =
        if answer.errors.iter().any(is_about_the_calendar) || answer.errors.is_empty() {
            CalendarAnswer::NotOffered
        } else {
            CalendarAnswer::Failed
        };
    let days = answer
        .data
        .and_then(|data| data.current_user?.contribution_calendar)
        .map(|calendar| calendar.days);
    Ok(days.map_or(without_days, |days| {
        CalendarAnswer::Days(
            days.iter()
                .filter_map(|day| {
                    Some(ContributionDay {
                        date: CalendarDate::parse_iso(&day.date)?,
                        count: day.count,
                    })
                })
                .collect(),
        )
    }))
}

/// A GitLab without the calendar says that it does not know its field.
fn is_about_the_calendar(error: &Value) -> bool {
    error["message"]
        .as_str()
        .is_some_and(|message| message.contains("contributionCalendar"))
}

/// Without data the query itself was refused, as an old GitLab does with a field it lacks.
pub(super) fn work(body: &[u8]) -> Result<Work, GitLabError> {
    let answer: Answer<WorkData> = parsed(body)?;
    let has_errors = !answer.errors.is_empty();
    let data = answer.data.ok_or(if has_errors {
        GitLabError::Refused
    } else {
        GitLabError::Malformed
    })?;
    let user = data.current_user.ok_or(GitLabError::NotSignedIn)?;
    let site_url = user
        .web_url
        .strip_suffix(&format!("/{}", user.username))
        .unwrap_or(&user.web_url)
        .to_owned();
    let projects: Vec<RawProject> = data
        .projects
        .and_then(|projects| projects.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect();
    Ok(Work {
        pipelines: pipelines(&projects, &site_url),
        projects: projects
            .iter()
            .filter_map(|project| {
                Some((
                    project.id.rsplit('/').next()?.parse().ok()?,
                    Project {
                        path: project.full_path.clone(),
                        url: project.web_url.clone()?,
                    },
                ))
            })
            .collect(),
        authored: merge_requests(user.authored_merge_requests),
        reviews: merge_requests(user.review_requested_merge_requests),
        username: user.username,
        site_url,
        has_errors,
    })
}

fn parsed<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, GitLabError> {
    serde_json::from_slice(body).map_err(|_| GitLabError::Malformed)
}

fn merge_requests(raw: Option<RawMergeRequests>) -> PullRequestList {
    let Some(raw) = raw else {
        return PullRequestList {
            total: 0,
            items: Vec::new(),
        };
    };
    PullRequestList {
        total: raw.count,
        items: raw
            .nodes
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .filter_map(merge_request)
            .collect(),
    }
}

fn merge_request(raw: RawMergeRequest) -> Option<PullRequest> {
    Some(PullRequest {
        title: raw.title,
        repository: raw.project.full_path,
        number: raw.iid.parse().ok()?,
        url: raw.web_url?,
        checks: raw.head_pipeline.map_or(CheckState::NoChecks, |pipeline| {
            check_state(&pipeline.status)
        }),
        updated_at: date_time(&raw.updated_at).map(Timestamp::unix_seconds),
    })
}

fn pipelines(projects: &[RawProject], site_url: &str) -> ActionsSummary {
    let origin = origin(site_url);
    let mut runs: Vec<(u64, WorkflowRun)> = projects
        .iter()
        .flat_map(|project| {
            let pipelines = project.pipelines.iter();
            pipelines
                .filter_map(|pipelines| pipelines.nodes.as_ref())
                .flatten()
                .flatten()
                .filter_map(|pipeline| pipeline_run(project, pipeline, origin))
        })
        .collect();
    let latest_run = runs
        .iter()
        .max_by_key(|(_, run)| run.updated_at)
        .map(|(_, run)| Box::new(run.clone()));
    runs.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
    let mut branches = HashSet::new();
    let mut failed_runs: Vec<WorkflowRun> = runs
        .into_iter()
        .map(|(_, run)| run)
        .filter(|run| says_how_the_branch_is(run.conclusion))
        .filter(|run| branches.insert((run.repository.clone(), run.workflow.clone())))
        .filter(|run| run.conclusion == RunConclusion::Failure)
        .collect();
    failed_runs.sort_by_key(|run| std::cmp::Reverse(run.updated_at));
    failed_runs.truncate(FAILED_PIPELINE_LIMIT);
    ActionsSummary {
        failed_runs,
        latest_run,
    }
}

/// A canceled or skipped pipeline does not fix the one that failed before it.
const fn says_how_the_branch_is(conclusion: RunConclusion) -> bool {
    matches!(
        conclusion,
        RunConclusion::Success | RunConclusion::Failure | RunConclusion::InProgress
    )
}

/// The number tells which pipeline is newer. An old one can still change after a new one ends.
fn pipeline_run(
    project: &RawProject,
    pipeline: &RawPipeline,
    origin: &str,
) -> Option<(u64, WorkflowRun)> {
    let path = pipeline.path.as_deref()?;
    let number = path.rsplit('/').next()?.parse().ok()?;
    let run = WorkflowRun {
        workflow: branch_name(pipeline.git_ref.as_deref()?),
        repository: project.full_path.clone(),
        url: format!("{origin}{path}"),
        conclusion: conclusion(&pipeline.status),
        updated_at: date_time(&pipeline.updated_at)?.unix_seconds(),
        failed_job: None,
    };
    Some((number, run))
}

fn branch_name(git_ref: &str) -> String {
    git_ref
        .strip_prefix(MERGE_REQUEST_REF)
        .and_then(|rest| rest.split('/').next())
        .map_or_else(|| git_ref.to_owned(), |number| format!("!{number}"))
}

fn origin(url: &str) -> &str {
    let host = url.find("://").map_or(0, |scheme| scheme + 3);
    url[host..]
        .find('/')
        .map_or(url, |path| &url[..host + path])
}

fn check_state(status: &str) -> CheckState {
    match conclusion(status) {
        RunConclusion::Success => CheckState::Success,
        RunConclusion::Failure => CheckState::Failure,
        RunConclusion::InProgress => CheckState::Pending,
        RunConclusion::Cancelled | RunConclusion::Skipped | RunConclusion::Other => {
            CheckState::NoChecks
        }
    }
}

fn conclusion(status: &str) -> RunConclusion {
    match status {
        "SUCCESS" => RunConclusion::Success,
        "FAILED" => RunConclusion::Failure,
        "CANCELED" | "CANCELING" => RunConclusion::Cancelled,
        "SKIPPED" => RunConclusion::Skipped,
        "CREATED"
        | "WAITING_FOR_RESOURCE"
        | "PREPARING"
        | "WAITING_FOR_CALLBACK"
        | "PENDING"
        | "RUNNING"
        | "MANUAL"
        | "SCHEDULED" => RunConclusion::InProgress,
        _ => RunConclusion::Other,
    }
}

/// Each GitLab writes its dates in its own time zone, with or without fractions of a second.
fn date_time(text: &str) -> Option<Timestamp> {
    let (local, offset) = split_offset(text)?;
    let whole_seconds = local.split('.').next()?;
    let as_utc = parse_iso_date_time_utc(&format!("{whole_seconds}Z"))?;
    Some(Timestamp::from_unix_seconds(
        as_utc.unix_seconds().saturating_sub(offset),
    ))
}

fn split_offset(text: &str) -> Option<(&str, i64)> {
    if let Some(local) = text.strip_suffix('Z') {
        return Some((local, 0));
    }
    let sign_at = text
        .rfind(['+', '-'])
        .filter(|at| *at > text.find('T').unwrap_or(text.len()))?;
    let (local, offset) = text.split_at(sign_at);
    let (hours, minutes) = offset.get(1..)?.split_once(':')?;
    let seconds = hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60;
    Some((
        local,
        if offset.starts_with('-') {
            -seconds
        } else {
            seconds
        },
    ))
}

#[derive(Deserialize)]
struct RawEvent {
    id: Option<u64>,
    project_id: Option<u64>,
    #[serde(default)]
    action_name: String,
    created_at: String,
}

#[derive(Deserialize)]
struct Answer<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarData {
    current_user: Option<CalendarUser>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarUser {
    contribution_calendar: Option<RawCalendar>,
}

#[derive(Deserialize)]
struct RawCalendar {
    days: Vec<RawDay>,
}

#[derive(Deserialize)]
struct RawDay {
    date: String,
    count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkData {
    current_user: Option<RawUser>,
    projects: Option<Nodes<RawProject>>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Option<Vec<Option<T>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUser {
    username: String,
    web_url: String,
    authored_merge_requests: Option<RawMergeRequests>,
    review_requested_merge_requests: Option<RawMergeRequests>,
}

#[derive(Deserialize)]
struct RawMergeRequests {
    count: u32,
    nodes: Option<Vec<Option<RawMergeRequest>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMergeRequest {
    title: String,
    iid: String,
    web_url: Option<String>,
    updated_at: String,
    project: RawProjectPath,
    head_pipeline: Option<RawStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProjectPath {
    full_path: String,
}

#[derive(Deserialize)]
struct RawStatus {
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProject {
    id: String,
    full_path: String,
    web_url: Option<String>,
    pipelines: Option<Nodes<RawPipeline>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPipeline {
    path: Option<String>,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    status: String,
    updated_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: &[u8] = include_bytes!("../../fixtures/gitlab/work.json");
    const EVENTS: &[u8] = include_bytes!("../../fixtures/gitlab/events.json");

    #[test]
    fn dates_with_fractions_and_time_zones_are_the_same_moment() {
        let noon = Some(Timestamp::from_unix_seconds(1_798_200_000));
        for text in [
            "2026-12-25T12:00:00Z",
            "2026-12-25T12:00:00.123Z",
            "2026-12-25T13:00:00.123+01:00",
            "2026-12-25T06:30:00-05:30",
        ] {
            assert_eq!(date_time(text), noon, "{text}");
        }
        for text in ["", "2026-12-25", "2026-12-25T12:00:00", "T+"] {
            assert_eq!(date_time(text), None, "{text}");
        }
    }

    #[test]
    fn joining_a_project_is_not_a_contribution() {
        let page = events(EVENTS).expect("events");
        assert!(!page.is_empty);
        let projects: Vec<Option<u64>> = page.events.iter().map(|event| event.project).collect();
        assert_eq!(projects, [Some(7), Some(7), Some(12)]);
    }

    #[test]
    fn merge_requests_carry_their_pipeline() {
        let work = work(WORK).expect("work");
        assert_eq!(work.username, "ana.sample");
        assert_eq!(work.site_url, "https://gitlab.example.com/code");
        assert_eq!(work.authored.total, 3);
        let checks: Vec<CheckState> = work.authored.items.iter().map(|item| item.checks).collect();
        assert_eq!(
            checks,
            [
                CheckState::Failure,
                CheckState::Pending,
                CheckState::NoChecks
            ]
        );
        assert_eq!(work.authored.items[0].number, 42);
        assert_eq!(work.reviews.total, 1);
        assert!(!work.has_errors);
    }

    #[test]
    fn only_the_newest_pipeline_of_each_branch_counts() {
        let pipelines = work(WORK).expect("work").pipelines;
        let failed: Vec<&str> = pipelines
            .failed_runs
            .iter()
            .map(|run| run.workflow.as_str())
            .collect();
        assert_eq!(failed, ["!42"]);
        let latest = pipelines.latest_run.expect("latest");
        assert_eq!(latest.workflow, "main");
        assert_eq!(latest.conclusion, RunConclusion::Success);
        assert_eq!(
            latest.url,
            "https://gitlab.example.com/code/lantern/app/-/pipelines/903"
        );
    }

    fn failing(pipelines: &str) -> Vec<String> {
        let body = format!(
            r#"{{"data":{{"currentUser":{{"username":"ana","webUrl":"https://gitlab.example.com/ana"}},
            "projects":{{"nodes":[{{"id":"gid://gitlab/Project/7","fullPath":"lantern/app","webUrl":null,
            "pipelines":{{"nodes":[{pipelines}]}}}}]}}}}}}"#
        );
        let runs = work(body.as_bytes()).expect("work").pipelines.failed_runs;
        runs.into_iter().map(|run| run.url).collect()
    }

    fn pipeline(number: u32, status: &str, minute: u32) -> String {
        format!(
            r#"{{"path":"/lantern/app/-/pipelines/{number}","ref":"topic","status":"{status}","updatedAt":"2026-12-25T11:{minute}:00Z"}}"#
        )
    }

    #[test]
    fn the_newest_pipeline_counts_even_when_an_older_one_ends_later() {
        let (failed, passed) = (pipeline(12, "FAILED", 10), pipeline(11, "SUCCESS", 20));
        for order in [format!("{failed},{passed}"), format!("{passed},{failed}")] {
            assert_eq!(
                failing(&order),
                ["https://gitlab.example.com/lantern/app/-/pipelines/12"]
            );
        }
        let (passed, failed) = (pipeline(12, "SUCCESS", 10), pipeline(11, "FAILED", 20));
        assert_eq!(failing(&format!("{passed},{failed}")).len(), 0);
    }

    #[test]
    fn canceling_or_skipping_a_pipeline_does_not_hide_a_failure() {
        let failed = pipeline(11, "FAILED", 10);
        for (status, count) in [("CANCELED", 1), ("SKIPPED", 1), ("RUNNING", 0)] {
            let newest = pipeline(12, status, 20);
            assert_eq!(
                failing(&format!("{newest},{failed}")).len(),
                count,
                "{status}"
            );
        }
    }

    #[test]
    fn a_missing_field_or_a_missing_user_is_told_apart() {
        let refused = br#"{"errors":[{"message":"Field 'pipelines' doesn't accept argument"}]}"#;
        assert!(matches!(work(refused), Err(GitLabError::Refused)));
        let nobody = br#"{"data":{"currentUser":null}}"#;
        assert!(matches!(work(nobody), Err(GitLabError::NotSignedIn)));
        assert!(matches!(work(b"<html>"), Err(GitLabError::Malformed)));
    }

    #[test]
    fn an_old_gitlab_has_no_calendar() {
        let old = br#"{"errors":[{"message":"Field 'contributionCalendar' doesn't exist"}]}"#;
        assert!(matches!(calendar(old), Ok(CalendarAnswer::NotOffered)));
        let new = br#"{"data":{"currentUser":{"contributionCalendar":{"days":[{"date":"2026-12-24","count":5}]}}}}"#;
        let Ok(CalendarAnswer::Days(days)) = calendar(new) else {
            panic!("the calendar was not read");
        };
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].count, 5);
    }

    #[test]
    fn an_error_of_the_moment_does_not_mean_that_there_is_no_calendar() {
        for body in [
            r#"{"errors":[{"message":"Internal server error"}]}"#,
            r#"{"data":{"currentUser":{"contributionCalendar":null}},"errors":[{"message":"Timeout on CurrentUser"}]}"#,
        ] {
            assert!(matches!(
                calendar(body.as_bytes()),
                Ok(CalendarAnswer::Failed)
            ));
        }
    }
}
