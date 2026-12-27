use std::{
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};

use refined_windows_core::time::{Clock, SystemClock};
use refined_windows_sources::github::{
    CalendarDate, GhCli, GitHubClient, HttpResponse, QueryWindow, Token, TokenSource, Transport,
    TransportError, request_body,
};

struct GhApiTransport;

impl Transport for GhApiTransport {
    fn post_graphql(&self, body: &str, token: &Token) -> Result<HttpResponse, TransportError> {
        let mut child = Command::new("gh")
            .args(["api", "graphql", "--include", "--input", "-"])
            .env("GH_TOKEN", token.secret())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| TransportError::new(error.to_string()))?;
        child
            .stdin
            .take()
            .ok_or_else(|| TransportError::new("gh stdin was not piped"))?
            .write_all(body.as_bytes())
            .map_err(|error| TransportError::new(error.to_string()))?;
        let output = child
            .wait_with_output()
            .map_err(|error| TransportError::new(error.to_string()))?;
        parse_included_response(&output.stdout)
    }
}

fn parse_included_response(raw: &[u8]) -> Result<HttpResponse, TransportError> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .ok_or_else(|| TransportError::new("gh printed no HTTP headers"))?;
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| TransportError::new("gh printed no HTTP status"))?;
    let mut response = HttpResponse {
        status,
        rate_limit_remaining: None,
        rate_limit_reset: None,
        body: body.as_bytes().to_vec(),
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "x-ratelimit-remaining" => response.rate_limit_remaining = Some(value.trim().into()),
            "x-ratelimit-reset" => response.rate_limit_reset = Some(value.trim().into()),
            _ => {}
        }
    }
    Ok(response)
}

#[test]
#[ignore = "needs gh login and network"]
fn fetches_and_parses_the_real_snapshot() {
    let now = SystemClock.now();
    let started = Instant::now();
    let fetched = GitHubClient::new(GhApiTransport, GhCli)
        .fetch(now, CalendarDate::containing_utc(now))
        .expect("fetch should succeed");
    let snapshot = &fetched.snapshot;
    println!(
        "parsed in {:?}: {} weeks, {} days, {} top repositories this month, {} open PRs ({} listed), {} review requests ({} listed), {} default branches ({} failing), {} PRs with update time, {} failed runs in 7 days ({} with failed job), latest run known: {}, {} warnings, rate limit known: {}",
        started.elapsed(),
        snapshot.calendar.weeks.len(),
        snapshot
            .calendar
            .weeks
            .iter()
            .map(|week| week.days.len())
            .sum::<usize>(),
        snapshot.month_commits.top_repositories.len(),
        snapshot.authored_pull_requests.total,
        snapshot.authored_pull_requests.items.len(),
        snapshot.review_requests.total,
        snapshot.review_requests.items.len(),
        snapshot.default_branches.len(),
        snapshot.failing_default_branches().count(),
        snapshot
            .authored_pull_requests
            .items
            .iter()
            .chain(&snapshot.review_requests.items)
            .filter(|pull| pull.updated_at.is_some())
            .count(),
        snapshot.actions.failed_runs.len(),
        snapshot
            .actions
            .failed_runs
            .iter()
            .filter(|run| run.failed_job.is_some())
            .count(),
        snapshot.actions.latest_run.is_some(),
        snapshot.warnings.len(),
        fetched.rate_limit.is_some(),
    );
    assert!(snapshot.calendar.weeks.len() >= 52);
}

#[test]
#[ignore = "needs gh login and network"]
fn reports_the_query_cost() {
    let token = GhCli.token().expect("gh token");
    let now = SystemClock.now();
    let today = CalendarDate::containing_utc(now);
    let body = request_body(QueryWindow::until_the_end_of(today, now));
    let response = GhApiTransport
        .post_graphql(&body, &token)
        .expect("request should succeed");
    let json: serde_json::Value = serde_json::from_slice(&response.body).expect("json body");
    let errors = json["errors"].as_array().map_or(0, Vec::len);
    println!(
        "query cost: {}, remaining: {}, errors: {errors}",
        json["data"]["rateLimit"]["cost"], json["data"]["rateLimit"]["remaining"],
    );
    assert_eq!(errors, 0);
    assert!(json["data"]["rateLimit"]["cost"].as_u64().is_some());
}
