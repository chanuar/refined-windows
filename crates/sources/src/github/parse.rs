use std::{cmp::Reverse, error::Error, fmt};

use serde::Deserialize;
use serde_json::Value;

use refined_windows_core::time::Timestamp;

use crate::unreadable::why_unreadable;

use super::date::{CalendarDate, parse_iso_date_time_utc};
use super::model::{
    ActionsSummary, BranchChecks, CheckState, ContributionCalendar, ContributionDay,
    ContributionWeek, GitHubSnapshot, MonthCommits, PullRequest, PullRequestList,
    RepositoryCommits, RunConclusion, WorkflowRun,
};

const TOP_REPOSITORY_COUNT: usize = 5;
const FAILED_RUN_LIMIT: usize = 20;
const RATE_LIMIT_ERROR_TYPES: [&str; 2] = ["RATE_LIMITED", "RATE_LIMIT"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphQlError {
    pub kind: Option<String>,
    pub message: String,
}

impl GraphQlError {
    pub fn is_rate_limit(&self) -> bool {
        self.kind
            .as_deref()
            .is_some_and(|kind| RATE_LIMIT_ERROR_TYPES.contains(&kind))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Malformed { reason: String },
    GraphQl { errors: Vec<GraphQlError> },
    MissingData,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { reason } => {
                write!(f, "GitHub sent a response that could not be read: {reason}")
            }
            Self::GraphQl { errors } => {
                f.write_str("GitHub rejected the request")?;
                if let Some(first) = errors.first() {
                    write!(f, ": {}", first.message)?;
                }
                Ok(())
            }
            Self::MissingData => f.write_str("GitHub sent a response without data"),
        }
    }
}

impl Error for ParseError {}

pub fn parse_response(body: &[u8], runs_from: Timestamp) -> Result<GitHubSnapshot, ParseError> {
    let envelope: Envelope = serde_json::from_slice(body).map_err(|error| malformed(&error))?;
    let errors: Vec<GraphQlError> = envelope
        .errors
        .into_iter()
        .map(GraphQlError::from)
        .collect();
    let data = match envelope.data {
        Some(data) if !data.is_null() => data,
        _ if errors.is_empty() => return Err(ParseError::MissingData),
        _ => return Err(ParseError::GraphQl { errors }),
    };
    match serde_json::from_value::<Data>(data) {
        Ok(data) => Ok(snapshot(data, errors, runs_from)),
        Err(_) if !errors.is_empty() => Err(ParseError::GraphQl { errors }),
        Err(error) => Err(malformed(&error)),
    }
}

pub(super) fn malformed(error: &serde_json::Error) -> ParseError {
    ParseError::Malformed {
        reason: why_unreadable(error),
    }
}

fn snapshot(data: Data, errors: Vec<GraphQlError>, runs_from: Timestamp) -> GitHubSnapshot {
    let viewer = data.viewer;
    let repositories = repositories(viewer.repositories.nodes);
    GitHubSnapshot {
        login: viewer.login,
        calendar: calendar(viewer.calendar.contribution_calendar),
        month_commits: month_commits(viewer.month),
        authored_pull_requests: pull_requests(
            viewer.pull_requests.total_count,
            viewer.pull_requests.nodes,
        ),
        review_requests: pull_requests(
            data.review_requests.issue_count,
            data.review_requests.nodes,
        ),
        actions: actions(&repositories, runs_from),
        default_branches: default_branches(repositories),
        warnings: errors.into_iter().map(|error| error.message).collect(),
    }
}

fn calendar(raw: RawCalendar) -> ContributionCalendar {
    ContributionCalendar {
        total: raw.total_contributions,
        weeks: raw
            .weeks
            .into_iter()
            .map(|week| ContributionWeek {
                days: week
                    .contribution_days
                    .into_iter()
                    .filter_map(|day| {
                        Some(ContributionDay {
                            date: CalendarDate::parse_iso(&day.date)?,
                            count: day.contribution_count,
                        })
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn month_commits(raw: RawMonth) -> MonthCommits {
    let mut top_repositories: Vec<RepositoryCommits> = raw
        .commit_contributions_by_repository
        .into_iter()
        .map(|entry| RepositoryCommits {
            repository: entry.repository.name_with_owner,
            commits: entry.contributions.total_count,
        })
        .collect();
    top_repositories.sort_by_key(|entry| Reverse(entry.commits));
    top_repositories.truncate(TOP_REPOSITORY_COUNT);
    MonthCommits {
        total: raw.total_commit_contributions,
        top_repositories,
    }
}

fn pull_requests(total: u32, nodes: Option<Vec<Value>>) -> PullRequestList {
    PullRequestList {
        total,
        items: nodes
            .into_iter()
            .flatten()
            .filter_map(|node| serde_json::from_value::<RawPullRequest>(node).ok())
            .map(PullRequest::from)
            .collect(),
    }
}

fn repositories(nodes: Option<Vec<Value>>) -> Vec<RawRepository> {
    nodes
        .into_iter()
        .flatten()
        .filter_map(|node| serde_json::from_value(node).ok())
        .collect()
}

fn default_branches(repositories: Vec<RawRepository>) -> Vec<BranchChecks> {
    repositories
        .into_iter()
        .filter_map(|repository| {
            let branch = repository.default_branch_ref?;
            Some(BranchChecks {
                repository: repository.name_with_owner,
                repository_url: repository.url,
                branch: branch.name,
                checks: check_state(
                    branch
                        .target
                        .and_then(|target| target.status_check_rollup)
                        .as_ref(),
                ),
            })
        })
        .collect()
}

fn actions(repositories: &[RawRepository], runs_from: Timestamp) -> ActionsSummary {
    let mut runs: Vec<WorkflowRun> = repositories
        .iter()
        .flat_map(default_branch_runs)
        .filter(|run| run.updated_at >= runs_from.unix_seconds())
        .collect();
    runs.sort_by_key(|run| Reverse(run.updated_at));
    ActionsSummary {
        latest_run: runs.first().cloned().map(Box::new),
        failed_runs: runs
            .into_iter()
            .filter(|run| run.conclusion == RunConclusion::Failure)
            .take(FAILED_RUN_LIMIT)
            .collect(),
    }
}

fn default_branch_runs(repository: &RawRepository) -> impl Iterator<Item = WorkflowRun> + '_ {
    repository
        .default_branch_ref
        .iter()
        .filter_map(|branch| branch.target.as_ref()?.history.as_ref())
        .flat_map(|history| history.nodes.iter().flatten().flatten())
        .filter_map(|commit| commit.check_suites.as_ref())
        .flat_map(|suites| suites.nodes.iter().flatten().flatten())
        .filter_map(|suite| workflow_run(&repository.name_with_owner, suite))
}

fn workflow_run(repository: &str, suite: &RawCheckSuite) -> Option<WorkflowRun> {
    let run = suite.workflow_run.as_ref()?;
    Some(WorkflowRun {
        workflow: run.workflow.name.clone(),
        repository: repository.to_owned(),
        url: run.url.clone(),
        conclusion: run_conclusion(suite.status.as_deref(), suite.conclusion.as_deref()),
        updated_at: parse_iso_date_time_utc(&run.updated_at)?.unix_seconds(),
        failed_job: suite
            .check_runs
            .as_ref()
            .and_then(|check_runs| check_runs.nodes.iter().flatten().flatten().next())
            .map(|check_run| check_run.name.clone()),
    })
}

fn run_conclusion(status: Option<&str>, conclusion: Option<&str>) -> RunConclusion {
    if status.is_some_and(|status| status != "COMPLETED") {
        return RunConclusion::InProgress;
    }
    match conclusion {
        Some("SUCCESS") => RunConclusion::Success,
        Some("FAILURE" | "TIMED_OUT" | "STARTUP_FAILURE") => RunConclusion::Failure,
        Some("CANCELLED") => RunConclusion::Cancelled,
        Some("SKIPPED" | "NEUTRAL") => RunConclusion::Skipped,
        _ => RunConclusion::Other,
    }
}

fn check_state(rollup: Option<&RawRollup>) -> CheckState {
    match rollup.map(|rollup| rollup.state.as_str()) {
        Some("SUCCESS") => CheckState::Success,
        Some("FAILURE" | "ERROR") => CheckState::Failure,
        Some("PENDING" | "EXPECTED") => CheckState::Pending,
        _ => CheckState::NoChecks,
    }
}

impl From<RawError> for GraphQlError {
    fn from(raw: RawError) -> Self {
        Self {
            kind: raw.kind,
            message: raw.message,
        }
    }
}

impl From<RawPullRequest> for PullRequest {
    fn from(raw: RawPullRequest) -> Self {
        let head_rollup = raw
            .commits
            .and_then(|commits| commits.nodes.into_iter().flatten().flatten().last())
            .and_then(|node| node.commit.status_check_rollup);
        Self {
            title: raw.title,
            repository: raw.repository.name_with_owner,
            number: raw.number,
            url: raw.url,
            checks: check_state(head_rollup.as_ref()),
            updated_at: raw
                .updated_at
                .as_deref()
                .and_then(parse_iso_date_time_utc)
                .map(Timestamp::unix_seconds),
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    data: Option<Value>,
    #[serde(default)]
    errors: Vec<RawError>,
}

#[derive(Deserialize)]
struct RawError {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    viewer: Viewer,
    review_requests: RawSearch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Viewer {
    login: String,
    calendar: RawCalendarCollection,
    month: RawMonth,
    pull_requests: RawPullRequestConnection,
    repositories: RawRepositoryConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCalendarCollection {
    contribution_calendar: RawCalendar,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCalendar {
    total_contributions: u32,
    weeks: Vec<RawWeek>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWeek {
    contribution_days: Vec<RawDay>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDay {
    date: String,
    contribution_count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMonth {
    total_commit_contributions: u32,
    #[serde(default)]
    commit_contributions_by_repository: Vec<RawRepositoryContributions>,
}

#[derive(Deserialize)]
struct RawRepositoryContributions {
    repository: RawRepositoryName,
    contributions: RawCount,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepositoryName {
    name_with_owner: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCount {
    total_count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequestConnection {
    total_count: u32,
    nodes: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSearch {
    issue_count: u32,
    nodes: Option<Vec<Value>>,
}

#[derive(Deserialize)]
struct RawRepositoryConnection {
    nodes: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequest {
    title: String,
    number: u32,
    url: String,
    updated_at: Option<String>,
    repository: RawRepositoryName,
    commits: Option<RawCommitConnection>,
}

#[derive(Deserialize)]
struct RawCommitConnection {
    nodes: Option<Vec<Option<RawCommitNode>>>,
}

#[derive(Deserialize)]
struct RawCommitNode {
    commit: RawCommit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCommit {
    status_check_rollup: Option<RawRollup>,
}

#[derive(Deserialize)]
struct RawRollup {
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepository {
    name_with_owner: String,
    url: String,
    default_branch_ref: Option<RawBranch>,
}

#[derive(Deserialize)]
struct RawBranch {
    name: String,
    target: Option<RawBranchTarget>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBranchTarget {
    status_check_rollup: Option<RawRollup>,
    history: Option<RawHistory>,
}

#[derive(Deserialize)]
struct RawHistory {
    nodes: Option<Vec<Option<RawHistoryCommit>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHistoryCommit {
    check_suites: Option<RawCheckSuites>,
}

#[derive(Deserialize)]
struct RawCheckSuites {
    nodes: Option<Vec<Option<RawCheckSuite>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCheckSuite {
    status: Option<String>,
    conclusion: Option<String>,
    workflow_run: Option<RawWorkflowRun>,
    check_runs: Option<RawCheckRuns>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWorkflowRun {
    url: String,
    updated_at: String,
    workflow: RawWorkflow,
}

#[derive(Deserialize)]
struct RawWorkflow {
    name: String,
}

#[derive(Deserialize)]
struct RawCheckRuns {
    nodes: Option<Vec<Option<RawCheckRun>>>,
}

#[derive(Deserialize)]
struct RawCheckRun {
    name: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FIXTURE: &str = include_str!("../../fixtures/github/response.json");
    const CHRISTMAS_2026_AT_13_02_03_UTC: i64 = 1_798_203_723;
    const SEVEN_DAYS_BEFORE: i64 = CHRISTMAS_2026_AT_13_02_03_UTC - 7 * 86_400;

    fn runs_from() -> Timestamp {
        Timestamp::from_unix_seconds(SEVEN_DAYS_BEFORE)
    }

    fn parsed() -> GitHubSnapshot {
        parse_response(FIXTURE.as_bytes(), runs_from()).unwrap()
    }

    fn parse_json(value: &Value) -> Result<GitHubSnapshot, ParseError> {
        parse_response(value.to_string().as_bytes(), runs_from())
    }

    fn fixture_json() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    #[test]
    fn reads_the_login() {
        assert_eq!(parsed().login, "ana-sample");
    }

    #[test]
    fn reads_the_calendar_weeks_days_and_total() {
        let calendar = parsed().calendar;
        assert_eq!(calendar.total, 23);
        assert_eq!(calendar.weeks.len(), 2);
        assert_eq!(calendar.weeks[0].days.len(), 3);
        assert_eq!(calendar.weeks[1].days.len(), 7);
        assert_eq!(
            calendar.weeks[0].days[0],
            ContributionDay {
                date: CalendarDate::new(2026, 3, 5).unwrap(),
                count: 2,
            }
        );
    }

    #[test]
    fn keeps_the_five_repositories_with_most_commits_in_order() {
        let month = parsed().month_commits;
        assert_eq!(month.total, 61);
        let ranking: Vec<(&str, u32)> = month
            .top_repositories
            .iter()
            .map(|entry| (entry.repository.as_str(), entry.commits))
            .collect();
        assert_eq!(
            ranking,
            [
                ("ana-sample/lantern", 21),
                ("ana-sample/tidepool", 14),
                ("northwind-labs/api", 11),
                ("ana-sample/dotfiles", 8),
                ("ana-sample/notes", 5),
            ]
        );
    }

    #[test]
    fn reads_authored_pull_requests_and_skips_null_nodes() {
        let authored = parsed().authored_pull_requests;
        assert_eq!(authored.total, 3);
        assert_eq!(authored.items.len(), 3);
        assert_eq!(
            authored.items[0],
            PullRequest {
                title: "Add dark theme toggle".to_owned(),
                repository: "ana-sample/lantern".to_owned(),
                number: 42,
                url: "https://github.com/ana-sample/lantern/pull/42".to_owned(),
                checks: CheckState::Success,
                updated_at: Some(1_798_129_200),
            }
        );
    }

    #[test]
    fn reads_when_pull_requests_were_last_updated() {
        let snapshot = parsed();
        let authored: Vec<Option<i64>> = snapshot
            .authored_pull_requests
            .items
            .iter()
            .map(|pull| pull.updated_at)
            .collect();
        assert_eq!(
            authored,
            [
                Some(1_798_129_200),
                Some(1_797_843_600),
                Some(1_796_083_199)
            ]
        );
        assert_eq!(
            snapshot.review_requests.items[0].updated_at,
            Some(1_798_188_300)
        );
    }

    #[test]
    fn an_unreadable_update_time_is_unknown() {
        let mut response = fixture_json();
        response["data"]["viewer"]["pullRequests"]["nodes"][0]["updatedAt"] = json!("yesterday");
        response["data"]["viewer"]["pullRequests"]["nodes"][2]
            .as_object_mut()
            .unwrap()
            .remove("updatedAt");
        let items = parse_json(&response).unwrap().authored_pull_requests.items;
        assert_eq!(items[0].updated_at, None);
        assert_eq!(items[1].updated_at, None);
    }

    #[test]
    fn maps_head_commit_check_states() {
        let states: Vec<CheckState> = parsed()
            .authored_pull_requests
            .items
            .iter()
            .map(|pull| pull.checks)
            .collect();
        assert_eq!(
            states,
            [
                CheckState::Success,
                CheckState::Failure,
                CheckState::NoChecks
            ]
        );
    }

    #[test]
    fn reads_review_requests_and_skips_non_pull_request_nodes() {
        let reviews = parsed().review_requests;
        assert_eq!(reviews.total, 2);
        assert_eq!(reviews.items.len(), 1);
        assert_eq!(reviews.items[0].repository, "northwind-labs/api");
        assert_eq!(reviews.items[0].checks, CheckState::Pending);
    }

    #[test]
    fn lists_default_branches_and_skips_empty_repositories() {
        let branches = parsed().default_branches;
        let summary: Vec<(&str, &str, CheckState)> = branches
            .iter()
            .map(|branch| {
                (
                    branch.repository.as_str(),
                    branch.branch.as_str(),
                    branch.checks,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("ana-sample/lantern", "main", CheckState::Failure),
                ("ana-sample/tidepool", "main", CheckState::Success),
                ("ana-sample/notes", "trunk", CheckState::NoChecks),
                ("ana-sample/dotfiles", "main", CheckState::Failure),
                ("ana-sample/sketches", "main", CheckState::NoChecks),
            ]
        );
    }

    #[test]
    fn failing_default_branches_include_errors_as_failures() {
        let snapshot = parsed();
        let failing: Vec<&str> = snapshot
            .failing_default_branches()
            .map(|branch| branch.repository.as_str())
            .collect();
        assert_eq!(failing, ["ana-sample/lantern", "ana-sample/dotfiles"]);
    }

    fn run(
        workflow: &str,
        repository: &str,
        run_id: u32,
        conclusion: RunConclusion,
        updated_at: i64,
        failed_job: Option<&str>,
    ) -> WorkflowRun {
        WorkflowRun {
            workflow: workflow.to_owned(),
            repository: repository.to_owned(),
            url: format!("https://github.com/{repository}/actions/runs/{run_id}"),
            conclusion,
            updated_at,
            failed_job: failed_job.map(str::to_owned),
        }
    }

    #[test]
    fn lists_failed_runs_of_the_last_seven_days_newest_first() {
        assert_eq!(
            parsed().actions.failed_runs,
            [
                run(
                    "CI",
                    "ana-sample/lantern",
                    9001,
                    RunConclusion::Failure,
                    1_798_103_700,
                    Some("test (windows-latest)"),
                ),
                run(
                    "Nightly lint",
                    "ana-sample/dotfiles",
                    9200,
                    RunConclusion::Failure,
                    1_797_746_700,
                    None,
                ),
            ]
        );
    }

    #[test]
    fn the_latest_run_can_still_be_in_progress() {
        assert_eq!(
            parsed().actions.latest_run.map(|latest| *latest),
            Some(run(
                "Release",
                "ana-sample/tidepool",
                9100,
                RunConclusion::InProgress,
                1_798_202_400,
                None,
            ))
        );
    }

    #[test]
    fn runs_older_than_the_window_are_left_out() {
        let everything = parse_response(FIXTURE.as_bytes(), Timestamp::from_unix_seconds(0))
            .unwrap()
            .actions;
        assert_eq!(everything.failed_runs.len(), 3);
        assert_eq!(
            everything.failed_runs[2].url,
            "https://github.com/ana-sample/lantern/actions/runs/8800"
        );
        let after_everything = parse_response(
            FIXTURE.as_bytes(),
            Timestamp::from_unix_seconds(1_798_300_000),
        )
        .unwrap()
        .actions;
        assert_eq!(after_everything, ActionsSummary::default());
    }

    #[test]
    fn repositories_without_history_have_no_runs() {
        let mut response = fixture_json();
        for repository in response["data"]["viewer"]["repositories"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if let Some(target) = repository["defaultBranchRef"]["target"].as_object_mut() {
                target.remove("history");
            }
        }
        let snapshot = parse_json(&response).unwrap();
        assert_eq!(snapshot.actions, ActionsSummary::default());
        assert_eq!(snapshot.default_branches.len(), 5);
    }

    #[test]
    fn runs_with_unreadable_times_are_skipped() {
        let mut response = fixture_json();
        response["data"]["viewer"]["repositories"]["nodes"][1]["defaultBranchRef"]["target"]["history"]
            ["nodes"][0]["checkSuites"]["nodes"][0]["workflowRun"]["updatedAt"] = json!("soon");
        let latest = parse_json(&response).unwrap().actions.latest_run.unwrap();
        assert_eq!(
            latest.url,
            "https://github.com/ana-sample/lantern/actions/runs/9001"
        );
    }

    #[test]
    fn maps_check_suite_states_to_run_conclusions() {
        let cases = [
            (Some("QUEUED"), None, RunConclusion::InProgress),
            (
                Some("IN_PROGRESS"),
                Some("FAILURE"),
                RunConclusion::InProgress,
            ),
            (Some("COMPLETED"), Some("SUCCESS"), RunConclusion::Success),
            (Some("COMPLETED"), Some("FAILURE"), RunConclusion::Failure),
            (Some("COMPLETED"), Some("TIMED_OUT"), RunConclusion::Failure),
            (
                Some("COMPLETED"),
                Some("STARTUP_FAILURE"),
                RunConclusion::Failure,
            ),
            (
                Some("COMPLETED"),
                Some("CANCELLED"),
                RunConclusion::Cancelled,
            ),
            (Some("COMPLETED"), Some("SKIPPED"), RunConclusion::Skipped),
            (Some("COMPLETED"), Some("NEUTRAL"), RunConclusion::Skipped),
            (
                Some("COMPLETED"),
                Some("ACTION_REQUIRED"),
                RunConclusion::Other,
            ),
            (None, Some("SUCCESS"), RunConclusion::Success),
            (None, None, RunConclusion::Other),
        ];
        for (status, conclusion, expected) in cases {
            assert_eq!(
                run_conclusion(status, conclusion),
                expected,
                "{status:?} {conclusion:?}"
            );
        }
    }

    #[test]
    fn keeps_at_most_twenty_failed_runs() {
        let failure = json!({
            "status": "COMPLETED",
            "conclusion": "FAILURE",
            "workflowRun": {
                "url": "https://github.com/ana-sample/lantern/actions/runs/1",
                "updatedAt": "2026-12-24T09:15:00Z",
                "workflow": { "name": "CI" }
            },
            "checkRuns": { "nodes": [] }
        });
        let mut response = fixture_json();
        response["data"]["viewer"]["repositories"]["nodes"][0]["defaultBranchRef"]["target"]["history"]
            ["nodes"] = json!([{ "checkSuites": { "nodes": vec![failure; 25] } }]);
        assert_eq!(
            parse_json(&response).unwrap().actions.failed_runs.len(),
            FAILED_RUN_LIMIT
        );
    }

    #[test]
    fn a_clean_response_has_no_warnings() {
        assert_eq!(parsed().warnings, Vec::<String>::new());
    }

    #[test]
    fn errors_next_to_usable_data_become_warnings() {
        let mut response = fixture_json();
        response["errors"] = json!([{
            "type": "FORBIDDEN",
            "message": "Resource protected by organization SAML enforcement."
        }]);
        let snapshot = parse_json(&response).unwrap();
        assert_eq!(
            snapshot.warnings,
            ["Resource protected by organization SAML enforcement."]
        );
    }

    #[test]
    fn errors_without_data_are_graphql_errors() {
        let response = json!({
            "data": null,
            "errors": [{ "type": "RATE_LIMITED", "message": "API rate limit exceeded" }]
        });
        let Err(ParseError::GraphQl { errors }) = parse_json(&response) else {
            panic!("expected GraphQL errors");
        };
        assert_eq!(errors.len(), 1);
        assert!(errors[0].is_rate_limit());
        assert_eq!(errors[0].message, "API rate limit exceeded");
    }

    #[test]
    fn errors_with_unusable_data_are_graphql_errors() {
        let response = json!({
            "data": { "viewer": null, "reviewRequests": null },
            "errors": [{ "message": "Something went wrong" }]
        });
        let Err(ParseError::GraphQl { errors }) = parse_json(&response) else {
            panic!("expected GraphQL errors");
        };
        assert_eq!(errors[0].kind, None);
        assert!(!errors[0].is_rate_limit());
    }

    #[test]
    fn errors_without_a_data_key_are_graphql_errors() {
        let response = json!({ "errors": [{ "message": "Parse error on \"}\"" }] });
        assert!(matches!(
            parse_json(&response),
            Err(ParseError::GraphQl { .. })
        ));
    }

    #[test]
    fn a_response_without_data_or_errors_is_missing_data() {
        assert_eq!(parse_json(&json!({})), Err(ParseError::MissingData));
        assert_eq!(
            parse_json(&json!({ "data": null })),
            Err(ParseError::MissingData)
        );
    }

    #[test]
    fn a_body_that_is_not_json_is_malformed() {
        assert!(matches!(
            parse_response(b"<html>Bad gateway</html>", runs_from()),
            Err(ParseError::Malformed { .. })
        ));
    }

    #[test]
    fn data_of_the_wrong_shape_is_malformed() {
        let mut response = fixture_json();
        response["data"]["viewer"]["login"] = json!(7);
        assert!(matches!(
            parse_json(&response),
            Err(ParseError::Malformed { .. })
        ));
    }

    #[test]
    fn a_missing_section_is_malformed() {
        let mut response = fixture_json();
        response["data"]
            .as_object_mut()
            .unwrap()
            .remove("reviewRequests");
        assert!(matches!(
            parse_json(&response),
            Err(ParseError::Malformed { .. })
        ));
    }

    #[test]
    fn days_with_unreadable_dates_are_skipped() {
        let mut response = fixture_json();
        response["data"]["viewer"]["calendar"]["contributionCalendar"]["weeks"][0]["contributionDays"]
            [0]["date"] = json!("not a date");
        assert_eq!(
            parse_json(&response).unwrap().calendar.weeks[0].days.len(),
            2
        );
    }

    #[test]
    fn null_node_lists_read_as_empty() {
        let mut response = fixture_json();
        response["data"]["viewer"]["pullRequests"]["nodes"] = Value::Null;
        response["data"]["viewer"]["repositories"]["nodes"] = Value::Null;
        response["data"]["reviewRequests"]["nodes"][0]["commits"]["nodes"] = Value::Null;
        let snapshot = parse_json(&response).unwrap();
        assert_eq!(snapshot.authored_pull_requests.items, []);
        assert_eq!(snapshot.default_branches, []);
        assert_eq!(
            snapshot.review_requests.items[0].checks,
            CheckState::NoChecks
        );
    }

    #[test]
    fn unknown_check_states_count_as_no_checks() {
        assert_eq!(
            check_state(Some(&RawRollup {
                state: "SOMETHING_NEW".to_owned()
            })),
            CheckState::NoChecks
        );
    }

    #[test]
    fn errors_explain_what_failed() {
        let error = ParseError::GraphQl {
            errors: vec![GraphQlError {
                kind: None,
                message: "Bad credentials".to_owned(),
            }],
        };
        assert_eq!(
            error.to_string(),
            "GitHub rejected the request: Bad credentials"
        );
    }
}
