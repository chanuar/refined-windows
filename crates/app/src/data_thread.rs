use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scheduler::Scheduler;
use refined_windows_core::session_limits::newer_session_reading;
use refined_windows_core::time::{Clock, SystemClock, Timestamp};
use refined_windows_core::usage::{Level, UsageLimits};
use refined_windows_core::version::Version;
use refined_windows_net::WinHttpTransport;
use refined_windows_shell::Notifier;
use refined_windows_sources::claude::{ClaudeError, UsageReport};
use refined_windows_sources::codex::{CodexError, CodexLimits, LimitsSource, SourcedLimits};
use refined_windows_sources::github::{GhCli, GitHubClient, GitHubSnapshot, latest_release};
use refined_windows_sources::gitlab::{GitLabClient, GitLabSnapshot, GlabCli};
use refined_windows_sources::{claude, codex};

use crate::app_updates::{self, ReleaseAnswer};
use crate::cache::{self, Cache};
use crate::claude_usage;
use crate::error_log::{ErrorLog, Incidents};
use crate::failure::{Cause, Failure};
use crate::kernel::{self, FolderWatch, OwnedHandle};
use crate::local_time::calendar_date;

const CODEX_EVERY: Duration = Duration::from_mins(5);
const CODEX_EVERY_WHEN_HIGH: Duration = Duration::from_mins(1);
const GITHUB_EVERY: Duration = Duration::from_mins(15);
const GITLAB_EVERY: Duration = Duration::from_mins(15);
const CLAUDE_EVERY: Duration = Duration::from_mins(1);
const CLAUDE_USAGE_EVERY: Duration = Duration::from_mins(5);
const CLAUDE_USAGE_EVERY_WITH_PANEL: Duration = Duration::from_mins(1);
const CLAUDE_USAGE_EVERY_WITHOUT_ANSWERS: Duration = Duration::from_mins(30);
const LIMITS_ANYWAY_AFTER: Duration = Duration::from_mins(15);
const SAME_LIMITS_SAVED_EVERY: Duration = Duration::from_mins(5);
const LIMITS_EVERY_UNSEEN: Duration = Duration::from_mins(20);
const MISSED_ANSWERS_ALLOWED: u32 = 3;
const CLAUDE_USAGE_FOLDER: &str = "claude-usage";
const GITHUB_RETRY_OFFLINE: Duration = Duration::from_mins(2);
/// Opening the panel asks again when what it shows is older than this.
const GITLAB_FRESH_IN_PANEL: Duration = Duration::from_mins(1);
const GITLAB_RETRY_OFFLINE: Duration = Duration::from_mins(5);
const RELEASE_EVERY: Duration = Duration::from_hours(6);
const RELEASE_RETRY: Duration = Duration::from_mins(30);
/// GitHub can answer before anyone reads that the app is checking.
const SHORTEST_CHECK: Duration = Duration::from_millis(700);
const MISSING_TOOL_EVERY: Duration = Duration::from_hours(1);
const SESSION_READ_DEBOUNCE: Duration = Duration::from_secs(10);
const SESSION_READ_DEBOUNCE_WITH_PANEL: Duration = Duration::from_secs(2);
const STOP_WAIT: Duration = Duration::from_secs(2);
const CACHE: &str = "Cache";
const UPDATES: &str = "Updates";

const WOKEN_BY_TIMER: usize = 1;
const WOKEN_BY_DEMAND: usize = 2;
const WOKEN_BY_ANSWER: usize = 3;
const WOKEN_BY_SESSIONS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Update {
    Codex(Reading<UsageLimits>),
    CodexPlan(Option<String>),
    Claude(Reading<UsageLimits>),
    GitHub(Reading<GitHubSnapshot>),
    GitHubAccountChanged,
    GitLab(Reading<GitLabSnapshot>),
    Release(ReleaseAnswer),
    Failed(Source, Cause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Codex,
    GitHub,
    GitHubAccount,
    GitLab,
    Claude,
    ClaudeUsage,
    Release,
}

type Client = GitHubClient<WinHttpTransport, GhCli>;

enum Answer {
    Codex(Result<SourcedLimits, CodexError>),
    GitHub(GitHubAnswer),
    GitHubAccount(Option<String>),
    GitLab(GitLabAnswer),
    ClaudeUsage(Result<UsageReport, ClaudeError>),
    Release(Result<Version, Failure>),
}

struct GitHubAnswer {
    client: Option<Client>,
    asked_at: Timestamp,
    outcome: Result<GitHubSnapshot, Failure>,
    account: Option<String>,
}

struct GitLabAnswer {
    client: GitLabClient<GlabCli>,
    asked_at: Timestamp,
    outcome: Result<GitLabSnapshot, Failure>,
}

struct Queries {
    running: Vec<Job>,
    sender: Sender<(Job, Answer)>,
    answers: Receiver<(Job, Answer)>,
    answered: Arc<OwnedHandle>,
}

impl Queries {
    fn new() -> std::io::Result<Self> {
        let (sender, answers) = mpsc::channel();
        Ok(Self {
            running: Vec::new(),
            sender,
            answers,
            answered: Arc::new(kernel::auto_reset_event()?),
        })
    }

    fn is_running(&self, job: Job) -> bool {
        self.running.contains(&job)
    }

    fn start(&mut self, job: Job, query: impl FnOnce() -> Answer + Send + 'static) {
        if self.is_running(job) {
            return;
        }
        let sender = self.sender.clone();
        let answered = Arc::clone(&self.answered);
        let started = thread::Builder::new()
            .name("query".to_owned())
            .spawn(move || {
                let _sent = sender.send((job, query()));
                let _signaled = kernel::signal(&answered);
            });
        if started.is_ok() {
            self.running.push(job);
        }
    }

    fn take_answers(&mut self) -> Vec<Answer> {
        let answers: Vec<(Job, Answer)> = self.answers.try_iter().collect();
        self.running
            .retain(|job| !answers.iter().any(|(answered, _)| answered == job));
        answers.into_iter().map(|(_, answer)| answer).collect()
    }
}

pub(crate) struct Demand {
    limits_panel_open: AtomicBool,
    gitlab_panel_open: AtomicBool,
    limits_shown: AtomicBool,
    github_shown: AtomicBool,
    gitlab_shown: AtomicBool,
    updates_wanted: AtomicBool,
    release_asked: AtomicBool,
    main_bar_seen: AtomicBool,
    changed: OwnedHandle,
}

impl Demand {
    pub(crate) fn new() -> std::io::Result<Self> {
        Ok(Self {
            limits_panel_open: AtomicBool::new(false),
            gitlab_panel_open: AtomicBool::new(false),
            limits_shown: AtomicBool::new(true),
            github_shown: AtomicBool::new(true),
            gitlab_shown: AtomicBool::new(true),
            updates_wanted: AtomicBool::new(true),
            release_asked: AtomicBool::new(false),
            main_bar_seen: AtomicBool::new(true),
            changed: kernel::auto_reset_event()?,
        })
    }

    pub(crate) fn set_limits_panel_open(&self, open: bool) {
        self.store(&self.limits_panel_open, open);
    }

    pub(crate) fn set_gitlab_panel_open(&self, open: bool) {
        self.store(&self.gitlab_panel_open, open);
    }

    pub(crate) fn set_shown(&self, limits: bool, github: bool, gitlab: bool) {
        self.store(&self.limits_shown, limits);
        self.store(&self.github_shown, github);
        self.store(&self.gitlab_shown, gitlab);
    }

    pub(crate) fn set_updates_wanted(&self, wanted: bool) {
        self.store(&self.updates_wanted, wanted);
    }

    pub(crate) fn ask_for_release(&self) {
        self.store(&self.release_asked, true);
    }

    /// Each reading starts a program, which is felt in the game that covers the bar.
    pub(crate) fn set_main_bar_seen(&self, seen: bool) {
        self.store(&self.main_bar_seen, seen);
    }

    /// The next readings were planned with the old time of the clock.
    pub(crate) fn clock_changed(&self) {
        let _signaled = kernel::signal(&self.changed);
    }

    fn store(&self, flag: &AtomicBool, value: bool) {
        if flag.swap(value, Ordering::Relaxed) != value {
            let _signaled = kernel::signal(&self.changed);
        }
    }

    fn is_limits_panel_open(&self) -> bool {
        self.limits_panel_open.load(Ordering::Relaxed)
    }

    fn seen(&self) -> Seen {
        Seen {
            limits: self.wants_limits(),
            github: self.wants_github(),
            gitlab: self.wants_gitlab(),
            gitlab_panel: self.gitlab_panel_open.load(Ordering::Relaxed),
            limits_panel: self.is_limits_panel_open(),
            updates: self.wants_updates(),
            main_bar: self.is_main_bar_seen(),
        }
    }

    fn is_main_bar_seen(&self) -> bool {
        self.main_bar_seen.load(Ordering::Relaxed)
    }

    fn wants_limits(&self) -> bool {
        self.limits_shown.load(Ordering::Relaxed)
    }

    fn wants_github(&self) -> bool {
        self.github_shown.load(Ordering::Relaxed)
    }

    fn wants_gitlab(&self) -> bool {
        self.gitlab_shown.load(Ordering::Relaxed)
    }

    fn wants_updates(&self) -> bool {
        self.updates_wanted.load(Ordering::Relaxed)
    }

    fn take_release_request(&self) -> bool {
        self.release_asked.swap(false, Ordering::Relaxed)
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each part of the bar is shown or hidden on its own"
)]
#[derive(Debug, Clone, Copy)]
struct Seen {
    limits: bool,
    github: bool,
    gitlab: bool,
    gitlab_panel: bool,
    limits_panel: bool,
    updates: bool,
    main_bar: bool,
}

pub(crate) struct DataThread {
    stop: Arc<OwnedHandle>,
    finished: Receiver<()>,
}

impl DataThread {
    pub(crate) fn spawn(
        folder: PathBuf,
        notifier: Notifier,
        updates: Sender<Update>,
        demand: Arc<Demand>,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(kernel::manual_reset_event()?);
        let timer = kernel::waitable_timer()?;
        let queries = Queries::new()?;
        let thread_stop = Arc::clone(&stop);
        let (running, finished) = mpsc::channel();
        let _detached = thread::Builder::new()
            .name("data".to_owned())
            .spawn(move || {
                let _running: Sender<()> = running;
                let outbox = Outbox {
                    updates,
                    wake: Box::new(move || {
                        let _woken = notifier.notify();
                    }),
                };
                Worker::new(folder, outbox, demand, queries).run(&thread_stop, &timer);
            })?;
        Ok(Self { stop, finished })
    }

    pub(crate) fn stop(self) {
        let _signaled = kernel::signal(&self.stop);
        refined_windows_sources::stop_children();
        let _ended = self.finished.recv_timeout(STOP_WAIT);
    }
}

struct Outbox {
    updates: Sender<Update>,
    wake: Box<dyn Fn() + Send>,
}

impl Outbox {
    fn send(&self, update: Update) {
        if self.updates.send(update).is_ok() {
            (self.wake)();
        }
    }
}

struct Worker {
    folder: PathBuf,
    outbox: Outbox,
    incidents: Incidents,
    cache: Cache,
    scheduler: Scheduler<Job>,
    queries: Queries,
    github: Option<Client>,
    /// Whether the data in the cache belongs to the account in use, and so may be shown.
    github_confirmed: bool,
    github_failure: Option<Cause>,
    gitlab: Option<GitLabClient<GlabCli>>,
    github_waits_for_bar: bool,
    gitlab_waits_for_bar: bool,
    gitlab_asked_at: Option<Timestamp>,
    /// When Codex itself answered, not its session files.
    codex_asked_at: Option<Timestamp>,
    limits_saved_at: Option<Timestamp>,
    claude_read_at: Option<Timestamp>,
    claude_usage_read_at: Option<Timestamp>,
    claude_usage_missed: u32,
    sessions: Option<SessionWatch>,
    session_read_at: Option<Instant>,
    demand: Arc<Demand>,
    seen: Seen,
}

struct SessionWatch {
    folder: PathBuf,
    changes: FolderWatch,
}

impl SessionWatch {
    fn start() -> Option<Self> {
        let folder = codex::sessions_folder().filter(|folder| folder.is_dir())?;
        let changes = FolderWatch::tree(&folder).ok()?;
        Some(Self { folder, changes })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NextWake {
    At(Timestamp),
    After(Duration),
}

fn next_wake(
    next_job: Timestamp,
    now: Timestamp,
    until_session_read: Option<Duration>,
) -> NextWake {
    match until_session_read {
        Some(delay) if delay < next_job.elapsed_since(now) => NextWake::After(delay),
        _ => NextWake::At(next_job),
    }
}

impl Worker {
    fn new(folder: PathBuf, outbox: Outbox, demand: Arc<Demand>, queries: Queries) -> Self {
        let cache = Cache::load(&folder.join(cache::FILE_NAME));
        Self {
            incidents: Incidents::new(ErrorLog::in_folder(&folder)),
            folder,
            outbox,
            claude_read_at: cache.claude.as_ref().map(|reading| reading.read_at),
            cache,
            scheduler: Scheduler::new(),
            queries,
            github: None,
            github_confirmed: false,
            github_failure: None,
            gitlab: None,
            github_waits_for_bar: false,
            gitlab_waits_for_bar: false,
            gitlab_asked_at: None,
            codex_asked_at: None,
            limits_saved_at: None,
            claude_usage_read_at: None,
            claude_usage_missed: 0,
            sessions: None,
            session_read_at: None,
            seen: demand.seen(),
            demand,
        }
    }

    fn run(mut self, stop: &OwnedHandle, timer: &OwnedHandle) {
        let now = SystemClock.now();
        self.send_cached();
        self.run_job(Job::GitHubAccount);
        self.schedule_first_runs(now);
        loop {
            for answer in self.queries.take_answers() {
                self.accept(answer);
            }
            for job in self.scheduler.take_due(SystemClock.now()) {
                self.run_job(job);
            }
            self.read_session_if_due();
            if !self.arm_next_wake(timer) {
                return;
            }
            let demand = &self.demand.changed;
            let answered = &*self.queries.answered;
            let woken = match &self.sessions {
                Some(watch) => {
                    kernel::wait_for_any(&[stop, timer, demand, answered, &watch.changes])
                }
                None => kernel::wait_for_any(&[stop, timer, demand, answered]),
            };
            match woken {
                Some(WOKEN_BY_TIMER | WOKEN_BY_ANSWER) => {}
                Some(WOKEN_BY_DEMAND) => self.demand_changed(),
                Some(WOKEN_BY_SESSIONS) => self.sessions_changed(),
                _ => return,
            }
        }
    }

    fn sessions_changed(&mut self) {
        if self
            .sessions
            .as_ref()
            .is_some_and(|watch| watch.changes.rearm().is_ok())
        {
            let debounce = if self.demand.is_limits_panel_open() {
                SESSION_READ_DEBOUNCE_WITH_PANEL
            } else {
                SESSION_READ_DEBOUNCE
            };
            self.session_read_at
                .get_or_insert_with(|| Instant::now() + debounce);
        } else {
            self.sessions = None;
            self.session_read_at = None;
        }
    }

    fn arm_next_wake(&self, timer: &OwnedHandle) -> bool {
        let Some(next_job) = self.scheduler.next_due() else {
            return false;
        };
        let until_session_read = self
            .session_read_at
            .map(|at| at.saturating_duration_since(Instant::now()));
        let armed = match next_wake(next_job, SystemClock.now(), until_session_read) {
            NextWake::At(at) => kernel::arm_at(timer, at),
            NextWake::After(delay) => kernel::arm_after(timer, delay),
        };
        armed.is_ok()
    }

    fn read_session_if_due(&mut self) {
        if self.session_read_at.is_none_or(|at| Instant::now() < at) {
            return;
        }
        self.session_read_at = None;
        let Some(watch) = self
            .sessions
            .as_ref()
            .filter(|_| self.demand.wants_limits())
        else {
            return;
        };
        if let Ok(session) = codex::read_newest_session(&watch.folder)
            && self.is_newer_than_cached_codex(session.recorded_at)
        {
            let plan = plan_name(&session.limits).or_else(|| self.cache.codex_plan.clone());
            self.accept_codex(session.limits.limits, plan, session.recorded_at);
        }
    }

    fn send_cached(&self) {
        if let Some(reading) = &self.cache.codex {
            self.outbox.send(Update::Codex(reading.clone()));
        }
        self.outbox
            .send(Update::CodexPlan(self.cache.codex_plan.clone()));
        if let Some(reading) = &self.cache.claude {
            self.outbox.send(Update::Claude(reading.clone()));
        }
    }

    fn check_github_account(&mut self) {
        if self.cache.github.is_some() {
            self.queries.start(Job::GitHubAccount, || {
                Answer::GitHubAccount(GhCli.account())
            });
        }
    }

    fn github_account_answered(&mut self, account: Option<&str>) {
        let (Some(account), Some(reading)) = (account, &self.cache.github) else {
            return;
        };
        let known = self.cache.github_account.as_ref();
        if !known
            .unwrap_or(&reading.value.login)
            .eq_ignore_ascii_case(account)
        {
            self.forget_github();
            self.github_confirmed = false;
            self.outbox.send(Update::GitHubAccountChanged);
        } else if !self.github_confirmed {
            self.github_confirmed = true;
            self.outbox.send(Update::GitHub(reading.clone()));
            if let Some(cause) = self.github_failure {
                self.show_failure(Source::GitHub, cause);
            }
        }
    }

    fn forget_github(&mut self) {
        self.cache.github = None;
        self.cache.github_account = None;
        self.save_cache();
    }

    fn schedule_first_runs(&mut self, now: Timestamp) {
        let codex_every = self.codex_every(self.is_codex_high(now));
        let codex_at = first_run(self.cache.codex.as_ref(), Source::Codex, codex_every, now);
        self.scheduler.add(Job::Codex, codex_every, codex_at);
        self.scheduler.add(Job::GitHub, GITHUB_EVERY, now);
        self.scheduler.add(Job::GitLab, GITLAB_EVERY, now);
        self.scheduler.add(Job::Claude, CLAUDE_EVERY, now);
        self.scheduler.add(Job::Release, RELEASE_EVERY, now);
        self.scheduler
            .add(Job::ClaudeUsage, self.claude_usage_every(), now);
    }

    fn run_job(&mut self, job: Job) {
        let wanted = match job {
            Job::Codex | Job::Claude | Job::ClaudeUsage => self.demand.wants_limits(),
            Job::GitHub | Job::GitHubAccount => self.demand.wants_github(),
            Job::GitLab => self.demand.wants_gitlab(),
            Job::Release => self.demand.wants_updates(),
        };
        if !wanted {
            return;
        }
        match job {
            Job::Codex if self.sessions_keep_codex_fresh(SystemClock.now()) => {}
            Job::Codex => self.ask_codex(),
            Job::GitHub if !self.demand.is_main_bar_seen() => self.github_waits_for_bar = true,
            Job::GitHub => self.ask_github(),
            Job::GitHubAccount => self.check_github_account(),
            Job::GitLab if !self.demand.is_main_bar_seen() => self.gitlab_waits_for_bar = true,
            Job::GitLab => self.ask_gitlab(),
            Job::Claude => self.refresh_claude(),
            Job::ClaudeUsage if self.sessions_keep_claude_fresh(SystemClock.now()) => {}
            Job::ClaudeUsage => self.ask_claude_usage(),
            Job::Release => self.ask_release(),
        }
    }

    fn accept(&mut self, answer: Answer) {
        match answer {
            Answer::Codex(outcome) => self.codex_answered(outcome),
            Answer::GitHub(answer) => self.github_answered(answer),
            Answer::GitHubAccount(account) => self.github_account_answered(account.as_deref()),
            Answer::GitLab(answer) => self.gitlab_answered(answer),
            Answer::ClaudeUsage(outcome) => self.claude_usage_answered(outcome),
            Answer::Release(outcome) => self.release_answered(outcome),
        }
    }

    /// While Codex works, its session files say the same without starting a program.
    fn sessions_keep_codex_fresh(&self, now: Timestamp) -> bool {
        let asked_lately = self
            .codex_asked_at
            .is_some_and(|at| now.elapsed_since(at) < LIMITS_ANYWAY_AFTER);
        let told_since = self
            .cache
            .codex
            .as_ref()
            .filter(|reading| Some(reading.read_at) > self.codex_asked_at)
            .is_some_and(|reading| reading.age(now) < CODEX_EVERY);
        asked_lately && told_since && !self.demand.is_limits_panel_open()
    }

    fn ask_codex(&mut self) {
        if self.sessions.is_none() {
            self.sessions = SessionWatch::start();
        }
        self.queries.start(Job::Codex, || {
            Answer::Codex(codex::read_limits_with_fallback(SystemClock.now()))
        });
    }

    fn codex_answered(&mut self, outcome: Result<SourcedLimits, CodexError>) {
        match outcome {
            Ok(SourcedLimits {
                limits,
                read_at,
                source: LimitsSource::AppServer,
            }) => {
                self.incidents.worked(name_of(Source::Codex));
                self.codex_asked_at = Some(read_at);
                let plan = plan_name(&limits);
                if self.is_newer_than_cached_codex(read_at) {
                    self.accept_codex(limits.limits, plan, read_at);
                } else {
                    self.keep_newer_codex(plan);
                }
            }
            Ok(SourcedLimits {
                limits,
                read_at,
                source: LimitsSource::SessionFile { app_server_error },
            }) => {
                let failure = Failure::of(&app_server_error);
                self.log(Source::Codex, &failure);
                if self.is_newer_than_cached_codex(read_at) {
                    let plan = plan_name(&limits).or_else(|| self.cache.codex_plan.clone());
                    self.accept_codex(limits.limits, plan, read_at);
                } else {
                    self.show_failure(Source::Codex, failure.cause);
                }
                // What Codex writes in its files is told by the watch of their folder.
                if failure.cause == Cause::NotInstalled && self.sessions.is_some() {
                    self.scheduler
                        .hold(Job::Codex, MISSING_TOOL_EVERY, SystemClock.now());
                }
            }
            Err(error) => {
                let now = SystemClock.now();
                if matches!(error, CodexError::NotInstalled) {
                    self.scheduler.hold(Job::Codex, MISSING_TOOL_EVERY, now);
                } else {
                    let every = self.codex_every(self.is_codex_high(now));
                    self.scheduler.set_interval(Job::Codex, every, now);
                }
                self.fail(Source::Codex, &Failure::of(&error));
            }
        }
    }

    fn keep_newer_codex(&mut self, plan: Option<String>) {
        let now = SystemClock.now();
        let every = self.codex_every(self.is_codex_high(now));
        self.scheduler.set_interval(Job::Codex, every, now);
        if plan.is_some() && plan != self.cache.codex_plan {
            self.cache.codex_plan.clone_from(&plan);
            self.save_cache();
            self.outbox.send(Update::CodexPlan(plan));
        }
    }

    fn is_newer_than_cached_codex(&self, read_at: Timestamp) -> bool {
        let shown_at = self.cache.codex.as_ref().map(|cached| cached.read_at);
        is_newer(read_at, shown_at, SystemClock.now())
    }

    fn is_codex_high(&self, now: Timestamp) -> bool {
        self.cache
            .codex
            .as_ref()
            .is_some_and(|cached| is_high(&cached.value, now))
    }

    fn demand_changed(&mut self) {
        let now = SystemClock.now();
        let seen = self.demand.seen();
        let before = std::mem::replace(&mut self.seen, seen);
        if seen.limits && !before.limits {
            for job in [Job::Codex, Job::Claude, Job::ClaudeUsage] {
                self.run_soon_unless_held(job, now);
            }
        }
        let github_waited = seen.main_bar && self.github_waits_for_bar;
        if seen.github && (!before.github || github_waited) {
            self.scheduler.run_soon(Job::GitHub, now);
        }
        if seen.github && !before.github && !self.github_confirmed {
            self.check_github_account();
        }
        let bar_is_back = seen.main_bar && self.gitlab_waits_for_bar;
        let opened = seen.gitlab_panel && !before.gitlab_panel;
        let looks_at_old_data = opened
            && self
                .gitlab_asked_at
                .is_some_and(|asked| now.elapsed_since(asked) >= GITLAB_FRESH_IN_PANEL);
        if seen.gitlab && (!before.gitlab || bar_is_back || looks_at_old_data) {
            self.scheduler.run_soon(Job::GitLab, now);
        }
        if self.demand.take_release_request() || (seen.updates && !before.updates) {
            self.ask_release();
        }
        if !seen.limits {
            self.sessions = None;
            self.session_read_at = None;
        }
        self.limits_panel_changed(seen.limits_panel && !before.limits_panel);
        if seen.main_bar && !before.main_bar {
            self.catch_up_with_limits(now);
        }
    }

    fn catch_up_with_limits(&mut self, now: Timestamp) {
        let codex_every = self.codex_every(self.is_codex_high(now));
        let codex = self.cache.codex.as_ref();
        if codex.is_some_and(|cached| cached.age(now) >= codex_every) {
            self.run_soon_unless_held(Job::Codex, now);
        }
        let claude_every = self.claude_usage_every();
        if self
            .claude_usage_read_at
            .is_some_and(|read_at| now.elapsed_since(read_at) >= claude_every)
        {
            self.run_soon_unless_held(Job::ClaudeUsage, now);
        }
    }

    fn run_soon_unless_held(&mut self, job: Job, now: Timestamp) {
        if !self.scheduler.is_held(job, now) {
            self.scheduler.run_soon(job, now);
        }
    }

    /// Only the user opening the panel looks again for a program that was missing.
    fn refresh_for_the_panel(&mut self, job: Job, has_just_opened: bool, now: Timestamp) {
        if has_just_opened {
            self.scheduler.run_soon(job, now);
        } else {
            self.run_soon_unless_held(job, now);
        }
    }

    fn limits_panel_changed(&mut self, has_just_opened: bool) {
        let now = SystemClock.now();
        let every = self.codex_every(self.is_codex_high(now));
        self.scheduler.set_interval(Job::Codex, every, now);
        let older_than_a_refresh = self
            .cache
            .codex
            .as_ref()
            .is_none_or(|cached| cached.age(now) >= CODEX_EVERY_WHEN_HIGH);
        if self.demand.is_limits_panel_open() && older_than_a_refresh {
            self.refresh_for_the_panel(Job::Codex, has_just_opened, now);
        }
        self.claude_usage_panel_changed(has_just_opened, now);
    }

    fn claude_usage_panel_changed(&mut self, has_just_opened: bool, now: Timestamp) {
        self.scheduler
            .set_interval(Job::ClaudeUsage, self.claude_usage_every(), now);
        let older_than_a_refresh = self
            .claude_usage_read_at
            .is_none_or(|read_at| now.elapsed_since(read_at) >= CLAUDE_USAGE_EVERY_WITH_PANEL);
        if self.demand.is_limits_panel_open() && older_than_a_refresh {
            self.refresh_for_the_panel(Job::ClaudeUsage, has_just_opened, now);
        }
    }

    /// Without an answer there is no way to know whether asking spends any usage.
    fn claude_usage_every(&self) -> Duration {
        if self.claude_usage_missed >= MISSED_ANSWERS_ALLOWED {
            CLAUDE_USAGE_EVERY_WITHOUT_ANSWERS
        } else if self.demand.is_limits_panel_open() {
            CLAUDE_USAGE_EVERY_WITH_PANEL
        } else if self.demand.is_main_bar_seen() {
            CLAUDE_USAGE_EVERY
        } else {
            LIMITS_EVERY_UNSEEN
        }
    }

    fn codex_every(&self, high: bool) -> Duration {
        if self.demand.is_limits_panel_open() {
            CODEX_EVERY_WHEN_HIGH
        } else if !self.demand.is_main_bar_seen() {
            LIMITS_EVERY_UNSEEN
        } else if high {
            CODEX_EVERY_WHEN_HIGH
        } else {
            CODEX_EVERY
        }
    }

    fn accept_codex(&mut self, limits: UsageLimits, plan: Option<String>, read_at: Timestamp) {
        let now = SystemClock.now();
        let every = self.codex_every(is_high(&limits, now));
        self.scheduler.set_interval(Job::Codex, every, now);
        let same = self.cache.codex_plan == plan
            && self
                .cache
                .codex
                .as_ref()
                .is_some_and(|known| known.value == limits);
        let reading = Reading::new(limits, read_at);
        self.cache.codex = Some(reading.clone());
        self.cache.codex_plan.clone_from(&plan);
        self.save_limits(same, now);
        self.outbox.send(Update::Codex(reading));
        self.outbox.send(Update::CodexPlan(plan));
    }

    fn ask_github(&mut self) {
        if self.queries.is_running(Job::GitHub) {
            return;
        }
        self.github_waits_for_bar = false;
        let client = self.github.take();
        let known = self
            .cache
            .github
            .as_ref()
            .map(|reading| reading.value.login.clone())
            .zip(self.cache.github_account.clone());
        self.queries.start(Job::GitHub, move || {
            Answer::GitHub(ask_github(client, SystemClock.now(), known))
        });
    }

    fn github_answered(&mut self, answer: GitHubAnswer) {
        self.github = answer.client;
        match answer.outcome {
            Ok(snapshot) => {
                self.incidents.worked(name_of(Source::GitHub));
                self.scheduler
                    .set_interval(Job::GitHub, GITHUB_EVERY, SystemClock.now());
                let reading = Reading::new(snapshot, answer.asked_at);
                self.cache.github = Some(reading.clone());
                self.cache.github_account = answer.account;
                self.github_confirmed = true;
                self.github_failure = None;
                self.save_cache();
                self.outbox.send(Update::GitHub(reading));
            }
            Err(failure) => {
                let cause = failure.cause;
                let every = match cause {
                    Cause::NotInstalled => MISSING_TOOL_EVERY,
                    Cause::Offline | Cause::Unreachable => GITHUB_RETRY_OFFLINE,
                    _ => GITHUB_EVERY,
                };
                self.scheduler
                    .reschedule(Job::GitHub, every, SystemClock.now());
                if cause == Cause::NotSignedIn && self.cache.github.is_some() {
                    self.forget_github();
                }
                self.github_failure = Some(cause);
                self.fail(Source::GitHub, &failure);
                self.check_github_account();
            }
        }
    }

    fn ask_gitlab(&mut self) {
        if self.queries.is_running(Job::GitLab) {
            return;
        }
        self.gitlab_waits_for_bar = false;
        let client = self.gitlab.take();
        self.queries.start(Job::GitLab, move || {
            Answer::GitLab(ask_gitlab(client, SystemClock.now()))
        });
    }

    /// What GitLab says about a company stays in memory, so none of it goes to the cache.
    fn gitlab_answered(&mut self, answer: GitLabAnswer) {
        self.gitlab = Some(answer.client);
        self.gitlab_asked_at = Some(answer.asked_at);
        let now = SystemClock.now();
        match answer.outcome {
            Ok(snapshot) => {
                self.incidents.worked(name_of(Source::GitLab));
                self.scheduler.set_interval(Job::GitLab, GITLAB_EVERY, now);
                let reading = Reading::new(snapshot, answer.asked_at);
                self.outbox.send(Update::GitLab(reading));
            }
            Err(failure) => {
                let every = match failure.cause {
                    Cause::NotInstalled => MISSING_TOOL_EVERY,
                    Cause::Unreachable => GITLAB_RETRY_OFFLINE,
                    _ => GITLAB_EVERY,
                };
                self.scheduler.reschedule(Job::GitLab, every, now);
                self.fail(Source::GitLab, &failure);
            }
        }
    }

    fn ask_release(&mut self) {
        self.queries.start(Job::Release, || {
            let started = Instant::now();
            let outcome = WinHttpTransport::new()
                .map_err(|error| Failure {
                    cause: Cause::Unreachable,
                    detail: error.to_string(),
                })
                .and_then(|transport| {
                    latest_release(&transport).map_err(|error| Failure::of(&error))
                });
            thread::sleep(SHORTEST_CHECK.saturating_sub(started.elapsed()));
            Answer::Release(outcome)
        });
    }

    fn release_answered(&mut self, outcome: Result<Version, Failure>) {
        let at = SystemClock.now();
        let every = if outcome.is_ok() {
            RELEASE_EVERY
        } else {
            RELEASE_RETRY
        };
        self.scheduler.reschedule(Job::Release, every, at);
        match &outcome {
            Ok(_) => self.incidents.worked(UPDATES),
            Err(failure) => self.incidents.failed(UPDATES, &failure.detail),
        }
        let announce = outcome
            .as_ref()
            .is_ok_and(|version| self.is_first_seen(*version));
        self.outbox.send(Update::Release(ReleaseAnswer {
            outcome: outcome.map_err(|failure| failure.cause),
            at,
            announce,
        }));
    }

    fn is_first_seen(&mut self, version: Version) -> bool {
        let name = Some(version.to_string());
        if !app_updates::is_newer(version) || self.cache.announced_release == name {
            return false;
        }
        self.cache.announced_release = name;
        self.save_cache();
        true
    }

    fn refresh_claude(&mut self) {
        if let Some(reading) = claude::read_record(&self.folder.join(claude::RECORD_FILE_NAME)) {
            self.offer_claude_session(reading);
        }
    }

    fn offer_claude_session(&mut self, reading: Reading<UsageLimits>) {
        let now = SystemClock.now();
        if reading.read_at <= now
            && is_newer(reading.read_at, self.claude_read_at, now)
            && let Some(reading) = newer_session_reading(self.cache.claude.as_ref(), reading)
        {
            self.offer_claude(reading);
        }
    }

    /// Asking starts a program of 150 MB. An idle session repeats what it knew, so it is asked
    /// now and then anyway.
    fn sessions_keep_claude_fresh(&self, now: Timestamp) -> bool {
        let asked_lately = self
            .claude_usage_read_at
            .is_some_and(|at| now.elapsed_since(at) < LIMITS_ANYWAY_AFTER);
        let told_since = self
            .cache
            .claude
            .as_ref()
            .filter(|reading| Some(reading.read_at) > self.claude_usage_read_at)
            .is_some_and(|reading| reading.age(now) < CLAUDE_USAGE_EVERY);
        asked_lately && told_since && !self.demand.is_limits_panel_open()
    }

    fn ask_claude_usage(&mut self) {
        let working_folder = self.folder.join(CLAUDE_USAGE_FOLDER);
        self.queries.start(Job::ClaudeUsage, move || {
            let outcome = claude::locate_cli()
                .ok_or(ClaudeError::CliNotFound)
                .and_then(|executable| {
                    claude::read_usage(&executable, &working_folder, claude::USAGE_TIMEOUT)
                });
            Answer::ClaudeUsage(outcome)
        });
    }

    fn claude_usage_answered(&mut self, outcome: Result<UsageReport, ClaudeError>) {
        let now = SystemClock.now();
        match outcome {
            Ok(report) => {
                self.claude_usage_read_at = Some(now);
                let limits = claude_usage::usage_limits(&report, now);
                if limits.is_empty() {
                    self.claude_usage_missed += 1;
                    self.scheduler
                        .reschedule(Job::ClaudeUsage, self.claude_usage_every(), now);
                    let detail = "answered without limits".to_owned();
                    self.fail(
                        Source::Claude,
                        &Failure {
                            cause: Cause::NoLimits,
                            detail,
                        },
                    );
                } else {
                    self.claude_usage_missed = 0;
                    self.scheduler
                        .set_interval(Job::ClaudeUsage, self.claude_usage_every(), now);
                    self.incidents.worked(name_of(Source::Claude));
                    self.offer_claude(Reading::new(limits, now));
                }
            }
            Err(error) => {
                match error {
                    ClaudeError::UsageNotLocal => self.scheduler.remove(Job::ClaudeUsage),
                    ClaudeError::CliNotFound => {
                        self.scheduler
                            .hold(Job::ClaudeUsage, MISSING_TOOL_EVERY, now);
                    }
                    _ => {
                        self.claude_usage_missed += 1;
                        self.scheduler
                            .reschedule(Job::ClaudeUsage, self.claude_usage_every(), now);
                    }
                }
                self.fail(Source::Claude, &Failure::of(&error));
            }
        }
    }

    fn offer_claude(&mut self, reading: Reading<UsageLimits>) {
        if is_newer(reading.read_at, self.claude_read_at, SystemClock.now()) {
            let known = self.cache.claude.replace(reading.clone());
            let same = known.is_some_and(|known| known.value == reading.value);
            self.claude_read_at = Some(reading.read_at);
            self.save_limits(same, SystemClock.now());
            self.outbox.send(Update::Claude(reading));
        }
    }

    fn fail(&mut self, source: Source, failure: &Failure) {
        self.log(source, failure);
        self.show_failure(source, failure.cause);
    }

    /// Nobody uses every service, so a missing program is not an error.
    fn log(&mut self, source: Source, failure: &Failure) {
        if failure.cause != Cause::NotInstalled {
            self.incidents.failed(name_of(source), &failure.detail);
        }
    }

    fn show_failure(&self, source: Source, cause: Cause) {
        self.outbox.send(Update::Failed(source, cause));
    }

    /// Readings that repeat what is saved come every few seconds while an agent works.
    fn save_limits(&mut self, same: bool, now: Timestamp) {
        let saved_lately = self
            .limits_saved_at
            .is_some_and(|at| now.elapsed_since(at) < SAME_LIMITS_SAVED_EVERY);
        if !(same && saved_lately) {
            self.limits_saved_at = Some(now);
            self.save_cache();
        }
    }

    fn save_cache(&mut self) {
        match self.cache.save(&self.cache_path()) {
            Ok(()) => self.incidents.worked(CACHE),
            Err(error) => self.incidents.failed(CACHE, error),
        }
    }

    fn cache_path(&self) -> PathBuf {
        self.folder.join(cache::FILE_NAME)
    }
}

/// `known` pairs the account of the last data with the name `gh` has for it.
fn ask_github(
    client: Option<Client>,
    asked_at: Timestamp,
    known: Option<(String, String)>,
) -> GitHubAnswer {
    let client = client.map_or_else(
        || WinHttpTransport::new().map(|transport| GitHubClient::new(transport, GhCli)),
        Ok,
    );
    let outcome = match &client {
        Ok(client) => client
            .fetch(asked_at, calendar_date(asked_at))
            .map_err(|error| Failure::of(&error)),
        Err(error) => Err(Failure {
            cause: Cause::Unreachable,
            detail: error.to_string(),
        }),
    };
    let account = outcome.as_ref().ok().and_then(|snapshot| {
        known
            .filter(|(login, _)| *login == snapshot.login)
            .map(|(_, account)| account)
            .or_else(|| GhCli.account())
    });
    GitHubAnswer {
        client: client.ok(),
        asked_at,
        outcome,
        account,
    }
}

fn ask_gitlab(client: Option<GitLabClient<GlabCli>>, asked_at: Timestamp) -> GitLabAnswer {
    let mut client = client.unwrap_or_else(|| GitLabClient::new(GlabCli));
    let outcome = client
        .fetch(asked_at, calendar_date)
        .map_err(|error| Failure::of(&error));
    GitLabAnswer {
        client,
        asked_at,
        outcome,
    }
}

const fn name_of(source: Source) -> &'static str {
    match source {
        Source::Codex => "Codex",
        Source::Claude => "Claude",
        Source::GitHub => "GitHub",
        Source::GitLab => "GitLab",
    }
}

fn plan_name(read: &CodexLimits) -> Option<String> {
    read.plan.as_ref().map(|plan| plan.name().to_owned())
}

fn first_run<T>(
    cached: Option<&Reading<T>>,
    source: Source,
    every: Duration,
    now: Timestamp,
) -> Timestamp {
    match cached {
        Some(reading) if reading.freshness(source, now) == Freshness::Fresh => {
            reading.read_at.plus(every).clamp(now, now.plus(every))
        }
        _ => now,
    }
}

fn is_newer(read_at: Timestamp, shown_at: Option<Timestamp>, now: Timestamp) -> bool {
    shown_at.is_none_or(|shown_at| read_at > shown_at || shown_at > now)
}

fn is_high(limits: &UsageLimits, now: Timestamp) -> bool {
    [limits.short, limits.weekly]
        .into_iter()
        .flatten()
        .any(|window| window.state_at(now).level() != Level::Normal)
}

#[cfg(test)]
mod tests {
    use refined_windows_core::usage::{Percent, UsageWindow};
    use refined_windows_sources::claude::ReportedWindow;

    use super::*;

    const NOW: i64 = 1_900_000_000;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(seconds)
    }

    fn window(used: f64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: Some(at(NOW + 3_600)),
        }
    }

    #[test]
    fn without_a_cache_the_first_run_is_now() {
        assert_eq!(
            first_run::<()>(None, Source::Codex, CODEX_EVERY, at(NOW)),
            at(NOW)
        );
    }

    #[test]
    fn a_fresh_cache_waits_for_the_next_interval() {
        let reading = Reading::new((), at(NOW - 60));
        assert_eq!(
            first_run(Some(&reading), Source::Codex, CODEX_EVERY, at(NOW)),
            at(NOW + 240)
        );
    }

    #[test]
    fn a_reading_from_the_future_waits_one_interval_at_most() {
        let reading = Reading::new((), at(NOW + 86_400));
        assert_eq!(
            first_run(Some(&reading), Source::Codex, CODEX_EVERY, at(NOW)),
            at(NOW + 300)
        );
    }

    fn worker(folder: &str, cache: &Cache) -> (Worker, Receiver<Update>) {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-{folder}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        cache.save(&folder.join(cache::FILE_NAME)).expect("seeded");
        let (updates, inbox) = mpsc::channel();
        let outbox = Outbox {
            updates,
            wake: Box::new(|| {}),
        };
        let demand = Arc::new(Demand::new().expect("demand"));
        let queries = Queries::new().expect("queries");
        (Worker::new(folder, outbox, demand, queries), inbox)
    }

    fn stored(worker: &Worker) -> Cache {
        Cache::load(&worker.cache_path())
    }

    fn failure(cause: Cause) -> Failure {
        Failure {
            cause,
            detail: format!("{cause:?}"),
        }
    }

    fn github_failed(cause: Cause) -> GitHubAnswer {
        GitHubAnswer {
            client: None,
            asked_at: at(NOW),
            outcome: Err(failure(cause)),
            account: None,
        }
    }

    fn with_github() -> Cache {
        Cache {
            github: Some(Reading::new(
                crate::account_view::tests::snapshot(&[]),
                at(NOW),
            )),
            ..Cache::default()
        }
    }

    #[test]
    fn gitlab_data_is_never_written_to_disk() {
        let (mut worker, inbox) = worker("gitlab", &with_github());
        let before = std::fs::read(worker.cache_path()).expect("seeded");
        worker.gitlab_answered(GitLabAnswer {
            client: GitLabClient::new(GlabCli),
            asked_at: at(NOW),
            outcome: Ok(crate::gitlab_view::tests::gitlab().value),
        });
        worker.save_cache();
        assert!(matches!(inbox.try_recv(), Ok(Update::GitLab(_))));
        assert_eq!(std::fs::read(worker.cache_path()).expect("saved"), before);
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn a_failure_goes_to_the_log_once_and_a_missing_program_never() {
        let (mut worker, _inbox) = worker("incidents", &Cache::default());
        for cause in [Cause::NotInstalled, Cause::Refused, Cause::Refused] {
            worker.gitlab_answered(GitLabAnswer {
                client: GitLabClient::new(GlabCli),
                asked_at: at(NOW),
                outcome: Err(failure(cause)),
            });
        }
        worker.gitlab_answered(GitLabAnswer {
            client: GitLabClient::new(GlabCli),
            asked_at: at(NOW),
            outcome: Ok(crate::gitlab_view::tests::gitlab().value),
        });
        assert_eq!(
            crate::error_log::tests::logged(&worker.folder),
            ["GitLab: Refused", "GitLab: works again"]
        );
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn a_new_version_is_announced_once_even_after_a_restart() {
        let (mut worker, inbox) = worker("release", &Cache::default());
        let newest = Version::parse("999.0.0").expect("version");
        let announced = |worker: &mut Worker| {
            worker.release_answered(Ok(newest));
            match inbox.try_recv() {
                Ok(Update::Release(answer)) => answer.announce,
                other => panic!("{other:?}"),
            }
        };
        assert!(announced(&mut worker));
        assert!(!announced(&mut worker));
        worker.cache = stored(&worker);
        assert!(!announced(&mut worker));
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn a_failed_check_for_updates_is_tried_again_sooner() {
        let (mut worker, _inbox) = worker("release-retry", &Cache::default());
        worker.scheduler = Scheduler::default();
        let now = SystemClock.now();
        worker.scheduler.add(Job::Release, RELEASE_EVERY, now);
        let this_one = Version::parse(app_updates::CURRENT).expect("version");
        for (outcome, wait) in [
            (Ok(this_one), RELEASE_EVERY),
            (Err(failure(Cause::Offline)), RELEASE_RETRY),
        ] {
            worker.release_answered(outcome);
            let due = worker.scheduler.next_due().expect("scheduled");
            let margin = due.elapsed_since(now).saturating_sub(wait);
            assert!(due.elapsed_since(now) >= wait && margin < Duration::from_mins(1));
        }
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn checks_turned_off_leave_only_those_asked_for() {
        let demand = Demand::new().expect("demand");
        demand.set_updates_wanted(false);
        assert!(!demand.seen().updates);
        assert!(!demand.take_release_request());
        demand.ask_for_release();
        assert!(demand.take_release_request());
        assert!(!demand.take_release_request());
    }

    #[test]
    fn only_opening_the_panel_looks_again_for_a_missing_program() {
        let (mut worker, _inbox) = worker("missing-program", &Cache::default());
        worker.scheduler = Scheduler::default();
        let now = SystemClock.now();
        let jobs = [Job::Codex, Job::ClaudeUsage];
        for job in jobs {
            worker.scheduler.add(job, CODEX_EVERY, now);
        }
        let mut asks_after = |change: &dyn Fn(&Demand)| {
            let now = SystemClock.now();
            for job in jobs {
                worker.scheduler.hold(job, MISSING_TOOL_EVERY, now);
            }
            change(&worker.demand);
            worker.demand_changed();
            worker.scheduler.take_due(SystemClock.now())
        };
        assert_eq!(
            asks_after(&|demand| demand.set_limits_panel_open(true)),
            jobs
        );
        for is_shown in [false, true] {
            assert_eq!(asks_after(&|demand| demand.set_main_bar_seen(is_shown)), []);
            let show = |demand: &Demand| demand.set_shown(is_shown, true, true);
            assert_eq!(asks_after(&show), []);
        }
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn opening_the_gitlab_panel_asks_again_only_when_its_data_is_old() {
        let (mut worker, _inbox) = worker("gitlab-panel", &Cache::default());
        let now = SystemClock.now();
        worker.scheduler = Scheduler::default();
        worker
            .scheduler
            .add(Job::GitLab, GITLAB_EVERY, now.plus(GITLAB_EVERY));
        let ago = |seconds: i64| Timestamp::from_unix_seconds(now.unix_seconds() - seconds);
        for (asked_at, asks) in [(ago(20), false), (ago(300), true)] {
            worker.gitlab_asked_at = Some(asked_at);
            worker.demand.set_gitlab_panel_open(true);
            worker.demand_changed();
            let due = worker.scheduler.take_due(SystemClock.now());
            assert_eq!(due.contains(&Job::GitLab), asks);
            worker.demand.set_gitlab_panel_open(false);
            worker.demand_changed();
            assert_eq!(worker.scheduler.take_due(SystemClock.now()), []);
        }
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn github_and_gitlab_wait_while_the_bar_is_covered() {
        let (mut worker, _inbox) = worker("bar-covered", &Cache::default());
        worker.demand.set_main_bar_seen(false);
        worker.demand_changed();
        worker.run_job(Job::GitLab);
        assert!(!worker.queries.is_running(Job::GitLab));
        assert!(worker.gitlab_waits_for_bar);
        worker.run_job(Job::GitHub);
        assert!(!worker.queries.is_running(Job::GitHub));
        assert!(worker.github_waits_for_bar);
        let _removed = std::fs::remove_dir_all(&worker.folder);
    }

    #[test]
    fn signing_out_of_github_forgets_its_data_on_disk_too() {
        let (mut worker, inbox) = worker("signed-out", &with_github());
        worker.github_answered(github_failed(Cause::NotSignedIn));
        assert_eq!(worker.cache.github, None);
        assert_eq!(stored(&worker).github, None);
        assert_eq!(
            inbox.try_iter().collect::<Vec<_>>(),
            [Update::Failed(Source::GitHub, Cause::NotSignedIn)]
        );
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn saved_github_data_waits_for_its_account() {
        let (mut worker, inbox) = worker("same-account", &with_github());
        let login = with_github().github.expect("seeded").value.login;
        worker.send_cached();
        worker.github_account_answered(None);
        assert!(
            !inbox
                .try_iter()
                .any(|sent| matches!(sent, Update::GitHub(_)))
        );
        worker.github_answered(github_failed(Cause::Offline));
        let _before = inbox.try_iter().count();
        worker.github_account_answered(Some(&login.to_uppercase()));
        worker.github_account_answered(Some(&login));
        let sent: Vec<Update> = inbox.try_iter().collect();
        assert!(matches!(
            sent[..],
            [
                Update::GitHub(_),
                Update::Failed(Source::GitHub, Cause::Offline)
            ]
        ));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn the_data_of_another_github_account_is_forgotten() {
        let (mut worker, inbox) = worker("other-account", &with_github());
        worker.github_account_answered(Some("someone-else"));
        assert_eq!(stored(&worker).github, None);
        assert_eq!(
            inbox.try_iter().collect::<Vec<_>>(),
            [Update::GitHubAccountChanged]
        );
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_renamed_github_account_keeps_its_data() {
        let renamed = Cache {
            github_account: Some("old-name".to_owned()),
            ..with_github()
        };
        let (mut worker, inbox) = worker("renamed-account", &renamed);
        worker.github_account_answered(Some("Old-Name"));
        assert!(stored(&worker).github.is_some());
        assert!(matches!(
            inbox.try_iter().collect::<Vec<_>>()[..],
            [Update::GitHub(_)]
        ));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_claude_record_from_the_future_is_ignored() {
        let (mut worker, inbox) = worker("future-record", &Cache::default());
        let limits = UsageLimits {
            short: Some(window(60.0)),
            weekly: None,
        };
        let now = SystemClock.now();
        worker.offer_claude_session(Reading::new(limits, now.plus(Duration::from_hours(1))));
        assert_eq!(inbox.try_iter().count(), 0);
        worker.offer_claude_session(Reading::new(limits, now));
        assert_eq!(inbox.try_iter().count(), 1);
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn usage_that_is_not_local_is_never_asked_again() {
        let (mut worker, inbox) = worker("not-local", &Cache::default());
        worker
            .scheduler
            .add(Job::ClaudeUsage, CLAUDE_USAGE_EVERY, at(NOW));
        worker.claude_usage_answered(Err(ClaudeError::UsageNotLocal));
        assert_eq!(worker.scheduler.next_due(), None);
        assert_eq!(
            inbox.try_iter().collect::<Vec<_>>(),
            [Update::Failed(Source::Claude, Cause::StoppedAsking)]
        );
        worker.demand.set_limits_panel_open(true);
        worker.demand_changed();
        assert_eq!(worker.scheduler.next_due(), None);
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn usage_without_answers_is_asked_less_often() {
        let (mut worker, _inbox) = worker("no-answers", &Cache::default());
        for _ in 0..MISSED_ANSWERS_ALLOWED {
            assert_eq!(worker.claude_usage_every(), CLAUDE_USAGE_EVERY);
            let timed_out = ClaudeError::CliTimedOut(claude::USAGE_TIMEOUT);
            worker.claude_usage_answered(Err(timed_out));
        }
        assert_eq!(
            worker.claude_usage_every(),
            CLAUDE_USAGE_EVERY_WITHOUT_ANSWERS
        );
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn usage_without_limits_is_asked_less_often_until_they_come() {
        let (mut worker, _inbox) = worker("no-limits", &Cache::default());
        let report = |used| UsageReport {
            session: used,
            week: None,
        };
        for _ in 0..MISSED_ANSWERS_ALLOWED {
            assert_eq!(worker.claude_usage_every(), CLAUDE_USAGE_EVERY);
            let now = SystemClock.now();
            worker
                .scheduler
                .add(Job::ClaudeUsage, CLAUDE_USAGE_EVERY, now);
            assert!(worker.scheduler.take_due(now).contains(&Job::ClaudeUsage));
            worker.claude_usage_answered(Ok(report(None)));
        }
        assert_eq!(
            worker.claude_usage_every(),
            CLAUDE_USAGE_EVERY_WITHOUT_ANSWERS
        );
        let long_after = CLAUDE_USAGE_EVERY_WITHOUT_ANSWERS.saturating_sub(CLAUDE_USAGE_EVERY);
        let due = worker
            .scheduler
            .take_due(SystemClock.now().plus(long_after));
        assert!(!due.contains(&Job::ClaudeUsage));
        worker.claude_usage_answered(Ok(report(Some(ReportedWindow {
            used: window(20.0).used,
            resets: None,
        }))));
        assert_eq!(worker.claude_usage_every(), CLAUDE_USAGE_EVERY);
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_missing_codex_with_a_session_is_looked_for_again_after_an_hour() {
        let (mut worker, _inbox) = worker("missing-codex", &Cache::default());
        worker.sessions = FolderWatch::tree(&worker.folder)
            .ok()
            .map(|changes| SessionWatch {
                folder: worker.folder.clone(),
                changes,
            });
        worker.scheduler = Scheduler::default();
        let now = SystemClock.now();
        worker.scheduler.add(Job::Codex, CODEX_EVERY, now);
        worker.codex_answered(Ok(SourcedLimits {
            limits: CodexLimits {
                limits: UsageLimits {
                    short: Some(window(20.0)),
                    weekly: None,
                },
                plan: None,
            },
            read_at: now,
            source: LimitsSource::SessionFile {
                app_server_error: CodexError::NotInstalled,
            },
        }));
        assert!(worker.cache.codex.is_some());
        assert!(worker.scheduler.is_held(Job::Codex, SystemClock.now()));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_covered_bar_reads_the_limits_less_often_and_catches_up_when_it_is_back() {
        let (mut worker, _inbox) = worker("covered-bar", &Cache::default());
        let now = SystemClock.now();
        let later = now.plus(Duration::from_hours(1));
        worker
            .scheduler
            .add(Job::ClaudeUsage, LIMITS_EVERY_UNSEEN, later);
        worker.demand.set_main_bar_seen(false);
        worker.demand_changed();
        assert_eq!(worker.claude_usage_every(), LIMITS_EVERY_UNSEEN);
        assert_eq!(worker.codex_every(true), LIMITS_EVERY_UNSEEN);
        let old = Timestamp::from_unix_seconds(now.unix_seconds() - 600);
        worker.claude_usage_read_at = Some(old);
        worker.demand.set_main_bar_seen(true);
        worker.demand_changed();
        assert_eq!(worker.claude_usage_every(), CLAUDE_USAGE_EVERY);
        assert_eq!(
            worker.scheduler.take_due(SystemClock.now()),
            [Job::ClaudeUsage]
        );
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn claude_is_not_asked_while_its_sessions_tell_the_limits() {
        let (mut worker, _inbox) = worker("sessions-tell", &Cache::default());
        let now = SystemClock.now();
        let ago = |seconds| Timestamp::from_unix_seconds(now.unix_seconds() - seconds);
        worker.cache.claude = Some(Reading::new(UsageLimits::default(), ago(60)));
        assert!(!worker.sessions_keep_claude_fresh(now));
        worker.claude_usage_read_at = Some(ago(400));
        assert!(worker.sessions_keep_claude_fresh(now));
        worker.demand.set_limits_panel_open(true);
        assert!(!worker.sessions_keep_claude_fresh(now));
        worker.demand.set_limits_panel_open(false);
        worker.claude_usage_read_at = Some(ago(901));
        assert!(!worker.sessions_keep_claude_fresh(now));
        worker.claude_usage_read_at = Some(ago(400));
        worker.cache.claude = Some(Reading::new(UsageLimits::default(), ago(400)));
        assert!(!worker.sessions_keep_claude_fresh(now));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn codex_is_not_started_while_its_sessions_tell_the_limits() {
        let (mut worker, _inbox) = worker("codex-sessions", &Cache::default());
        let now = SystemClock.now();
        let ago = |seconds| Timestamp::from_unix_seconds(now.unix_seconds() - seconds);
        worker.cache.codex = Some(Reading::new(UsageLimits::default(), ago(20)));
        assert!(!worker.sessions_keep_codex_fresh(now));
        worker.codex_asked_at = Some(ago(400));
        assert!(worker.sessions_keep_codex_fresh(now));
        worker.demand.set_limits_panel_open(true);
        assert!(!worker.sessions_keep_codex_fresh(now));
        worker.demand.set_limits_panel_open(false);
        worker.codex_asked_at = Some(ago(901));
        assert!(!worker.sessions_keep_codex_fresh(now));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_bar_covered_for_a_moment_starts_no_extra_reading() {
        let (mut worker, _inbox) = worker("covered-briefly", &Cache::default());
        let now = SystemClock.now();
        worker.scheduler.add(
            Job::ClaudeUsage,
            CLAUDE_USAGE_EVERY,
            now.plus(CLAUDE_USAGE_EVERY),
        );
        worker.claude_usage_read_at = Some(now);
        for seen in [false, true] {
            worker.demand.set_main_bar_seen(seen);
            worker.demand_changed();
        }
        assert_eq!(worker.scheduler.take_due(SystemClock.now()), [] as [Job; 0]);
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn an_open_limits_panel_is_kept_up_to_date_over_a_game() {
        let (worker, _inbox) = worker("panel-over-game", &Cache::default());
        worker.demand.set_main_bar_seen(false);
        worker.demand.set_limits_panel_open(true);
        assert_eq!(worker.claude_usage_every(), CLAUDE_USAGE_EVERY_WITH_PANEL);
        assert_eq!(worker.codex_every(false), CODEX_EVERY_WHEN_HIGH);
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn hidden_limits_stop_following_the_sessions() {
        let (mut worker, _inbox) = worker("hidden-limits", &Cache::default());
        worker.sessions = FolderWatch::tree(&worker.folder)
            .ok()
            .map(|changes| SessionWatch {
                folder: worker.folder.clone(),
                changes,
            });
        assert!(worker.sessions.is_some());
        worker.demand.set_shown(false, false, false);
        worker.demand_changed();
        assert!(worker.sessions.is_none());
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_failure_that_may_pass_keeps_the_github_data() {
        let (mut worker, _inbox) = worker("still-signed-in", &with_github());
        for cause in [
            Cause::Offline,
            Cause::NoAnswer,
            Cause::DidNotStart,
            Cause::NotInstalled,
            Cause::RateLimited,
            Cause::Refused,
        ] {
            worker.github_answered(github_failed(cause));
            assert!(worker.cache.github.is_some(), "{cause:?}");
        }
        assert!(stored(&worker).github.is_some());
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    fn app_server_answer(used: f64, read_at: Timestamp) -> SourcedLimits {
        SourcedLimits {
            limits: CodexLimits {
                limits: UsageLimits {
                    short: Some(window(used)),
                    weekly: None,
                },
                plan: None,
            },
            read_at,
            source: LimitsSource::AppServer,
        }
    }

    #[test]
    fn an_answer_older_than_the_session_reading_is_dropped() {
        let now = SystemClock.now().unix_seconds();
        let from_session = UsageLimits {
            short: Some(window(60.0)),
            weekly: None,
        };
        let (mut worker, inbox) = worker(
            "older-answer",
            &Cache {
                codex: Some(Reading::new(from_session, at(now - 5))),
                ..Cache::default()
            },
        );
        worker.codex_answered(Ok(app_server_answer(40.0, at(now - 10))));
        assert_eq!(
            worker.cache.codex,
            Some(Reading::new(from_session, at(now - 5)))
        );
        assert_eq!(inbox.try_iter().count(), 0);

        worker.codex_answered(Ok(app_server_answer(70.0, at(now - 1))));
        let shown = worker.cache.codex.as_ref().expect("a reading");
        assert_eq!(shown.read_at, at(now - 1));
        std::fs::remove_dir_all(&worker.folder).expect("cleanup");
    }

    #[test]
    fn a_slow_query_does_not_hold_back_the_others() {
        let mut queries = Queries::new().expect("queries");
        let (finish, wait) = mpsc::channel::<()>();
        queries.start(Job::ClaudeUsage, move || {
            wait.recv().ok();
            Answer::ClaudeUsage(Err(ClaudeError::CliNotFound))
        });
        queries.start(Job::ClaudeUsage, || unreachable!("already running"));
        queries.start(Job::Codex, || Answer::Codex(Err(CodexError::NotInstalled)));

        assert_eq!(kernel::wait_for_any(&[&*queries.answered]), Some(0));
        assert!(matches!(
            queries.take_answers().as_slice(),
            [Answer::Codex(_)]
        ));
        assert!(!queries.is_running(Job::Codex));
        assert!(queries.is_running(Job::ClaudeUsage));

        finish.send(()).expect("still waiting");
        assert_eq!(kernel::wait_for_any(&[&*queries.answered]), Some(0));
        assert_eq!(queries.take_answers().len(), 1);
        assert!(!queries.is_running(Job::ClaudeUsage));
    }

    #[test]
    fn a_stale_cache_runs_now() {
        let reading = Reading::new((), at(NOW - 3_600));
        assert_eq!(
            first_run(Some(&reading), Source::Codex, CODEX_EVERY, at(NOW)),
            at(NOW)
        );
    }

    #[test]
    fn usage_from_eighty_percent_counts_as_high() {
        let high = UsageLimits {
            short: Some(window(80.0)),
            weekly: Some(window(10.0)),
        };
        let low = UsageLimits {
            short: Some(window(79.0)),
            weekly: None,
        };
        assert!(is_high(&high, at(NOW)));
        assert!(!is_high(&low, at(NOW)));
    }

    #[test]
    fn a_pending_session_read_before_the_next_job_wakes_after_its_delay() {
        assert_eq!(
            next_wake(at(NOW + 60), at(NOW), Some(SESSION_READ_DEBOUNCE)),
            NextWake::After(SESSION_READ_DEBOUNCE)
        );
    }

    #[test]
    fn the_next_job_wins_when_it_is_sooner_or_nothing_is_pending() {
        assert_eq!(
            next_wake(at(NOW + 1), at(NOW), Some(SESSION_READ_DEBOUNCE)),
            NextWake::At(at(NOW + 1))
        );
        assert_eq!(
            next_wake(at(NOW - 5), at(NOW), Some(Duration::ZERO)),
            NextWake::At(at(NOW - 5))
        );
        assert_eq!(
            next_wake(at(NOW + 60), at(NOW), None),
            NextWake::At(at(NOW + 60))
        );
    }

    #[test]
    fn only_a_reading_newer_than_the_shown_one_replaces_it() {
        let now = at(NOW + 1);
        assert!(is_newer(at(NOW), None, now));
        assert!(is_newer(at(NOW + 1), Some(at(NOW)), now));
        assert!(!is_newer(at(NOW), Some(at(NOW)), now));
        assert!(!is_newer(at(NOW - 300), Some(at(NOW)), now));
        assert!(is_newer(at(NOW), Some(at(NOW + 7_200)), now));
    }

    #[test]
    fn an_expired_window_is_not_high() {
        let expired = UsageLimits {
            short: Some(window(95.0)),
            weekly: None,
        };
        assert!(!is_high(&expired, at(NOW + 7_200)));
    }
}
