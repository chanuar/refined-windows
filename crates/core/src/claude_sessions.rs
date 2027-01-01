use std::time::{Duration, Instant};

use crate::claude::{Doing, Mood, News, Place, Report, Request, RequestId, SessionId, project_of};
use crate::claude_requests::Requests;
use crate::time::Timestamp;

const FINISHED_LASTS: Duration = Duration::from_mins(5);
const LONGEST_NAME: usize = 60;
/// A report that is older than this is not late: the clock of the computer was set back.
const LATEST_MILLISECONDS: u64 = 60_000;
const MOST_ENDED: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub place: Place,
    pub process: Option<u32>,
    pub doing: Doing,
    pub since: Timestamp,
    /// The beginning of what it answered last.
    pub answer: String,
    project: String,
    title: Option<String>,
    first_prompt: Option<String>,
    mood: Mood,
    heard_at: u64,
}

impl Session {
    pub fn folder(&self) -> &str {
        self.project
            .rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(&self.project)
    }

    /// Its title, or what the user asked first while it has none.
    pub fn name(&self) -> &str {
        self.title
            .as_deref()
            .or(self.first_prompt.as_deref())
            .unwrap_or_else(|| self.folder())
    }

    /// What a late report says only fills in what is not known yet.
    fn learn(&mut self, report: &Report, is_late: bool) {
        let title = report
            .title
            .as_deref()
            .filter(|title| !title.trim().is_empty());
        if let Some(title) = title.filter(|_| !is_late || self.title.is_none()) {
            self.title = Some(shortened(title));
        }
        if let News::Prompted { first_line } = &report.news
            && self.first_prompt.is_none()
            && !first_line.trim().is_empty()
        {
            self.first_prompt = Some(shortened(first_line));
        }
        if is_late {
            self.process = self.process.or(report.process);
            return;
        }
        self.heard_at = report.at_milliseconds;
        self.place = report.place.clone();
        self.process = report.process.or(self.process);
    }

    fn turn(&mut self, mood: Mood, at: Timestamp) {
        if self.mood != mood {
            self.mood = mood;
            self.since = at;
        }
    }
}

/// Something to tell the user once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Finished(SessionId),
}

/// How a report stands against what its session has told already.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    InOrder,
    Late,
    AfterTheEnd,
}

/// The open sessions of Claude and what they wait for.
#[derive(Debug, Default)]
pub struct Sessions {
    open: Vec<Session>,
    pub requests: Requests,
    /// Taken out of the bar by the user until they are used again.
    put_away: Vec<SessionId>,
    /// The last ones that ended, and when. What they said before may still arrive.
    ended: Vec<(SessionId, u64)>,
    projects: Vec<Option<String>>,
}

impl Sessions {
    /// Each report comes from its own program, so they can arrive in another order.
    fn arrival(&self, report: &Report) -> Arrival {
        let is_late = self
            .get(&report.session)
            .is_some_and(|session| is_before(report.at_milliseconds, session.heard_at));
        if is_late {
            return Arrival::Late;
        }
        let has_ended = self.ended_at(&report.session).is_some();
        if has_ended && (!begins(&report.news) || self.is_over_for(report)) {
            return Arrival::AfterTheEnd;
        }
        Arrival::InOrder
    }

    /// Whether it tells something newer than what its session has told already.
    pub fn is_news(&self, report: &Report) -> bool {
        self.arrival(report) == Arrival::InOrder
    }

    pub fn hear(&mut self, report: Report) -> Option<Event> {
        let at = report.at();
        let arrival = self.arrival(&report);
        let is_late = arrival == Arrival::Late;
        if report.news == News::Ended {
            if !is_late {
                self.end(report.session, report.at_milliseconds);
            }
            return None;
        }
        if arrival == Arrival::AfterTheEnd {
            return None;
        }
        if begins(&report.news) {
            self.come_back(&report.session);
        }
        if self.put_away.contains(&report.session) {
            return None;
        }
        let session = self.known(&report);
        session.learn(&report, is_late);
        if is_late {
            return None;
        }
        match report.news {
            News::Started | News::Ended => None,
            News::Prompted { .. } => {
                session.doing = Doing::Thinking;
                session.turn(Mood::Working, at);
                None
            }
            News::Doing(doing) => {
                session.doing = doing;
                session.turn(Mood::Working, at);
                None
            }
            News::Finished { goes_on: true, .. } => {
                session.doing = Doing::WaitingForItsTasks;
                session.turn(Mood::Working, at);
                None
            }
            News::Finished { answer, .. } => {
                session.answer = answer;
                session.turn(Mood::Finished, at);
                Some(Event::Finished(report.session))
            }
            News::ReachedTheLimit => {
                session.turn(Mood::OutOfLimit, at);
                None
            }
            News::Stopped => {
                session.turn(Mood::Resting, at);
                None
            }
        }
    }

    /// Whether the session is still there to get an answer.
    pub fn ask(&mut self, id: RequestId, report: Report, request: Request) -> bool {
        if self.is_over_for(&report) {
            return false;
        }
        let session = report.session.clone();
        self.come_back(&session);
        self.hear(report);
        self.requests.add(id, session, request);
        true
    }

    /// One that was open before the bar. What its own reports say is newer, no matter when it
    /// started. Whether it still is open for the user.
    pub fn was_open(&mut self, report: Report) -> bool {
        if self.ended_at(&report.session).is_some() || self.put_away.contains(&report.session) {
            return false;
        }
        let place = self
            .open
            .iter()
            .position(|session| session.id == report.session);
        match place {
            Some(place) => self.open[place].learn(&report, true),
            None => {
                self.hear(report);
            }
        }
        true
    }

    fn ended_at(&self, id: &SessionId) -> Option<u64> {
        let ended = self.ended.iter().find(|(ended, _)| ended == id);
        ended.map(|(_, at)| *at)
    }

    fn is_over_for(&self, report: &Report) -> bool {
        self.ended_at(&report.session)
            .is_some_and(|ended| is_before(report.at_milliseconds, ended.saturating_add(1)))
    }

    /// Of two reports of the same end, the newest one counts.
    fn end(&mut self, id: SessionId, at: u64) {
        let known = self.ended_at(&id).filter(|known| is_before(at, *known));
        let at = known.unwrap_or(at);
        self.forget(&id);
        self.come_back(&id);
        if self.ended.len() == MOST_ENDED {
            self.ended.remove(0);
        }
        self.ended.push((id, at));
    }

    fn come_back(&mut self, id: &SessionId) {
        self.put_away.retain(|known| known != id);
        self.ended.retain(|(known, _)| known != id);
    }

    fn known(&mut self, report: &Report) -> &mut Session {
        let place = self
            .open
            .iter()
            .position(|session| session.id == report.session)
            .unwrap_or_else(|| {
                let project = project_of(&report.folder);
                self.take_look(&project);
                self.open.push(Session {
                    id: report.session.clone(),
                    place: report.place.clone(),
                    process: report.process,
                    doing: Doing::default(),
                    since: report.at(),
                    answer: String::new(),
                    project,
                    title: None,
                    first_prompt: None,
                    mood: Mood::Resting,
                    heard_at: 0,
                });
                self.open.len() - 1
            });
        &mut self.open[place]
    }

    fn take_look(&mut self, project: &str) {
        let has_one = |known: &Option<String>| known.as_deref() == Some(project);
        if self.projects.iter().any(has_one) {
            return;
        }
        let project = Some(project.to_owned());
        match self.projects.iter_mut().find(|known| known.is_none()) {
            Some(free) => *free = project,
            None => self.projects.push(project),
        }
    }

    /// The number of its project, so that the sessions of one look alike.
    pub fn look_of(&self, session: &Session) -> usize {
        self.projects
            .iter()
            .position(|known| known.as_deref() == Some(session.project.as_str()))
            .unwrap_or_default()
    }

    pub fn put_away(&mut self, id: &SessionId) {
        self.forget(id);
        self.put_away.push(id.clone());
    }

    /// What its hooks said before may still arrive.
    pub fn process_ended(&mut self, process: u32, at_milliseconds: u64) {
        let ended: Vec<SessionId> = self
            .open
            .iter()
            .filter(|session| session.process == Some(process))
            .map(|session| session.id.clone())
            .collect();
        for id in ended {
            self.end(id, at_milliseconds);
        }
    }

    fn forget(&mut self, id: &SessionId) {
        let now = Instant::now();
        for request in self.requests.of(id) {
            self.requests.remove(request, now);
        }
        self.open.retain(|session| session.id != *id);
        for project in &mut self.projects {
            let is_open = |name: &String| self.open.iter().any(|session| session.project == *name);
            if !project.as_ref().is_some_and(is_open) {
                *project = None;
            }
        }
    }

    pub fn get(&self, id: &SessionId) -> Option<&Session> {
        self.open.iter().find(|session| session.id == *id)
    }

    pub fn mood_of(&self, session: &Session) -> Mood {
        self.requests
            .first_of(&session.id)
            .map_or(session.mood, |waiting| waiting.request.mood())
    }

    /// The ones that wait for the user go first, in the order they asked.
    pub fn in_order(&self) -> Vec<&Session> {
        let mut sessions: Vec<&Session> = self.open.iter().collect();
        sessions.sort_by_key(|session| {
            (
                self.mood_of(session).rank(),
                self.requests.place_of(&session.id),
            )
        });
        sessions
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    pub fn seen(&mut self, id: &SessionId, now: Timestamp) {
        for session in &mut self.open {
            if session.id == *id && session.mood == Mood::Finished {
                session.turn(Mood::Resting, now);
            }
        }
    }

    /// `limit_is_back` is when the limit starts again, if it is known.
    pub fn rest(&mut self, now: Timestamp, limit_is_back: Option<Timestamp>) {
        for session in &mut self.open {
            let is_over = match session.mood {
                Mood::Finished => now.elapsed_since(session.since) >= FINISHED_LASTS,
                Mood::OutOfLimit => {
                    limit_is_back.is_some_and(|back| back <= now && back > session.since)
                }
                _ => false,
            };
            if is_over {
                session.turn(Mood::Resting, now);
            }
        }
    }
}

const fn begins(news: &News) -> bool {
    matches!(news, News::Prompted { .. } | News::Started)
}

const fn is_before(at: u64, known: u64) -> bool {
    at < known && known - at < LATEST_MILLISECONDS
}

fn shortened(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim_end();
    if line.chars().count() <= LONGEST_NAME {
        return line.to_owned();
    }
    let kept: String = line.chars().take(LONGEST_NAME - 1).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::Permission;

    fn report(session: &str, folder: &str, second: u64, news: News) -> Report {
        Report {
            session: SessionId::new(session),
            folder: folder.to_owned(),
            place: Place::Terminal,
            process: Some(7),
            title: None,
            at_milliseconds: second * 1000,
            news,
        }
    }

    fn prompted(line: &str) -> News {
        News::Prompted {
            first_line: line.to_owned(),
        }
    }

    fn finished(goes_on: bool) -> News {
        News::Finished {
            answer: "Done.".to_owned(),
            goes_on,
        }
    }

    fn command() -> Request {
        Request::Permission(Permission::RunCommand {
            command: "npm test".to_owned(),
            leaves_the_sandbox: false,
        })
    }

    fn mood(sessions: &Sessions, id: &str) -> Option<Mood> {
        let session = sessions.get(&SessionId::new(id))?;
        Some(sessions.mood_of(session))
    }

    fn order(sessions: &Sessions) -> Vec<&str> {
        let in_order = sessions.in_order();
        in_order
            .into_iter()
            .map(|session| session.id.as_str())
            .collect()
    }

    #[test]
    fn a_turn_goes_from_work_to_rest() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 1, News::Started));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Resting));
        sessions.hear(report("a", "C:/shop", 2, prompted("Fix the login")));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
        let told = sessions.hear(report("a", "C:/shop", 9, finished(false)));
        assert_eq!(told, Some(Event::Finished(SessionId::new("a"))));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Finished));
        sessions.rest(Timestamp::from_unix_seconds(9 + 299), None);
        assert_eq!(mood(&sessions, "a"), Some(Mood::Finished));
        sessions.rest(Timestamp::from_unix_seconds(9 + 300), None);
        assert_eq!(mood(&sessions, "a"), Some(Mood::Resting));
    }

    #[test]
    fn a_session_with_tasks_in_the_background_has_not_finished() {
        let mut sessions = Sessions::default();
        let told = sessions.hear(report("a", "C:/shop", 1, finished(true)));
        assert_eq!(told, None);
        assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
    }

    #[test]
    fn a_late_report_of_work_does_not_wake_a_finished_session() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 5, finished(false)));
        sessions.hear(report(
            "a",
            "C:/shop",
            4,
            News::Doing(Doing::RunningACommand),
        ));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Finished));
    }

    #[test]
    fn a_late_end_of_a_turn_does_not_stop_the_next_one() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 5, prompted("And now the tests")));
        for news in [finished(false), News::Stopped, News::ReachedTheLimit] {
            assert_eq!(sessions.hear(report("a", "C:/shop", 4, news)), None);
            assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
        }
    }

    #[test]
    fn a_late_end_does_not_close_a_session_that_goes_on() {
        let mut sessions = Sessions::default();
        let doing = News::Doing(Doing::RunningACommand);
        sessions.ask(RequestId(1), report("a", "C:/shop", 5, doing), command());
        sessions.hear(report("a", "C:/shop", 4, News::Ended));
        assert!(sessions.requests.has(RequestId(1)));
        sessions.hear(report("a", "C:/shop", 6, News::Ended));
        assert!(sessions.is_empty() && sessions.requests.is_empty());
    }

    #[test]
    fn one_that_ended_only_comes_back_when_it_starts_again() {
        let mut sessions = Sessions::default();
        let doing = || News::Doing(Doing::RunningACommand);
        sessions.hear(report("a", "C:/shop", 5, News::Ended));
        sessions.hear(report("a", "C:/shop", 4, News::Started));
        sessions.hear(report("a", "C:/shop", 6, doing()));
        sessions.was_open(report("a", "C:/shop", 1, News::Started));
        assert!(!sessions.ask(RequestId(1), report("a", "C:/shop", 4, doing()), command()));
        assert!(sessions.is_empty() && sessions.requests.is_empty());
        sessions.hear(report("a", "C:/shop", 7, News::Started));
        sessions.hear(report("a", "C:/shop", 8, doing()));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
    }

    #[test]
    fn a_late_request_waits_all_the_same() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 5, prompted("x")));
        let doing = News::Doing(Doing::RunningACommand);
        assert!(sessions.ask(RequestId(1), report("a", "C:/shop", 4, doing), command()));
        assert_eq!(mood(&sessions, "a"), Some(Mood::WantsPermission));
    }

    #[test]
    fn a_late_report_still_gives_the_name() {
        let mut sessions = Sessions::default();
        let doing = News::Doing(Doing::RunningACommand);
        sessions.hear(report("a", "C:/shop", 5, doing));
        sessions.hear(report("a", "C:/shop", 4, prompted("Fix the login")));
        let session = sessions.get(&SessionId::new("a")).expect("open");
        assert_eq!(session.name(), "Fix the login");
        assert_eq!(session.doing, Doing::RunningACommand);
    }

    #[test]
    fn a_clock_set_back_does_not_silence_a_session() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 5000, prompted("x")));
        sessions.hear(report("a", "C:/shop", 1400, finished(false)));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Finished));
    }

    #[test]
    fn what_was_open_before_the_bar_does_not_change_what_is_known() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 9000, finished(false)));
        let mut before = report("a", "C:/shop", 1, prompted(""));
        before.title = Some("Login".to_owned());
        sessions.was_open(before);
        assert_eq!(mood(&sessions, "a"), Some(Mood::Finished));
        let session = sessions.get(&SessionId::new("a")).expect("open");
        assert_eq!(session.name(), "Login");
        sessions.was_open(report("b", "C:/shop", 1, prompted("")));
        assert_eq!(mood(&sessions, "b"), Some(Mood::Working));
    }

    #[test]
    fn a_request_changes_the_mood_only_while_it_waits() {
        let mut sessions = Sessions::default();
        let doing = News::Doing(Doing::RunningACommand);
        sessions.ask(RequestId(1), report("a", "C:/shop", 1, doing), command());
        assert_eq!(mood(&sessions, "a"), Some(Mood::WantsPermission));
        sessions.requests.remove(RequestId(1), Instant::now());
        assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
    }

    #[test]
    fn the_ones_that_wait_go_first_in_the_order_they_asked() {
        let mut sessions = Sessions::default();
        for id in ["rests", "works", "second", "first", "done"] {
            sessions.hear(report(id, "C:/shop", 1, News::Started));
        }
        sessions.hear(report("works", "C:/shop", 2, prompted("x")));
        sessions.hear(report("done", "C:/shop", 2, finished(false)));
        for (number, id) in [(1, "first"), (2, "second")] {
            let doing = News::Doing(Doing::RunningACommand);
            sessions.ask(
                RequestId(number),
                report(id, "C:/shop", 3, doing),
                command(),
            );
        }
        assert_eq!(
            order(&sessions),
            ["first", "second", "done", "works", "rests"]
        );
    }

    #[test]
    fn sessions_of_a_project_look_alike_and_a_free_look_is_used_again() {
        let mut sessions = Sessions::default();
        let look = |sessions: &Sessions, id: &str| {
            sessions
                .get(&SessionId::new(id))
                .map(|session| sessions.look_of(session))
        };
        sessions.hear(report("a", "C:/shop", 1, News::Started));
        sessions.hear(report("b", "C:/docs", 1, News::Started));
        sessions.hear(report("c", "C:/shop/.claude/worktrees/x", 1, News::Started));
        assert_eq!(look(&sessions, "a"), Some(0));
        assert_eq!(look(&sessions, "b"), Some(1));
        assert_eq!(look(&sessions, "c"), Some(0));
        sessions.hear(report("a", "C:/shop", 2, News::Ended));
        sessions.hear(report("c", "C:/shop", 2, News::Ended));
        sessions.hear(report("d", "C:/api", 3, News::Started));
        assert_eq!(look(&sessions, "b"), Some(1));
        assert_eq!(look(&sessions, "d"), Some(0));
    }

    #[test]
    fn a_session_is_called_by_its_title_then_its_first_prompt_then_its_folder() {
        let mut sessions = Sessions::default();
        let name = |sessions: &Sessions| {
            let session = sessions.get(&SessionId::new("a")).expect("open");
            session.name().to_owned()
        };
        sessions.hear(report("a", r"C:\work\shop", 1, News::Started));
        assert_eq!(name(&sessions), "shop");
        sessions.hear(report("a", "C:/shop", 2, prompted("Fix the login\nplease")));
        sessions.hear(report("a", "C:/shop", 3, prompted("And now the tests")));
        assert_eq!(name(&sessions), "Fix the login");
        let mut titled = report("a", "C:/shop", 4, News::Started);
        titled.title = Some("Login".to_owned());
        sessions.hear(titled);
        assert_eq!(name(&sessions), "Login");
        assert_eq!(shortened(&"a".repeat(80)).chars().count(), LONGEST_NAME);
    }

    #[test]
    fn one_taken_out_of_the_bar_comes_back_when_it_is_used() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 1, prompted("x")));
        sessions.put_away(&SessionId::new("a"));
        sessions.hear(report("a", "C:/shop", 2, News::Doing(Doing::Thinking)));
        assert!(sessions.is_empty());
        sessions.hear(report("a", "C:/shop", 3, prompted("y")));
        assert!(!sessions.is_empty());
    }

    #[test]
    fn a_closed_terminal_takes_its_requests_away() {
        let mut sessions = Sessions::default();
        let doing = News::Doing(Doing::RunningACommand);
        sessions.ask(RequestId(1), report("a", "C:/shop", 1, doing), command());
        sessions.process_ended(8, 2000);
        assert_eq!(sessions.requests.len(), 1);
        sessions.process_ended(7, 2000);
        assert!(sessions.is_empty());
        assert!(sessions.requests.is_empty());
    }

    #[test]
    fn what_a_closed_terminal_said_late_does_not_bring_its_session_back() {
        let mut sessions = Sessions::default();
        let doing = || News::Doing(Doing::RunningACommand);
        sessions.hear(report("a", "C:/shop", 1, prompted("x")));
        sessions.process_ended(7, 5000);
        sessions.hear(report("a", "C:/shop", 4, doing()));
        sessions.hear(report("a", "C:/shop", 4, prompted("y")));
        assert!(sessions.is_empty());
        sessions.hear(report("a", "C:/shop", 6, News::Started));
        sessions.hear(report("a", "C:/shop", 7, doing()));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Working));
    }

    #[test]
    fn only_what_arrives_in_order_is_news() {
        let mut sessions = Sessions::default();
        let prompted_at = |second| report("a", "C:/shop", second, prompted("x"));
        assert!(sessions.is_news(&prompted_at(5)));
        sessions.hear(prompted_at(5));
        assert!(!sessions.is_news(&prompted_at(4)));
        assert!(sessions.is_news(&prompted_at(6)));
        sessions.hear(report("a", "C:/shop", 7, News::Ended));
        assert!(!sessions.is_news(&prompted_at(6)));
        let doing = News::Doing(Doing::RunningACommand);
        assert!(!sessions.is_news(&report("a", "C:/shop", 8, doing)));
        assert!(sessions.is_news(&prompted_at(8)));
    }

    #[test]
    fn a_process_that_ends_leaves_a_session_that_goes_on_in_another() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 1, News::Started));
        let mut again = report("a", "C:/shop", 2, News::Started);
        again.process = Some(8);
        sessions.hear(again);
        sessions.process_ended(7, 3000);
        assert!(!sessions.is_empty());
    }

    #[test]
    fn an_older_end_does_not_take_the_place_of_the_last_one() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 9, News::Ended));
        sessions.hear(report("a", "C:/shop", 5, News::Ended));
        sessions.hear(report("a", "C:/shop", 7, News::Started));
        assert!(sessions.is_empty());
        sessions.hear(report("a", "C:/shop", 10, News::Started));
        assert!(!sessions.is_empty());
    }

    #[test]
    fn the_limit_ends_when_it_starts_again() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", "C:/shop", 1, News::ReachedTheLimit));
        let back = Timestamp::from_unix_seconds(100);
        sessions.rest(Timestamp::from_unix_seconds(99), Some(back));
        assert_eq!(mood(&sessions, "a"), Some(Mood::OutOfLimit));
        sessions.rest(back, Some(back));
        assert_eq!(mood(&sessions, "a"), Some(Mood::Resting));
    }
}
