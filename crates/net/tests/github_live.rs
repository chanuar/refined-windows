use std::time::Instant;

use refined_windows_core::time::{Clock, SystemClock};
use refined_windows_net::WinHttpTransport;
use refined_windows_sources::github::{
    CalendarDate, GhCli, GitHubClient, QueryWindow, Token, Transport, latest_release, request_body,
};

#[test]
#[ignore = "needs gh login and network"]
fn fetches_and_parses_the_real_snapshot_over_winhttp() {
    let now = SystemClock.now();
    let started = Instant::now();
    let transport = WinHttpTransport::new().expect("WinHTTP session should open");
    let snapshot = GitHubClient::new(transport, GhCli)
        .fetch(now, CalendarDate::containing_utc(now))
        .expect("fetch should succeed");
    let elapsed = started.elapsed();
    println!(
        "fetched and parsed in {:.2} s: {} weeks, {} top repositories this month, {} open PRs, {} review requests, {} default branches, {} warnings",
        elapsed.as_secs_f64(),
        snapshot.calendar.weeks.len(),
        snapshot.month_commits.top_repositories.len(),
        snapshot.authored_pull_requests.total,
        snapshot.review_requests.total,
        snapshot.default_branches.len(),
        snapshot.warnings.len(),
    );
    assert!(snapshot.calendar.weeks.len() >= 52);
}

#[test]
#[ignore = "needs network"]
fn an_invented_token_is_refused_with_401() {
    let transport = WinHttpTransport::new().expect("WinHTTP session should open");
    let token = Token::new("invented-not-a-real-token").unwrap();
    let now = SystemClock.now();
    let today = CalendarDate::containing_utc(now);
    let body = request_body(QueryWindow::until_the_end_of(today, now));
    let started = Instant::now();
    let response = transport
        .post_graphql(&body, &token)
        .expect("GitHub should answer");
    println!(
        "answered in {:.2} s with status {} and a {} byte body",
        started.elapsed().as_secs_f64(),
        response.status,
        response.body.len(),
    );
    assert_eq!(response.status, 401);
}

#[test]
#[ignore = "needs network"]
fn the_latest_release_is_read_without_an_account() {
    let transport = WinHttpTransport::new().expect("WinHTTP session should open");
    let started = Instant::now();
    let latest = latest_release(&transport).expect("GitHub should answer");
    println!("{latest} in {:.2} s", started.elapsed().as_secs_f64());
}
