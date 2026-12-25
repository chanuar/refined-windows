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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchChecks {
    pub repository: String,
    pub repository_url: String,
    pub branch: String,
    pub checks: CheckState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckState {
    Success,
    Failure,
    Pending,
    NoChecks,
}
