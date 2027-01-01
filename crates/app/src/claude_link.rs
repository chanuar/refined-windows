use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use refined_windows_core::claude::{Answer, Place, Report, Request, RequestId, SessionId};
use refined_windows_core::claude_sessions::Session;
use refined_windows_core::claude_tasks::Failure;
use refined_windows_sources::claude::{locate_cli, read_message, read_open_sessions, write_answer};
use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
use windows::core::Result;

use crate::ancestors::is_run_by_the_app;
use crate::claude_folders::{self, Job};
use crate::claude_hooks;
use crate::claude_pipe::{Line, pipe_name};
use crate::claude_tasks::Places;
use crate::claude_terminal;
use crate::error_log::ErrorLog;
use crate::kernel::{self, OwnedHandle, manual_reset_event, signal, wait_for_any};
use crate::own_process;
use crate::unfinished::Unfinished;

const LOG_NAME: &str = "Claude sessions";
const APP_LINK: &str = "claude://claude.ai/epitaxy/";
/// The desktop app goes to the session when it is one of its own.
const APP_LINK_BY_ID: &str = "claude://resume?session=";
const APP_SESSION_PREFIX: &str = "local_";

pub(crate) enum Incoming {
    Told(Report),
    /// A session from before the bar started.
    WasOpen(Report),
    Asked {
        id: RequestId,
        report: Report,
        request: Request,
        reply: Reply,
    },
    /// It was answered in Claude, or its session ended.
    Withdrawn(RequestId),
    ProcessEnded(u32),
    HooksReady(bool),
    /// The ones known before the bar started.
    Folders(Vec<String>),
    Surveyed {
        places: Places,
        gone: Vec<String>,
    },
    Clones {
        asked: Vec<String>,
        /// The folder of each repository found.
        found: HashMap<String, String>,
        /// Folders the user had chosen.
        gone: Vec<String>,
    },
    /// The user chose a folder for a new session.
    Chosen {
        folder: String,
        failure: Option<Failure>,
    },
}

/// The hook that waits for an answer. Once this is gone it stops waiting, and without an answer only
/// Claude can ask for it.
pub(crate) struct Reply {
    answer: Arc<Mutex<Option<Vec<u8>>>>,
    given: Arc<OwnedHandle>,
}

impl Reply {
    pub(crate) fn send(self, answer: Answer) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(write_answer(answer));
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        let _signaled = signal(&self.given);
    }
}

#[cfg(test)]
impl Reply {
    /// With the answer that would go to the hook.
    pub(crate) fn heard_by() -> (Self, Arc<Mutex<Option<Vec<u8>>>>) {
        let answer = Arc::default();
        let given = Arc::new(manual_reset_event().expect("an event"));
        let reply = Self {
            answer: Arc::clone(&answer),
            given,
        };
        (reply, answer)
    }
}

/// What the sessions of Claude Code tell the bar while it runs.
pub(crate) struct ClaudeLink {
    stop: Arc<OwnedHandle>,
    incoming: Receiver<Incoming>,
    jobs: Sender<Job>,
}

impl ClaudeLink {
    pub(crate) fn start(
        log: ErrorLog,
        folders: PathBuf,
        unfinished: Unfinished,
        wake: impl Fn() + Clone + Send + Sync + 'static,
    ) -> Option<Self> {
        let started = Self::listen(&pipe_name(), log.clone(), wake.clone())
            .inspect_err(|error| log.write_aside(LOG_NAME, error.code()));
        let (link, teller, jobs) = started.ok()?;
        let about_folders = teller.clone();
        let _started = thread::Builder::new()
            .name("claude-folders".to_owned())
            .spawn(move || {
                let _until_it_ends = unfinished;
                claude_folders::attend(&folders, &jobs, move |incoming| {
                    about_folders.tell(incoming);
                });
            });
        let hooks = teller.clone();
        claude_hooks::apply_aside(true, log, None, move |are_ready| {
            hooks.tell(Incoming::HooksReady(are_ready));
        });
        let _started = thread::Builder::new()
            .name("claude-open-sessions".to_owned())
            .spawn(move || teller.tell_open_sessions());
        Some(link)
    }

    fn listen(
        name: &str,
        log: ErrorLog,
        wake: impl Fn() + Clone + Send + Sync + 'static,
    ) -> Result<(Self, Teller, Receiver<Job>)> {
        let stop = Arc::new(manual_reset_event()?);
        let (jobs, asked) = mpsc::channel();
        let (sender, incoming) = mpsc::channel();
        let teller = Teller {
            stop: Arc::clone(&stop),
            sender,
            wake: Arc::new(wake),
            watched: Arc::default(),
        };
        let first = Line::open(name, true)?;
        let (name, listener) = (name.to_owned(), teller.clone());
        thread::Builder::new()
            .name("claude-pipe".to_owned())
            .spawn(move || {
                if let Err(error) = listener.listen(&name, first) {
                    log.write(LOG_NAME, error.code());
                }
            })?;
        let link = Self {
            stop,
            incoming,
            jobs,
        };
        Ok((link, teller, asked))
    }

    pub(crate) fn ask(&self, job: Job) {
        let _its_thread_may_have_ended = self.jobs.send(job);
    }

    pub(crate) fn take(&self) -> impl Iterator<Item = Incoming> {
        self.incoming.try_iter()
    }
}

impl Drop for ClaudeLink {
    fn drop(&mut self) {
        let _signaled = signal(&self.stop);
    }
}

#[derive(Clone)]
struct Teller {
    stop: Arc<OwnedHandle>,
    sender: Sender<Incoming>,
    wake: Arc<dyn Fn() + Send + Sync>,
    watched: Arc<Mutex<HashSet<u32>>>,
}

impl Teller {
    fn tell(&self, incoming: Incoming) {
        if self.sender.send(incoming).is_ok() {
            (self.wake)();
        }
    }

    fn listen(&self, name: &str, first: Line) -> Result<()> {
        let mut line = first;
        let mut last_id = 0;
        while line.wait_for_a_hook(&self.stop)? {
            let next = Line::open(name, false)?;
            let hook = std::mem::replace(&mut line, next);
            last_id += 1;
            let (teller, id) = (self.clone(), RequestId(last_id));
            let _started = thread::Builder::new()
                .name("claude-hook".to_owned())
                .spawn(move || teller.attend(&hook, id));
        }
        Ok(())
    }

    fn attend(&self, hook: &Line, id: RequestId) {
        let Some((report, request)) = hook
            .read_line(&self.stop)
            .and_then(|line| read_message(&line))
        else {
            return;
        };
        let process = report.process;
        let Some(request) = request else {
            self.tell(Incoming::Told(report));
            return self.watch(process);
        };
        let Ok(given) = manual_reset_event().map(Arc::new) else {
            return;
        };
        let answer: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
        self.tell(Incoming::Asked {
            id,
            report,
            request,
            reply: Reply {
                answer: Arc::clone(&answer),
                given: Arc::clone(&given),
            },
        });
        self.watch(process);
        if hook.ends_before(&[self.stop.as_ref(), given.as_ref()]) {
            return self.tell(Incoming::Withdrawn(id));
        }
        let answer = answer.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(answer) = answer {
            let _the_hook_may_be_gone = hook.answer(&answer, &self.stop);
        }
    }

    /// A terminal that is closed ends its session without a word. The bar hears of the session
    /// first, because its process may be gone already.
    fn watch(&self, process: Option<u32>) {
        let Some(process) = process else {
            return;
        };
        let is_new = self.watched().insert(process);
        if !is_new {
            return;
        }
        let teller = self.clone();
        let started = thread::Builder::new()
            .name("claude-session".to_owned())
            .spawn(move || teller.wait_for_the_end_of(process));
        if started.is_err() {
            self.watched().remove(&process);
        }
    }

    fn wait_for_the_end_of(&self, process: u32) {
        let has_ended = match kernel::process(process) {
            Ok(session) => wait_for_any(&[self.stop.as_ref(), &session]) == Some(1),
            Err(error) => error.code() == ERROR_INVALID_PARAMETER.to_hresult(),
        };
        self.watched().remove(&process);
        if has_ended {
            self.tell(Incoming::ProcessEnded(process));
        }
    }

    fn watched(&self) -> std::sync::MutexGuard<'_, HashSet<u32>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell_open_sessions(&self) {
        for mut report in locate_cli().map_or_default(|claude| read_open_sessions(&claude)) {
            if report.process.is_some_and(is_run_by_the_app) {
                report.place = Place::App(None);
            }
            let process = report.process;
            self.tell(Incoming::WasOpen(report));
            self.watch(process);
        }
    }
}

pub(crate) fn open(session: &Session) {
    if let Some(link) = link_to(&session.place, &session.id) {
        return refined_windows_shell::launch(move || Some(link));
    }
    if let Some(process) = session.process {
        let _started = thread::Builder::new()
            .name("claude-window".to_owned())
            .spawn(move || claude_terminal::bring_to_front(process));
    }
}

fn link_to(place: &Place, id: &SessionId) -> Option<String> {
    let Place::App(name) = place else {
        return None;
    };
    let name = name.as_deref().filter(|name| {
        name.strip_prefix(APP_SESSION_PREFIX)
            .is_some_and(fits_in_a_link)
    });
    if let Some(name) = name {
        return Some(format!("{APP_LINK}{name}"));
    }
    let id = Some(id.as_str()).filter(|id| fits_in_a_link(id))?;
    Some(format!("{APP_LINK_BY_ID}{id}"))
}

/// Nothing else may come with it.
fn fits_in_a_link(id: &str) -> bool {
    let is_plain = |character: char| character.is_ascii_alphanumeric() || "-_".contains(character);
    !id.is_empty() && id.chars().all(is_plain)
}

pub(crate) fn close(process: u32) {
    let _started = thread::Builder::new()
        .name("claude-close".to_owned())
        .spawn(move || {
            own_process::succeeds([claude_terminal::CLOSE_COMMAND, &process.to_string()])
        });
}

#[cfg(test)]
mod tests {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::time::Duration;

    use refined_windows_core::claude::{Doing, News, Permission};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    struct Bar {
        link: ClaudeLink,
        teller: Teller,
        woken: Receiver<()>,
        name: String,
    }

    impl Bar {
        fn new(test: &str) -> Self {
            let name = format!(
                r"\\.\pipe\refined-windows-test-{test}-{}",
                std::process::id()
            );
            let (wake, woken) = mpsc::channel();
            let wake = Mutex::new(wake);
            let wake = Arc::new(move || {
                wake.lock().expect("alive").send(()).ok();
            });
            let log = ErrorLog::in_folder(&std::env::temp_dir());
            let (link, teller, _) =
                ClaudeLink::listen(&name, log, move || wake()).expect("listening");
            Self {
                link,
                teller,
                woken,
                name,
            }
        }

        fn hook(&self, event: &str) -> File {
            let mut pipe = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.name)
                .expect("the bar listens");
            let line = serde_json::json!({
                "caller": {"at_milliseconds": 1},
                "input": {
                    "session_id": "a",
                    "cwd": "C:/shop",
                    "hook_event_name": event,
                    "tool_name": "Bash",
                    "tool_input": {"command": "npm test"},
                },
            });
            writeln!(pipe, "{line}").expect("sent");
            pipe
        }

        fn next(&self) -> Incoming {
            self.woken.recv_timeout(PATIENCE).expect("told");
            self.link.take().next().expect("something new")
        }
    }

    #[test]
    fn what_a_hook_tells_arrives() {
        let bar = Bar::new("told");
        for _ in 0..3 {
            bar.hook("PreToolUse");
            let Incoming::Told(report) = bar.next() else {
                panic!("a report was expected");
            };
            assert_eq!(report.news, News::Doing(Doing::RunningACommand));
        }
    }

    #[test]
    fn an_answer_goes_back_to_its_own_hook() {
        let bar = Bar::new("answered");
        let mut first = bar.hook("PermissionRequest");
        let Incoming::Asked { reply, request, .. } = bar.next() else {
            panic!("a request was expected");
        };
        let command = Permission::RunCommand("npm test".to_owned());
        assert_eq!(request, Request::Permission(command));
        let second = bar.hook("PermissionRequest");
        let waiting = bar.next();
        assert!(matches!(waiting, Incoming::Asked { .. }));
        reply.send(Answer::Allow);
        let mut answer = String::new();
        first.read_to_string(&mut answer).expect("answered");
        assert_eq!(answer, "\"allow\"");
        drop(second);
        assert!(matches!(bar.next(), Incoming::Withdrawn(RequestId(2))));
    }

    #[test]
    fn a_request_that_nobody_will_answer_stops_waiting() {
        let bar = Bar::new("dropped");
        let mut hook = bar.hook("PermissionRequest");
        let Incoming::Asked { reply, .. } = bar.next() else {
            panic!("a request was expected");
        };
        drop(reply);
        let mut answer = String::new();
        hook.read_to_string(&mut answer).expect("the pipe ends");
        assert_eq!(answer, "");
    }

    #[test]
    fn a_process_that_is_gone_ends_its_session() {
        let bar = Bar::new("gone");
        let mut ended = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "exit"])
            .spawn()
            .expect("cmd.exe");
        let process = ended.id();
        ended.wait().expect("it ends");
        drop(ended);
        bar.teller.watch(Some(process));
        assert!(matches!(bar.next(), Incoming::ProcessEnded(id) if id == process));
        assert!(bar.teller.watched().is_empty());
    }

    #[test]
    fn a_bar_that_ends_leaves_the_answer_to_claude() {
        let bar = Bar::new("stopped");
        let mut hook = bar.hook("PermissionRequest");
        let waiting = bar.next();
        assert!(matches!(waiting, Incoming::Asked { .. }));
        drop(bar);
        let mut answer = String::new();
        hook.read_to_string(&mut answer).expect("the pipe ends");
        assert_eq!(answer, "");
    }

    #[test]
    fn only_the_name_of_a_session_goes_into_the_link() {
        let id = SessionId::new("0a1b-2c");
        let link = |name: Option<&str>| link_to(&Place::App(name.map(str::to_owned)), &id);
        let by_name = link(Some("local_7f"));
        assert_eq!(
            by_name.as_deref(),
            Some("claude://claude.ai/epitaxy/local_7f")
        );
        let by_id = Some("claude://resume?session=0a1b-2c".to_owned());
        assert_eq!(link(None), by_id);
        for other in ["local_", "remote_1", "local_1/../x", "local_1?q=x"] {
            assert_eq!(link(Some(other)), by_id, "{other}");
        }
        let strange = SessionId::new("0a&prompt=x");
        assert_eq!(link_to(&Place::App(None), &strange), None);
        assert_eq!(link_to(&Place::Terminal, &id), None);
    }
}
