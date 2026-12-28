use crate::github::{
    ActionsSummary, CalendarDate, CheckState, ContributionCalendar, PullRequestList,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLabSnapshot {
    pub username: String,
    pub site_url: String,
    pub calendar: ContributionCalendar,
    pub calendar_from: CalendarDate,
    pub is_whole_year: bool,
    pub month: MonthActivity,
    pub authored_merge_requests: PullRequestList,
    pub review_requests: PullRequestList,
    pub pipelines: ActionsSummary,
    pub is_partial: bool,
}

impl GitLabSnapshot {
    pub fn has_failing_merge_request(&self) -> bool {
        self.authored_merge_requests
            .items
            .iter()
            .any(|request| request.checks == CheckState::Failure)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonthActivity {
    pub contributions: u32,
    pub top_projects: Vec<ProjectActivity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectActivity {
    pub project: String,
    pub url: String,
    pub contributions: u32,
}
