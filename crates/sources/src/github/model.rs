use serde::{Deserialize, Serialize};

use super::date::CalendarDate;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubSnapshot {
    pub login: String,
    pub calendar: ContributionCalendar,
    pub month_commits: MonthCommits,
    pub authored_pull_requests: PullRequestList,
    pub review_requests: PullRequestList,
    pub default_branches: Vec<BranchChecks>,
    #[serde(default)]
    pub actions: ActionsSummary,
    pub warnings: Vec<String>,
}

impl GitHubSnapshot {
    pub fn failing_default_branches(&self) -> impl Iterator<Item = &BranchChecks> {
        self.default_branches
            .iter()
            .filter(|branch| branch.checks == CheckState::Failure)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionCalendar {
    pub total: u32,
    pub weeks: Vec<ContributionWeek>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionWeek {
    pub days: Vec<ContributionDay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionDay {
    pub date: CalendarDate,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthCommits {
    pub total: u32,
    pub top_repositories: Vec<RepositoryCommits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryCommits {
    pub repository: String,
    pub commits: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestList {
    pub total: u32,
    pub items: Vec<PullRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub title: String,
    pub repository: String,
    pub number: u32,
    pub url: String,
    pub checks: CheckState,
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchChecks {
    pub repository: String,
    pub repository_url: String,
    pub branch: String,
    pub checks: CheckState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsSummary {
    pub failed_runs: Vec<WorkflowRun>,
    pub latest_run: Option<Box<WorkflowRun>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub workflow: String,
    pub repository: String,
    pub url: String,
    pub conclusion: RunConclusion,
    pub updated_at: i64,
    pub failed_job: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunConclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
    InProgress,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckState {
    Success,
    Failure,
    Pending,
    NoChecks,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT_SAVED_BEFORE_ACTIONS: &str = r#"{
        "login": "ana-sample",
        "calendar": { "total": 0, "weeks": [] },
        "month_commits": { "total": 0, "top_repositories": [] },
        "authored_pull_requests": {
            "total": 1,
            "items": [{
                "title": "Add dark theme toggle",
                "repository": "ana-sample/lantern",
                "number": 42,
                "url": "https://github.com/ana-sample/lantern/pull/42",
                "checks": "Success"
            }]
        },
        "review_requests": { "total": 0, "items": [] },
        "default_branches": [],
        "warnings": []
    }"#;

    #[test]
    fn a_snapshot_saved_by_an_older_version_still_loads() {
        let snapshot: GitHubSnapshot = serde_json::from_str(SNAPSHOT_SAVED_BEFORE_ACTIONS).unwrap();
        assert_eq!(snapshot.authored_pull_requests.items[0].updated_at, None);
        assert_eq!(snapshot.actions, ActionsSummary::default());
    }
}
