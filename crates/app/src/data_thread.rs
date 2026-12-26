use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scheduler::Scheduler;
use refined_windows_core::time::{Clock, SystemClock, Timestamp};
use refined_windows_core::usage::{Level, UsageLimits};
use refined_windows_net::WinHttpTransport;
use refined_windows_shell::Notifier;
use refined_windows_sources::claude::ClaudeError;
use refined_windows_sources::codex::{CodexError, CodexLimits, LimitsSource, SourcedLimits};
use refined_windows_sources::github::{GhCli, GitHubClient, GitHubSnapshot};
use refined_windows_sources::{claude, codex};

use crate::cache::{self, Cache};
use crate::claude_usage;
use crate::failure::Cause;
use crate::kernel::{self, FolderWatch, OwnedHandle};

const CODEX_EVERY: Duration = Duration::from_mins(5);
const CODEX_EVERY_WHEN_HIGH: Duration = Duration::from_mins(1);
const GITHUB_EVERY: Duration = Duration::from_mins(15);
const CLAUDE_EVERY: Duration = Duration::from_mins(1);
const CLAUDE_USAGE_EVERY: Duration = Duration::from_mins(5);
const CLAUDE_USAGE_EVERY_WITH_PANEL: Duration = Duration::from_mins(1);
const CLAUDE_USAGE_FOLDER: &str = "claude-usage";
const GITHUB_RETRY_OFFLINE: Duration = Duration::from_mins(2);
const MISSING_TOOL_EVERY: Duration = Duration::from_hours(1);
const SESSION_READ_DEBOUNCE: Duration = Duration::from_secs(2);
const STOP_WAIT: Duration = Duration::from_secs(2);

const WOKEN_BY_TIMER: usize = 1;
const WOKEN_BY_DEMAND: usize = 2;
const WOKEN_BY_SESSIONS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Update {
    Codex(Reading<UsageLimits>),
    CodexPlan(String),
    Claude(Reading<UsageLimits>),
    GitHub(Reading<GitHubSnapshot>),
    Failed(Source, Cause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Codex,
    GitHub,
    Claude,
    ClaudeUsage,
}

pub(crate) struct Demand {
    limits_panel_open: AtomicBool,
    limits_shown: AtomicBool,
    github_shown: AtomicBool,
    changed: OwnedHandle,
}

impl Demand {
    pub(crate) fn new() -> std::io::Result<Self> {
        Ok(Self {
            limits_panel_open: AtomicBool::new(false),
            limits_shown: AtomicBool::new(true),
            github_shown: AtomicBool::new(true),
            changed: kernel::auto_reset_event()?,
        })
    }

    pub(crate) fn set_limits_panel_open(&self, open: bool) {
        self.store(&self.limits_panel_open, open);
    }

    pub(crate) fn set_shown(&self, limits: bool, github: bool) {
        self.store(&self.limits_shown, limits);
        self.store(&self.github_shown, github);
    }

    fn store(&self, flag: &AtomicBool, value: bool) {
        if flag.swap(value, Ordering::Relaxed) != value {
            let _signaled = kernel::signal(&self.changed);
        }
    }

    fn is_limits_panel_open(&self) -> bool {
        self.limits_panel_open.load(Ordering::Relaxed)
    }

    fn wants_limits(&self) -> bool {
        self.limits_shown.load(Ordering::Relaxed)
    }

    fn wants_github(&self) -> bool {
        self.github_shown.load(Ordering::Relaxed)
    }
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
        let thread_stop = Arc::clone(&stop);
        let (running, finished) = mpsc::channel();
        let _detached = thread::Builder::new()
            .name("data".to_owned())
            .spawn(move || {
                let _running: Sender<()> = running;
                let outbox = Outbox { updates, notifier };
                Worker::new(folder, outbox, demand).run(&thread_stop, &timer);
            })?;
        Ok(Self { stop, finished })
    }

    pub(crate) fn stop(self) {
        let _signaled = kernel::signal(&self.stop);
        let _ended = self.finished.recv_timeout(STOP_WAIT);
    }
}

struct Outbox {
    updates: Sender<Update>,
    notifier: Notifier,
}

impl Outbox {
    fn send(&self, update: Update) {
        if self.updates.send(update).is_ok() {
            self.notifier.notify();
        }
    }
}

struct Worker {
    folder: PathBuf,
    outbox: Outbox,
    cache: Cache,
    scheduler: Scheduler<Job>,
    github: Option<GitHubClient<WinHttpTransport, GhCli>>,
    claude_read_at: Option<Timestamp>,
    claude_usage_read_at: Option<Timestamp>,
    session_read_at: Option<Instant>,
    demand: Arc<Demand>,
    limits_wanted: bool,
    github_wanted: bool,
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
    fn new(folder: PathBuf, outbox: Outbox, demand: Arc<Demand>) -> Self {
        let cache = Cache::load(&folder.join(cache::FILE_NAME));
        Self {
            folder,
            outbox,
            cache,
            scheduler: Scheduler::new(),
            github: None,
            claude_read_at: None,
            claude_usage_read_at: None,
            session_read_at: None,
            limits_wanted: demand.wants_limits(),
            github_wanted: demand.wants_github(),
            demand,
        }
    }

    fn run(mut self, stop: &OwnedHandle, timer: &OwnedHandle) {
        let mut sessions = SessionWatch::start();
        let now = SystemClock.now();
        self.send_cached();
        self.schedule_first_runs(now);
        loop {
            for job in self.scheduler.take_due(SystemClock.now()) {
                self.run_job(job);
            }
            if let Some(watch) = &sessions {
                self.read_session_if_due(&watch.folder);
            }
            if !self.arm_next_wake(timer) {
                return;
            }
            let panel = &self.demand.changed;
            let woken = match &sessions {
                Some(watch) => kernel::wait_for_any(&[stop, timer, panel, &watch.changes]),
                None => kernel::wait_for_any(&[stop, timer, panel]),
            };
            match woken {
                Some(WOKEN_BY_TIMER) => {}
                Some(WOKEN_BY_DEMAND) => self.demand_changed(),
                Some(WOKEN_BY_SESSIONS) => {
                    if sessions
                        .as_ref()
                        .is_some_and(|watch| watch.changes.rearm().is_ok())
                    {
                        self.session_read_at
                            .get_or_insert_with(|| Instant::now() + SESSION_READ_DEBOUNCE);
                    } else {
                        sessions = None;
                    }
                }
                _ => return,
            }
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

    fn read_session_if_due(&mut self, folder: &Path) {
        if self.session_read_at.is_none_or(|at| Instant::now() < at) {
            return;
        }
        self.session_read_at = None;
        if !self.demand.wants_limits() {
            return;
        }
        if let Ok(session) = codex::read_newest_session(folder)
            && self.is_newer_than_cached_codex(session.recorded_at)
        {
            self.accept_codex(session.limits, session.recorded_at);
        }
    }

    fn send_cached(&self) {
        if let Some(reading) = &self.cache.codex {
            self.outbox.send(Update::Codex(reading.clone()));
        }
        if let Some(plan) = &self.cache.codex_plan {
            self.outbox.send(Update::CodexPlan(plan.clone()));
        }
        if let Some(reading) = &self.cache.github {
            self.outbox.send(Update::GitHub(reading.clone()));
        }
    }

    fn schedule_first_runs(&mut self, now: Timestamp) {
        let codex_at = first_run(self.cache.codex.as_ref(), Source::Codex, CODEX_EVERY, now);
        self.scheduler.add(Job::Codex, CODEX_EVERY, codex_at);
        self.scheduler.add(Job::GitHub, GITHUB_EVERY, now);
        self.scheduler.add(Job::Claude, CLAUDE_EVERY, now);
        self.scheduler
            .add(Job::ClaudeUsage, self.claude_usage_every(), now);
    }

    fn run_job(&mut self, job: Job) {
        let wanted = match job {
            Job::Codex | Job::Claude | Job::ClaudeUsage => self.demand.wants_limits(),
            Job::GitHub => self.demand.wants_github(),
        };
        if !wanted {
            return;
        }
        match job {
            Job::Codex => self.refresh_codex(),
            Job::GitHub => self.refresh_github(),
            Job::Claude => self.refresh_claude(),
            Job::ClaudeUsage => self.refresh_claude_usage(),
        }
    }

    fn refresh_codex(&mut self) {
        match codex::read_limits_with_fallback(SystemClock.now()) {
            Ok(SourcedLimits {
                limits,
                read_at,
                source: LimitsSource::AppServer,
            }) => self.accept_codex(limits, read_at),
            Ok(SourcedLimits {
                limits,
                read_at,
                source: LimitsSource::SessionFile { app_server_error },
            }) => {
                if self.is_newer_than_cached_codex(read_at) {
                    self.accept_codex(limits, read_at);
                } else {
                    self.fail(Source::Codex, Cause::from(&app_server_error));
                }
            }
            Err(error) => {
                if matches!(error, CodexError::NotInstalled) {
                    self.scheduler
                        .reschedule(Job::Codex, MISSING_TOOL_EVERY, SystemClock.now());
                }
                self.fail(Source::Codex, Cause::from(&error));
            }
        }
    }

    fn is_newer_than_cached_codex(&self, read_at: Timestamp) -> bool {
        self.cache
            .codex
            .as_ref()
            .is_none_or(|cached| read_at > cached.read_at)
    }

    fn demand_changed(&mut self) {
        let now = SystemClock.now();
        let limits = self.demand.wants_limits();
        let github = self.demand.wants_github();
        if limits && !self.limits_wanted {
            for job in [Job::Codex, Job::Claude, Job::ClaudeUsage] {
                self.scheduler.run_soon(job, now);
            }
        }
        if github && !self.github_wanted {
            self.scheduler.run_soon(Job::GitHub, now);
        }
        self.limits_wanted = limits;
        self.github_wanted = github;
        self.limits_panel_changed();
    }

    fn limits_panel_changed(&mut self) {
        let now = SystemClock.now();
        let high = self
            .cache
            .codex
            .as_ref()
            .is_some_and(|cached| is_high(&cached.value, now));
        self.scheduler
            .set_interval(Job::Codex, self.codex_every(high), now);
        let older_than_a_refresh = self
            .cache
            .codex
            .as_ref()
            .is_none_or(|cached| cached.age(now) >= CODEX_EVERY_WHEN_HIGH);
        if self.demand.is_limits_panel_open() && older_than_a_refresh {
            self.scheduler.run_soon(Job::Codex, now);
        }
        self.claude_usage_panel_changed(now);
    }

    fn claude_usage_panel_changed(&mut self, now: Timestamp) {
        self.scheduler
            .set_interval(Job::ClaudeUsage, self.claude_usage_every(), now);
        let older_than_a_refresh = self
            .claude_usage_read_at
            .is_none_or(|read_at| now.elapsed_since(read_at) >= CLAUDE_USAGE_EVERY_WITH_PANEL);
        if self.demand.is_limits_panel_open() && older_than_a_refresh {
            self.scheduler.run_soon(Job::ClaudeUsage, now);
        }
    }

    fn claude_usage_every(&self) -> Duration {
        if self.demand.is_limits_panel_open() {
            CLAUDE_USAGE_EVERY_WITH_PANEL
        } else {
            CLAUDE_USAGE_EVERY
        }
    }

    fn codex_every(&self, high: bool) -> Duration {
        if high || self.demand.is_limits_panel_open() {
            CODEX_EVERY_WHEN_HIGH
        } else {
            CODEX_EVERY
        }
    }

    fn accept_codex(&mut self, read: CodexLimits, read_at: Timestamp) {
        let CodexLimits { limits, plan } = read;
        let now = SystemClock.now();
        let every = self.codex_every(is_high(&limits, now));
        self.scheduler.set_interval(Job::Codex, every, now);
        let reading = Reading::new(limits, read_at);
        let plan = plan.map(|plan| plan.name().to_owned());
        self.cache.codex = Some(reading.clone());
        if plan.is_some() {
            self.cache.codex_plan.clone_from(&plan);
        }
        self.save_cache();
        self.outbox.send(Update::Codex(reading));
        if let Some(plan) = plan {
            self.outbox.send(Update::CodexPlan(plan));
        }
    }

    fn refresh_github(&mut self) {
        if self.github.is_none() {
            let Ok(transport) = WinHttpTransport::new() else {
                self.fail(Source::GitHub, Cause::Offline);
                return;
            };
            self.github = Some(GitHubClient::new(transport, GhCli));
        }
        let Some(client) = &self.github else {
            return;
        };
        let asked_at = SystemClock.now();
        match client.fetch(asked_at) {
            Ok(fetched) => {
                self.scheduler
                    .set_interval(Job::GitHub, GITHUB_EVERY, SystemClock.now());
                let reading = Reading::new(fetched.snapshot, asked_at);
                self.cache.github = Some(reading.clone());
                self.save_cache();
                self.outbox.send(Update::GitHub(reading));
            }
            Err(error) => {
                let cause = Cause::from(&error);
                let every = match cause {
                    Cause::NotInstalled => MISSING_TOOL_EVERY,
                    Cause::Offline => GITHUB_RETRY_OFFLINE,
                    _ => GITHUB_EVERY,
                };
                self.scheduler
                    .reschedule(Job::GitHub, every, SystemClock.now());
                self.fail(Source::GitHub, cause);
            }
        }
    }

    fn refresh_claude(&mut self) {
        if let Some(reading) = claude::read_record(&self.folder.join(claude::RECORD_FILE_NAME)) {
            self.offer_claude(reading);
        }
    }

    fn refresh_claude_usage(&mut self) {
        let Some(executable) = claude::locate_cli() else {
            self.scheduler
                .reschedule(Job::ClaudeUsage, MISSING_TOOL_EVERY, SystemClock.now());
            self.fail(Source::Claude, Cause::NotInstalled);
            return;
        };
        let working_folder = self.folder.join(CLAUDE_USAGE_FOLDER);
        match claude::read_usage(&executable, &working_folder, claude::USAGE_TIMEOUT) {
            Ok(report) => {
                let now = SystemClock.now();
                self.claude_usage_read_at = Some(now);
                self.scheduler
                    .set_interval(Job::ClaudeUsage, self.claude_usage_every(), now);
                let limits = claude_usage::usage_limits(&report, now);
                if limits.is_empty() {
                    self.fail(Source::Claude, Cause::NoLimits);
                } else {
                    self.offer_claude(Reading::new(limits, now));
                }
            }
            Err(error) => {
                if matches!(error, ClaudeError::UsageNotLocal) {
                    self.scheduler.remove(Job::ClaudeUsage);
                }
                self.fail(Source::Claude, Cause::from(&error));
            }
        }
    }

    fn offer_claude(&mut self, reading: Reading<UsageLimits>) {
        if is_newer(reading.read_at, self.claude_read_at) {
            self.claude_read_at = Some(reading.read_at);
            self.outbox.send(Update::Claude(reading));
        }
    }

    fn fail(&self, source: Source, cause: Cause) {
        self.outbox.send(Update::Failed(source, cause));
    }

    fn save_cache(&self) {
        let _saved = self.cache.save(&self.cache_path());
    }

    fn cache_path(&self) -> PathBuf {
        self.folder.join(cache::FILE_NAME)
    }
}

fn first_run<T>(
    cached: Option<&Reading<T>>,
    source: Source,
    every: Duration,
    now: Timestamp,
) -> Timestamp {
    match cached {
        Some(reading) if reading.freshness(source, now) == Freshness::Fresh => {
            reading.read_at.plus(every).max(now)
        }
        _ => now,
    }
}

fn is_newer(read_at: Timestamp, shown_at: Option<Timestamp>) -> bool {
    shown_at.is_none_or(|shown_at| read_at > shown_at)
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

    use super::*;

    const NOW: i64 = 1_900_000_000;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(seconds)
    }

    fn window(used: f64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite"),
            length: Duration::from_hours(5),
            resets_at: at(NOW + 3_600),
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
        assert!(is_newer(at(NOW), None));
        assert!(is_newer(at(NOW + 1), Some(at(NOW))));
        assert!(!is_newer(at(NOW), Some(at(NOW))));
        assert!(!is_newer(at(NOW - 300), Some(at(NOW))));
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
