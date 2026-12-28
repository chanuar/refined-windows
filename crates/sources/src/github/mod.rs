mod client;
mod date;
#[cfg(windows)]
mod gh_cli;
mod model;
mod parse;
mod release;
mod request;
mod token;

pub use client::{
    FetchError, GRAPHQL_ENDPOINT, GitHubClient, HttpResponse, Transport, TransportError,
};
pub use date::CalendarDate;
pub(crate) use date::{iso_date_time_utc, parse_iso_date_time_utc};
#[cfg(windows)]
pub use gh_cli::GhCli;
pub use model::{
    ActionsSummary, BranchChecks, CheckState, ContributionCalendar, ContributionDay,
    ContributionWeek, GitHubSnapshot, MonthCommits, PullRequest, PullRequestList,
    RepositoryCommits, RunConclusion, WorkflowRun,
};
pub use parse::{GraphQlError, ParseError, parse_response};
pub use release::{ReleaseTransport, latest_release};
pub use request::{QueryWindow, request_body};
pub use token::{Token, TokenError, TokenSource};
