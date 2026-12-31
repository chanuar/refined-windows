use std::time::{Duration, Instant};

use crate::claude::{Doing, Mood, News, Place, Report, Request, RequestId, SessionId, project_of};
use crate::claude_requests::Requests;
use crate::time::Timestamp;

const FINISHED_LASTS: Duration = Duration::from_mins(5);
const LONGEST_NAME: usize = 60;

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
    Asks(RequestId),
    Finished(SessionId),
}

/// The open sessions of Claude and what they wait for.
#[derive(Debug, Default)]
pub struct Sessions {
    open: Vec<Session>,
    pub requests: Requests,
    /// Taken out of the bar by the user until they are used again.
    put_away: Vec<SessionId>,
    projects: Vec<Option<String>>,
}

impl Sessions {
    pub fn hear(&mut self, report: Report) -> Option<Event> {
        let at = report.at();
        if report.news == News::Ended {
            self.forget(&report.session);
            self.put_away.retain(|id| *id != report.session);
            return None;
        }
        if matches!(report.news, News::Prompted { .. } | News::Started) {
            self.put_away.retain(|id| *id != report.session);
        }
        if self.put_away.contains(&report.session) {
            return None;
        }
        let is_stale = |session: &Session| {
            matches!(report.news, News::Doing(_)) && report.at_milliseconds < session.heard_at
        };
        let session = self.known(&report);
        if is_stale(session) {
            return None;
        }
        session.heard_at = session.heard_at.max(report.at_milliseconds);
        session.place = report.place;
        session.process = report.process.or(session.process);
        if let Some(title) = report.title.filter(|title| !title.trim().is_empty()) {
            session.title = Some(shortened(&title));
        }
        match report.news {
            News::Started | News::Ended => None,
            News::Prompted { first_line } => {
                if session.first_prompt.is_none() && !first_line.trim().is_empty() {
                    session.first_prompt = Some(shortened(&first_line));
                }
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

    pub fn ask(&mut self, id: RequestId, report: Report, request: Request) -> Event {
        self.put_away.retain(|known| *known != report.session);
        let session = report.session.clone();
        self.hear(report);
        self.requests.add(id, session, request);
        Event::Asks(id)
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

    pub fn process_ended(&mut self, process: u32) {
        let ended: Vec<SessionId> = self
            .open
            .iter()
            .filter(|session| session.process == Some(process))
            .map(|session| session.id.clone())
            .collect();
        for id in ended {
            self.forget(&id);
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
        Request::Permission(Permission::RunCommand("npm test".to_owned()))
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
        sessions.process_ended(8);
        assert_eq!(sessions.requests.len(), 1);
        sessions.process_ended(7);
        assert!(sessions.is_empty());
        assert!(sessions.requests.is_empty());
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
