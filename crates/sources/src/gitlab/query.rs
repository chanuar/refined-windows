use refined_windows_core::time::Timestamp;

use crate::github::{CalendarDate, iso_date_time_utc};

pub(super) const CALENDAR: &str =
    "query { currentUser { contributionCalendar { days { date count } } } }";
pub(super) const EVENTS_PER_PAGE: usize = 100;
const PIPELINES_PER_PROJECT: usize = 100;

const MERGE_REQUESTS: &str = include_str!("merge_requests.graphql");

pub(super) fn merge_requests() -> String {
    MERGE_REQUESTS.replace("#projects", "")
}

pub(super) fn merge_requests_and_pipelines(
    username: &str,
    projects: &[u64],
    pipelines_from: Timestamp,
) -> String {
    let ids: Vec<String> = projects
        .iter()
        .map(|id| format!("\"gid://gitlab/Project/{id}\""))
        .collect();
    let username = serde_json::Value::from(username);
    let from = iso_date_time_utc(pipelines_from);
    MERGE_REQUESTS.replace(
        "#projects",
        &format!(
            "projects(ids: [{}], first: {}) {{ nodes {{ id fullPath webUrl pipelines(username: {username}, updatedAfter: \"{from}\", first: {PIPELINES_PER_PROJECT}) {{ nodes {{ path ref status updatedAt }} }} }} }}",
            ids.join(", "),
            projects.len(),
        ),
    )
}

/// GitLab leaves out the day of `after`, and counts days in UTC.
pub(super) fn events(from: CalendarDate, page: usize) -> String {
    format!(
        "events?after={}&per_page={EVENTS_PER_PAGE}&page={page}",
        from.days_before(2)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_projects_are_only_asked_for_when_there_are_some() {
        assert!(!merge_requests().contains("projects("));
        assert!(!merge_requests().contains('#'));
        let query =
            merge_requests_and_pipelines("ana.sample", &[7, 12], Timestamp::from_unix_seconds(0));
        assert!(query.contains(
            r#"projects(ids: ["gid://gitlab/Project/7", "gid://gitlab/Project/12"], first: 2)"#
        ));
        assert!(query.contains(r#"username: "ana.sample", updatedAfter: "1970-01-01T00:00:00Z""#));
    }

    #[test]
    fn a_username_cannot_change_the_query() {
        let query = merge_requests_and_pipelines("ana\") {", &[7], Timestamp::from_unix_seconds(0));
        assert!(query.contains(r#"username: "ana\") {","#));
    }

    #[test]
    fn events_are_asked_for_from_a_day_earlier() {
        let from = CalendarDate::new(2026, 12, 1).expect("valid date");
        assert_eq!(
            events(from, 3),
            "events?after=2026-11-29&per_page=100&page=3"
        );
    }
}
