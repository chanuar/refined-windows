use std::collections::HashMap;

use refined_windows_core::time::Timestamp;

use super::error::GitLabError;
use super::model::{GitLabSnapshot, MonthActivity, ProjectActivity};
use super::parse::{self, CalendarAnswer, Event, Project, Work};
use super::query;
use super::status::{Account, account_in_use};
use crate::github::{CalendarDate, ContributionCalendar, ContributionDay, ContributionWeek};

const DAYS_BEFORE_TODAY: i64 = 364;
const PIPELINE_LOOKBACK_DAYS: i64 = 7;
const SECONDS_PER_DAY: i64 = 86_400;
const EVENT_PAGE_LIMIT: usize = 60;
const TOP_PROJECT_COUNT: usize = 5;
const PROJECT_COUNT: usize = 30;
/// Read again each time, for the events that GitLab writes down late.
const EVENT_OVERLAP_SECONDS: i64 = 3_600;
const SHORT_ANSWER: usize = 2048;
/// Counting the events of a year instead can take dozens of calls, so one failure is not enough.
const CALENDAR_FAILURES_ALLOWED: u8 = 3;

pub trait Glab {
    fn run(&self, arguments: &[&str]) -> Result<Printed, GitLabError>;
}

#[derive(Debug, Clone, Default)]
pub struct Printed {
    pub output: Vec<u8>,
    pub complaints: String,
    pub succeeded: bool,
}

impl Printed {
    fn error(&self) -> GitLabError {
        let start = &self.output[..self.output.len().min(SHORT_ANSWER)];
        GitLabError::from_complaint(&format!(
            "{} {}",
            self.complaints,
            String::from_utf8_lossy(start)
        ))
    }
}

pub struct GitLabClient<G> {
    glab: G,
    session: Option<Session>,
}

struct Session {
    account: Account,
    calendar: Calendar,
    /// Contributions read after the calendar, which it may not count yet.
    has_news: bool,
    history: History,
}

enum Calendar {
    Unknown {
        failures: u8,
    },
    NotOffered,
    Read {
        days: Vec<ContributionDay>,
        on: CalendarDate,
    },
}

/// The events read so far, so that each reading only asks for the new ones.
#[derive(Default)]
struct History {
    events: Vec<Event>,
    asked_from: Option<CalendarDate>,
    known_from: Option<CalendarDate>,
}

impl History {
    /// Events carry the time of the site, so the clock of this PC does not count here.
    fn known_until(&self) -> Option<Timestamp> {
        let newest = self.events.first()?.at.unix_seconds();
        Some(Timestamp::from_unix_seconds(
            newest.saturating_sub(EVENT_OVERLAP_SECONDS),
        ))
    }
}

impl<G: Glab> GitLabClient<G> {
    pub const fn new(glab: G) -> Self {
        Self {
            glab,
            session: None,
        }
    }

    /// `day_of` gives the local day of a moment, which is the one GitLab counts it in.
    pub fn fetch(
        &mut self,
        now: Timestamp,
        day_of: impl Fn(Timestamp) -> CalendarDate,
    ) -> Result<GitLabSnapshot, GitLabError> {
        let mut session = match self.session.take() {
            Some(session) if session.account.is_second_choice => {
                self.session_elsewhere(&session).unwrap_or(session)
            }
            Some(session) => session,
            None => self.sign_in()?,
        };
        let mut outcome = self.read(&mut session, now, &day_of);
        if matches!(
            outcome,
            Err(GitLabError::Unreachable | GitLabError::TimedOut(_))
        ) && let Some(elsewhere) = self.session_elsewhere(&session)
        {
            session = elsewhere;
            outcome = self.read(&mut session, now, &day_of);
        }
        if matches!(&outcome, Ok(snapshot) if snapshot.username != session.account.username) {
            session = self.sign_in()?;
            outcome = self.read(&mut session, now, &day_of);
        }
        if !matches!(outcome, Err(GitLabError::NotSignedIn)) {
            self.session = Some(session);
        }
        outcome
    }

    /// The site of a company may answer now, or no longer, for example when its VPN changes.
    fn session_elsewhere(&self, session: &Session) -> Option<Session> {
        self.sign_in()
            .ok()
            .filter(|now| now.account != session.account)
    }

    fn sign_in(&self) -> Result<Session, GitLabError> {
        let printed = self.glab.run(&["auth", "status"])?;
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&printed.output),
            printed.complaints
        );
        let account = account_in_use(&text).ok_or_else(|| match printed.error() {
            GitLabError::Refused => GitLabError::NotSignedIn,
            error => error,
        })?;
        Ok(Session {
            account,
            calendar: Calendar::Unknown { failures: 0 },
            has_news: false,
            history: History::default(),
        })
    }

    fn read(
        &self,
        session: &mut Session,
        now: Timestamp,
        day_of: &impl Fn(Timestamp) -> CalendarDate,
    ) -> Result<GitLabSnapshot, GitLabError> {
        let failures_before = match session.calendar {
            Calendar::Unknown { failures } => Some(failures),
            Calendar::NotOffered | Calendar::Read { .. } => None,
        };
        let outcome = self.read_every_part(session, now, day_of);
        // A site that fails in everything says nothing about its calendar.
        if let (Err(_), Some(failures)) = (&outcome, failures_before) {
            session.calendar = Calendar::Unknown { failures };
        }
        outcome
    }

    fn read_every_part(
        &self,
        session: &mut Session,
        now: Timestamp,
        day_of: &impl Fn(Timestamp) -> CalendarDate,
    ) -> Result<GitLabSnapshot, GitLabError> {
        let today = day_of(now);
        let year_from = today.days_before(DAYS_BEFORE_TODAY);
        let is_first_time = matches!(session.calendar, Calendar::Unknown { .. });
        if let Calendar::Unknown { failures } = session.calendar {
            session.calendar = match self.calendar(&session.account, today)? {
                Calendar::Unknown { .. } if failures + 1 == CALENDAR_FAILURES_ALLOWED => {
                    Calendar::NotOffered
                }
                Calendar::Unknown { .. } => Calendar::Unknown {
                    failures: failures + 1,
                },
                calendar => calendar,
            };
        }
        let events_from = if matches!(session.calendar, Calendar::NotOffered) {
            year_from
        } else {
            let pipelines_from = today.days_before(PIPELINE_LOOKBACK_DAYS);
            let from = today.first_of_month().min(pipelines_from);
            match session.calendar {
                Calendar::Read { on, .. } => from.min(on),
                Calendar::Unknown { .. } | Calendar::NotOffered => from,
            }
        };
        let has_news = self.read_events(session, events_from, day_of)?;
        session.has_news = !is_first_time && (session.has_news || has_news);
        let is_outdated = matches!(
            session.calendar,
            Calendar::Read { on, .. } if session.has_news || on != today
        );
        if is_outdated {
            let calendar = self.calendar(&session.account, today)?;
            if matches!(calendar, Calendar::Read { .. }) {
                session.calendar = calendar;
                session.has_news = false;
            }
        }
        let history = &session.history;
        let month = projects_by_contributions(history, today.first_of_month(), day_of);
        let work = self.work(session, &projects_to_ask(history, &month), now)?;
        Ok(match &session.calendar {
            Calendar::Read { days, on } if session.has_news || *on != today => {
                let days = with_later_events(days, *on, contributions_by_day(history, day_of));
                snapshot(work, &month, &days, year_from, today)
            }
            Calendar::Read { days, .. } => snapshot(work, &month, days, year_from, today),
            Calendar::Unknown { .. } | Calendar::NotOffered => snapshot(
                work,
                &month,
                &contributions_by_day(history, day_of),
                history.known_from.unwrap_or(year_from).max(year_from),
                today,
            ),
        })
    }

    fn calendar(&self, account: &Account, today: CalendarDate) -> Result<Calendar, GitLabError> {
        match self.graphql(account, query::CALENDAR, parse::calendar) {
            Ok(CalendarAnswer::Days(days)) => Ok(Calendar::Read { days, on: today }),
            Ok(CalendarAnswer::NotOffered) => Ok(Calendar::NotOffered),
            Ok(CalendarAnswer::Failed)
            | Err(GitLabError::Refused | GitLabError::Malformed | GitLabError::TimedOut(_)) => {
                Ok(Calendar::Unknown { failures: 0 })
            }
            Err(error) => Err(error),
        }
    }

    /// The newest events come first, so after the first time it stops at those already known.
    fn read_events(
        &self,
        session: &mut Session,
        wanted_from: CalendarDate,
        day_of: &impl Fn(Timestamp) -> CalendarDate,
    ) -> Result<bool, GitLabError> {
        let known_until = session
            .history
            .asked_from
            .filter(|from| *from <= wanted_from)
            .and_then(|_| session.history.known_until());
        let is_known = |event: &Event| known_until.is_some_and(|until| event.at < until);
        let mut fresh = Vec::new();
        let mut is_complete = false;
        for page in 1..=EVENT_PAGE_LIMIT {
            let read = self.api(
                &session.account,
                &[&query::events(wanted_from, page)],
                parse::events,
            )?;
            let reaches_known = read.events.iter().any(is_known);
            fresh.extend(read.events.into_iter().filter(|event| !is_known(event)));
            if read.is_empty || reaches_known {
                is_complete = true;
                break;
            }
        }
        let oldest = fresh.iter().map(|event| event.at).min();
        let history = &mut session.history;
        let before = std::mem::take(&mut history.events);
        fresh.extend(before.iter().copied().filter(is_known));
        fresh.retain(|event| day_of(event.at) >= wanted_from);
        parse::without_repeated(&mut fresh);
        fresh.sort_by_key(|event| std::cmp::Reverse((event.at, event.project)));
        let has_news = fresh != before;
        history.events = fresh;
        if !is_complete {
            history.known_from = oldest.map(day_of);
        } else if known_until.is_none() {
            history.known_from = Some(wanted_from);
        }
        history.asked_from = Some(wanted_from);
        Ok(has_news)
    }

    fn work(
        &self,
        session: &Session,
        projects: &[u64],
        now: Timestamp,
    ) -> Result<Work, GitLabError> {
        let account = &session.account;
        if !projects.is_empty() {
            let pipelines_from = Timestamp::from_unix_seconds(
                now.unix_seconds()
                    .saturating_sub(PIPELINE_LOOKBACK_DAYS * SECONDS_PER_DAY),
            );
            let query =
                query::merge_requests_and_pipelines(&account.username, projects, pipelines_from);
            match self.graphql(account, &query, parse::work) {
                Err(GitLabError::Refused) => {}
                outcome => return outcome,
            }
        }
        let work = self.graphql(account, &query::merge_requests(), parse::work)?;
        Ok(Work {
            has_errors: work.has_errors || !projects.is_empty(),
            ..work
        })
    }

    fn graphql<T>(
        &self,
        account: &Account,
        query: &str,
        parse: impl Fn(&[u8]) -> Result<T, GitLabError>,
    ) -> Result<T, GitLabError> {
        self.api(
            account,
            &["graphql", "--raw-field", &format!("query={query}")],
            parse,
        )
    }

    /// `glab` fails when the answer carries an error, also when it brings data with it.
    fn api<T>(
        &self,
        account: &Account,
        request: &[&str],
        parse: impl Fn(&[u8]) -> Result<T, GitLabError>,
    ) -> Result<T, GitLabError> {
        let mut arguments = vec!["api", "--hostname", &account.host];
        arguments.extend(request);
        let printed = self.glab.run(&arguments)?;
        parse(&printed.output).map_err(|error| match error {
            GitLabError::Malformed if !printed.succeeded => printed.error(),
            error => error,
        })
    }
}

fn projects_by_contributions(
    history: &History,
    month_from: CalendarDate,
    day_of: &impl Fn(Timestamp) -> CalendarDate,
) -> Vec<(u64, u32)> {
    let mut counts: HashMap<u64, u32> = HashMap::new();
    history
        .events
        .iter()
        .filter(|event| day_of(event.at) >= month_from)
        .filter_map(|event| event.project)
        .for_each(|project| *counts.entry(project).or_default() += 1);
    let mut projects: Vec<(u64, u32)> = counts.into_iter().collect();
    projects.sort_by_key(|&(project, count)| (std::cmp::Reverse(count), project));
    projects
}

fn projects_to_ask(history: &History, month: &[(u64, u32)]) -> Vec<u64> {
    let mut projects: Vec<u64> = month
        .iter()
        .take(TOP_PROJECT_COUNT)
        .map(|&(project, _)| project)
        .collect();
    for project in history.events.iter().filter_map(|event| event.project) {
        if projects.len() == PROJECT_COUNT {
            break;
        }
        if !projects.contains(&project) {
            projects.push(project);
        }
    }
    projects
}

fn contributions_by_day(
    history: &History,
    day_of: &impl Fn(Timestamp) -> CalendarDate,
) -> Vec<ContributionDay> {
    let mut counts: HashMap<CalendarDate, u32> = HashMap::new();
    for event in &history.events {
        *counts.entry(day_of(event.at)).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(date, count)| ContributionDay { date, count })
        .collect()
}

/// The day the calendar was read had not ended, so its events can be more than it says.
fn with_later_events(
    days: &[ContributionDay],
    read_on: CalendarDate,
    from_events: Vec<ContributionDay>,
) -> Vec<ContributionDay> {
    let mut later = from_events;
    later.retain(|day| day.date >= read_on);
    for known in days {
        match later.iter_mut().find(|day| day.date == known.date) {
            Some(day) => day.count = day.count.max(known.count),
            None => later.push(*known),
        }
    }
    later
}

fn snapshot(
    work: Work,
    month: &[(u64, u32)],
    days: &[ContributionDay],
    known_from: CalendarDate,
    today: CalendarDate,
) -> GitLabSnapshot {
    let month_from = today.first_of_month();
    GitLabSnapshot {
        calendar: calendar(days, known_from, today),
        calendar_from: known_from,
        is_whole_year: known_from <= today.days_before(DAYS_BEFORE_TODAY),
        month: MonthActivity {
            contributions: days
                .iter()
                .filter(|day| day.date >= month_from && day.date <= today)
                .map(|day| day.count)
                .sum(),
            top_projects: top_projects(month, &work.projects),
        },
        username: work.username,
        site_url: work.site_url,
        authored_merge_requests: work.authored,
        review_requests: work.reviews,
        pipelines: work.pipelines,
        is_partial: work.has_errors,
    }
}

fn top_projects(month: &[(u64, u32)], known: &HashMap<u64, Project>) -> Vec<ProjectActivity> {
    month
        .iter()
        .take(TOP_PROJECT_COUNT)
        .filter_map(|&(id, contributions)| {
            let project = known.get(&id)?;
            Some(ProjectActivity {
                project: project.path.clone(),
                url: project.url.clone(),
                contributions,
            })
        })
        .collect()
}

fn calendar(
    days: &[ContributionDay],
    known_from: CalendarDate,
    today: CalendarDate,
) -> ContributionCalendar {
    let counts: HashMap<CalendarDate, u32> = days.iter().map(|day| (day.date, day.count)).collect();
    let mut weeks: Vec<ContributionWeek> = Vec::new();
    let mut total = 0;
    for date in (0..=DAYS_BEFORE_TODAY)
        .rev()
        .map(|days| today.days_before(days))
        .filter(|date| *date >= known_from)
    {
        let day = ContributionDay {
            date,
            count: counts.get(&date).copied().unwrap_or(0),
        };
        total += day.count;
        match weeks.last_mut() {
            Some(week) if !date.is_sunday() => week.days.push(day),
            _ => weeks.push(ContributionWeek { days: vec![day] }),
        }
    }
    ContributionCalendar { total, weeks }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const NOW: i64 = 1_798_203_723;
    const WORK: &str = include_str!("../../fixtures/gitlab/work.json");
    const EVENTS: &str = include_str!("../../fixtures/gitlab/events.json");
    const SIGNED_IN: &str =
        "gitlab.example.com\n  ✓ Logged in to gitlab.example.com as ana.sample (keyring)\n";
    const NO_CALENDAR: &str =
        r#"{"errors":[{"message":"Field 'contributionCalendar' doesn't exist"}]}"#;
    const CALENDAR: &str = r#"{"data":{"currentUser":{"contributionCalendar":{"days":[
        {"date":"2026-11-30","count":4},{"date":"2026-12-24","count":5},{"date":"2026-12-25","count":2}
    ]}}}}"#;

    /// Answers each command with the first rule whose text it contains.
    struct FakeGlab {
        rules: RefCell<Vec<(&'static str, Printed)>>,
        asked: RefCell<Vec<String>>,
    }

    impl FakeGlab {
        fn new(calendar: &str) -> Self {
            let fake = Self {
                rules: RefCell::new(Vec::new()),
                asked: RefCell::new(Vec::new()),
            };
            fake.rules.borrow_mut().extend([
                (
                    "auth status",
                    Printed {
                        complaints: SIGNED_IN.to_owned(),
                        succeeded: true,
                        ..Printed::default()
                    },
                ),
                ("contributionCalendar", printed(calendar)),
                ("&page=1", printed(EVENTS)),
                ("events?", printed("[]")),
                ("currentUser", printed(WORK)),
            ]);
            fake
        }

        fn answer_first(&self, to: &'static str, answer: Printed) {
            self.rules.borrow_mut().insert(0, (to, answer));
        }

        fn take_asked(&self) -> Vec<String> {
            self.asked.take()
        }
    }

    impl Glab for &FakeGlab {
        fn run(&self, arguments: &[&str]) -> Result<Printed, GitLabError> {
            let command = arguments.join(" ");
            let answer = self
                .rules
                .borrow()
                .iter()
                .find(|(text, _)| command.contains(text))
                .map(|(_, answer)| answer.clone())
                .expect("a rule for the command");
            self.asked.borrow_mut().push(command);
            Ok(answer)
        }
    }

    fn printed(output: &str) -> Printed {
        Printed {
            output: output.as_bytes().to_vec(),
            complaints: String::new(),
            succeeded: true,
        }
    }

    fn failed(complaints: &str) -> Printed {
        Printed {
            complaints: complaints.to_owned(),
            ..Printed::default()
        }
    }

    fn fetch(client: &mut GitLabClient<&FakeGlab>) -> Result<GitLabSnapshot, GitLabError> {
        client.fetch(
            Timestamp::from_unix_seconds(NOW),
            CalendarDate::containing_utc,
        )
    }

    fn date(month: u8, day: u8) -> CalendarDate {
        CalendarDate::new(2026, month, day).expect("valid date")
    }

    #[test]
    fn the_calendar_of_gitlab_is_used_when_it_has_one() {
        let glab = FakeGlab::new(CALENDAR);
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        assert_eq!(snapshot.calendar.total, 11);
        assert_eq!(snapshot.month.contributions, 7);
        assert!(snapshot.is_whole_year);
        assert!(!snapshot.is_partial);
        assert!(snapshot.has_failing_merge_request());
        let asked = glab.take_asked();
        assert!(asked[1].starts_with("api --hostname gitlab.example.com graphql"));
        assert!(asked[2].ends_with("events?after=2026-11-29&per_page=100&page=1"));
    }

    #[test]
    fn an_old_gitlab_counts_the_events_of_a_year() {
        let glab = FakeGlab::new(NO_CALENDAR);
        let mut client = GitLabClient::new(&glab);
        let snapshot = fetch(&mut client).expect("snapshot");
        assert_eq!(snapshot.calendar.total, 3);
        assert_eq!(snapshot.month.contributions, 3);
        assert!(snapshot.is_whole_year);
        let days = snapshot.calendar.weeks.iter().flat_map(|week| &week.days);
        assert_eq!(days.count(), 365);
        assert!(glab.take_asked()[2].contains("after=2025-12-24"));

        assert_eq!(fetch(&mut client).expect("snapshot"), snapshot);
        let asked = glab.take_asked();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(asked[0].contains("events?"));
        assert!(asked[1].contains("authoredMergeRequests"));
    }

    #[test]
    fn a_quiet_quarter_of_an_hour_takes_two_calls_and_a_busy_one_three() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        let first = fetch(&mut client).expect("snapshot");
        assert_eq!(glab.take_asked().len(), 5);

        assert_eq!(fetch(&mut client).expect("snapshot"), first);
        assert_eq!(glab.take_asked().len(), 2);

        let pushed = EVENTS.replacen(
            '[',
            r#"[{"project_id":12,"action_name":"pushed to","created_at":"2026-12-25T13:01:00Z"},"#,
            1,
        );
        glab.answer_first("&page=1", printed(&pushed));
        let busy = fetch(&mut client).expect("snapshot");
        let asked = glab.take_asked();
        assert_eq!(asked.len(), 3, "{asked:?}");
        assert!(asked[1].contains("contributionCalendar"));
        assert_eq!(busy.month.top_projects[1].contributions, 2);
    }

    #[test]
    fn a_calendar_that_failed_after_new_events_is_asked_for_again() {
        for failure in [
            failed("glab: HTTP 502"),
            printed(r#"{"errors":[{"message":"Internal server error"}]}"#),
        ] {
            let glab = FakeGlab::new(CALENDAR);
            let mut client = GitLabClient::new(&glab);
            fetch(&mut client).expect("snapshot");
            let pushed = EVENTS.replacen(
                '[',
                r#"[{"project_id":12,"action_name":"pushed to","created_at":"2026-12-25T13:01:00Z"},"#,
                1,
            );
            glab.answer_first("&page=1", printed(&pushed));
            glab.answer_first("contributionCalendar", failure);
            let _outcome = fetch(&mut client);
            glab.rules.borrow_mut().remove(0);
            glab.take_asked();
            let snapshot = fetch(&mut client).expect("snapshot");
            assert_eq!(snapshot.calendar.total, 11);
            let asks_calendar = |command: &String| command.contains("contributionCalendar");
            assert!(glab.take_asked().iter().any(asks_calendar));
            fetch(&mut client).expect("snapshot");
            assert!(!glab.take_asked().iter().any(asks_calendar));
        }
    }

    #[test]
    fn what_comes_after_a_calendar_that_keeps_failing_still_counts() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        let total = |client: &mut GitLabClient<&FakeGlab>, days_later: i64| {
            let now = Timestamp::from_unix_seconds(NOW + days_later * SECONDS_PER_DAY);
            let snapshot = client
                .fetch(now, CalendarDate::containing_utc)
                .expect("snapshot");
            assert!(snapshot.is_whole_year);
            (snapshot.calendar.total, snapshot.month.contributions)
        };
        assert_eq!(total(&mut client, 0), (11, 7));

        glab.answer_first("contributionCalendar", failed("glab: HTTP 502"));
        let on_day = |day: &str, count: usize| {
            let event = format!(
                r#"{{"project_id":12,"action_name":"pushed to","created_at":"{day}T14:01:00Z"}},"#
            );
            EVENTS.replacen('[', &format!("[{}", event.repeat(count)), 1)
        };
        glab.answer_first("&page=1", printed(&on_day("2026-12-26", 3)));
        for _ in 0..=CALENDAR_FAILURES_ALLOWED {
            assert_eq!(total(&mut client, 1), (14, 10));
        }
        assert_eq!(total(&mut client, 20), (14, 0));

        glab.rules
            .borrow_mut()
            .retain(|(_, answer)| answer.succeeded);
        assert_eq!(total(&mut client, 20), (11, 0));
    }

    #[test]
    fn a_first_calendar_that_fails_is_asked_for_again() {
        let glab = FakeGlab::new(CALENDAR);
        glab.answer_first(
            "contributionCalendar",
            printed(r#"{"errors":[{"message":"Internal server error"}]}"#),
        );
        let mut client = GitLabClient::new(&glab);
        let meanwhile = fetch(&mut client).expect("snapshot");
        assert!(!meanwhile.is_whole_year);
        assert_eq!(meanwhile.calendar_from, date(12, 1));
        assert_eq!(meanwhile.month.contributions, 3);
        assert_eq!(glab.take_asked().len(), 5);

        glab.rules.borrow_mut().remove(0);
        let snapshot = fetch(&mut client).expect("snapshot");
        assert!(snapshot.is_whole_year);
        assert_eq!(snapshot.calendar.total, 11);
    }

    #[test]
    fn a_calendar_that_always_fails_ends_up_counted_from_the_events() {
        for failure in [
            printed(r#"{"errors":[{"message":"Internal server error"}]}"#),
            failed("glab: HTTP 502"),
        ] {
            let glab = FakeGlab::new(CALENDAR);
            glab.answer_first("contributionCalendar", failure);
            let mut client = GitLabClient::new(&glab);
            for _ in 1..CALENDAR_FAILURES_ALLOWED {
                assert!(!fetch(&mut client).expect("snapshot").is_whole_year);
            }
            let snapshot = fetch(&mut client).expect("snapshot");
            assert!(snapshot.is_whole_year);
            assert_eq!(snapshot.calendar.total, 3);
            glab.take_asked();
            fetch(&mut client).expect("snapshot");
            assert_eq!(glab.take_asked().len(), 2);
        }
    }

    #[test]
    fn a_site_that_was_down_still_has_its_calendar() {
        let glab = FakeGlab::new(CALENDAR);
        glab.answer_first("api", failed("glab: HTTP 502"));
        let mut client = GitLabClient::new(&glab);
        for _ in 0..=CALENDAR_FAILURES_ALLOWED {
            fetch(&mut client).expect_err("nothing answers");
        }
        glab.rules.borrow_mut().remove(0);
        assert_eq!(fetch(&mut client).expect("snapshot").calendar.total, 11);
    }

    #[test]
    fn an_event_that_moves_to_the_next_page_counts_once() {
        let glab = FakeGlab::new(NO_CALENDAR);
        let last = r#"[{"id":2,"project_id":12,"action_name":"opened","created_at":"2026-12-22T16:40:00.000Z"}]"#;
        glab.answer_first("&page=2", printed(last));
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        assert_eq!(snapshot.calendar.total, 3);
    }

    #[test]
    fn another_site_is_used_when_the_one_of_a_company_stops_answering() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        fetch(&mut client).expect("snapshot");
        let down = || failed("dial tcp: no such host");
        glab.answer_first("gitlab.example.com", down());
        fetch(&mut client).expect_err("there is no other site");
        glab.answer_first(
            "auth status",
            printed(
                "gitlab.com\n  ✓ Logged in to gitlab.com as ana.sample (keyring)\ngitlab.example.com\n  x gitlab.example.com: API call failed: dial tcp: no such host\n",
            ),
        );
        fetch(&mut client).expect("snapshot");
        let asked = glab.take_asked();
        assert!(
            asked
                .last()
                .is_some_and(|last| last.contains("--hostname gitlab.com"))
        );
        glab.rules.borrow_mut().drain(..2);
        fetch(&mut client).expect("snapshot");
        assert!(glab.take_asked()[1].contains("--hostname gitlab.example.com"));
    }

    #[test]
    fn the_site_of_a_company_is_used_once_it_answers() {
        let glab = FakeGlab::new(CALENDAR);
        glab.answer_first(
            "auth status",
            printed(
                "gitlab.com\n  ✓ Logged in to gitlab.com as ana.sample (keyring)\ngitlab.example.com\n  x gitlab.example.com: API call failed: dial tcp: no such host\n",
            ),
        );
        let mut client = GitLabClient::new(&glab);
        fetch(&mut client).expect("snapshot");
        assert!(glab.take_asked()[1].contains("--hostname gitlab.com"));
        fetch(&mut client).expect("snapshot");
        assert_eq!(glab.take_asked().len(), 3);
        glab.rules.borrow_mut().remove(0);
        fetch(&mut client).expect("snapshot");
        assert!(glab.take_asked()[1].contains("--hostname gitlab.example.com"));
        fetch(&mut client).expect("snapshot");
        assert_eq!(glab.take_asked().len(), 2);
    }

    #[test]
    fn a_pc_with_its_clock_ahead_misses_no_events() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        let mut fetch_ahead = |seconds: i64| {
            client
                .fetch(
                    Timestamp::from_unix_seconds(NOW + 7_200 + seconds),
                    CalendarDate::containing_utc,
                )
                .expect("snapshot")
        };
        fetch_ahead(0);
        let pushed = EVENTS.replacen(
            '[',
            r#"[{"project_id":12,"action_name":"pushed to","created_at":"2026-12-25T12:59:00Z"},"#,
            1,
        );
        glab.answer_first("&page=1", printed(&pushed));
        assert_eq!(fetch_ahead(900).month.top_projects[1].contributions, 2);
    }

    #[test]
    fn at_the_start_of_a_month_the_projects_of_last_week_still_count() {
        let glab = FakeGlab::new(CALENDAR);
        let january = Timestamp::from_unix_seconds(NOW + 7 * SECONDS_PER_DAY);
        let snapshot = GitLabClient::new(&glab)
            .fetch(january, CalendarDate::containing_utc)
            .expect("snapshot");
        let asked = glab.take_asked();
        assert!(asked[2].contains("after=2026-12-23"), "{asked:?}");
        assert!(asked[4].contains("gitlab/Project/7"), "{asked:?}");
        assert_eq!(snapshot.month.contributions, 0);
        assert_eq!(snapshot.month.top_projects, []);
    }

    #[test]
    fn a_new_day_asks_for_the_calendar_again() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        fetch(&mut client).expect("snapshot");
        glab.take_asked();
        let tomorrow = Timestamp::from_unix_seconds(NOW + 86_400);
        client
            .fetch(tomorrow, CalendarDate::containing_utc)
            .expect("snapshot");
        let asked = glab.take_asked();
        assert!(asked.iter().any(|command| command.contains("Calendar")));
    }

    #[test]
    fn a_page_without_contributions_is_not_the_last_one() {
        let glab = FakeGlab::new(NO_CALENDAR);
        let joined =
            r#"[{"project_id":12,"action_name":"joined","created_at":"2026-12-25T10:00:00Z"}]"#;
        glab.answer_first("&page=1", printed(joined));
        glab.answer_first("&page=2", printed(EVENTS));
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        assert_eq!(snapshot.calendar.total, 3);
    }

    #[test]
    fn a_year_with_too_many_events_starts_where_they_end() {
        let glab = FakeGlab::new(NO_CALENDAR);
        glab.answer_first("events?", printed(EVENTS));
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        assert!(!snapshot.is_whole_year);
        assert_eq!(snapshot.calendar_from, date(12, 22));
        assert_eq!(snapshot.calendar.weeks.len(), 1);
    }

    #[test]
    fn projects_are_sorted_by_their_contributions_of_the_month() {
        let glab = FakeGlab::new(CALENDAR);
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        let projects: Vec<(&str, u32)> = snapshot
            .month
            .top_projects
            .iter()
            .map(|project| (project.project.as_str(), project.contributions))
            .collect();
        assert_eq!(projects, [("lantern/app", 2), ("lantern/search", 1)]);
    }

    #[test]
    fn a_gitlab_that_refuses_the_pipelines_still_gives_the_merge_requests() {
        let glab = FakeGlab::new(CALENDAR);
        let refused = r#"{"errors":[{"message":"Field 'pipelines' doesn't accept 'username'"}]}"#;
        glab.answer_first("projects(ids", printed(refused));
        let snapshot = fetch(&mut GitLabClient::new(&glab)).expect("snapshot");
        assert_eq!(snapshot.authored_merge_requests.total, 3);
        assert!(snapshot.is_partial);
    }

    #[test]
    fn another_account_starts_from_nothing() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        fetch(&mut client).expect("snapshot");
        let other = |text: &str| text.replace("ana.sample", "leo.sample");
        glab.answer_first("currentUser {\n", printed(&other(WORK)));
        glab.answer_first("auth status", failed(&other(SIGNED_IN)));
        glab.take_asked();
        assert_eq!(fetch(&mut client).expect("snapshot").username, "leo.sample");
        assert!(glab.take_asked().contains(&"auth status".to_owned()));
    }

    #[test]
    fn signing_out_is_noticed_and_signing_in_again_too() {
        let glab = FakeGlab::new(CALENDAR);
        let mut client = GitLabClient::new(&glab);
        fetch(&mut client).expect("snapshot");
        glab.answer_first("api", failed("glab: 401 Unauthorized (HTTP 401)"));
        assert!(matches!(fetch(&mut client), Err(GitLabError::NotSignedIn)));
        glab.rules.borrow_mut().remove(0);
        fetch(&mut client).expect("snapshot");
    }

    #[test]
    fn nobody_signed_in_and_no_connection_are_told_apart() {
        for (complaint, signed_out) in [
            ("No GitLab instance has been authenticated with glab.", true),
            (
                "gitlab.example.com\n  x gitlab.example.com: API call failed: dial tcp: lookup gitlab.example.com: no such host\n",
                false,
            ),
        ] {
            let glab = FakeGlab::new(CALENDAR);
            glab.answer_first("auth status", failed(complaint));
            let error = fetch(&mut GitLabClient::new(&glab)).expect_err("no account");
            assert_eq!(matches!(error, GitLabError::NotSignedIn), signed_out);
            assert_eq!(matches!(error, GitLabError::Unreachable), !signed_out);
        }
    }
}
