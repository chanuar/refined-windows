use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use refined_windows_core::freshness::{Freshness, Reading, Source};
use refined_windows_core::scheduler::Scheduler;
use refined_windows_core::time::{Clock, SystemClock, Timestamp};
use refined_windows_core::usage::{Level, UsageLimits};
use refined_windows_net::WinHttpTransport;
use refined_windows_shell::Notifier;
use refined_windows_sources::codex::{CodexLimits, LimitsSource, SourcedLimits};
use refined_windows_sources::github::{GhCli, GitHubClient, GitHubSnapshot};
use refined_windows_sources::{claude, codex};

use crate::cache::{self, Cache};
use crate::kernel::{self, OwnedHandle, Woken};

const CODEX_EVERY: Duration = Duration::from_mins(5);
const CODEX_EVERY_WHEN_HIGH: Duration = Duration::from_mins(1);
const GITHUB_EVERY: Duration = Duration::from_mins(15);
const CLAUDE_EVERY: Duration = Duration::from_mins(1);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Update {
    Codex(Reading<UsageLimits>),
    CodexPlan(String),
    Claude(Reading<UsageLimits>),
    GitHub(Reading<GitHubSnapshot>),
    Failed(Source, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Codex,
    GitHub,
    Claude,
}

pub(crate) struct DataThread {
    stop: Arc<OwnedHandle>,
    handle: JoinHandle<()>,
}

impl DataThread {
    pub(crate) fn spawn(
        folder: PathBuf,
        notifier: Notifier,
        updates: Sender<Update>,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(kernel::manual_reset_event()?);
        let timer = kernel::waitable_timer()?;
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("data".to_owned())
            .spawn(move || {
                let outbox = Outbox { updates, notifier };
                Worker::new(folder, outbox).run(&thread_stop, &timer);
            })?;
        Ok(Self { stop, handle })
    }

    pub(crate) fn stop(self) {
        let _signaled = kernel::signal(&self.stop);
        let _joined = self.handle.join();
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
}

impl Worker {
    fn new(folder: PathBuf, outbox: Outbox) -> Self {
        let cache = Cache::load(&folder.join(cache::FILE_NAME));
        Self {
            folder,
            outbox,
            cache,
            scheduler: Scheduler::new(),
            github: None,
            claude_read_at: None,
        }
    }

    fn run(mut self, stop: &OwnedHandle, timer: &OwnedHandle) {
        let now = SystemClock.now();
        self.send_cached();
        self.schedule_first_runs(now);
        loop {
            for job in self.scheduler.take_due(SystemClock.now()) {
                self.run_job(job);
            }
            let Some(next) = self.scheduler.next_due() else {
                return;
            };
            if kernel::arm_at(timer, next).is_err() {
                return;
            }
            match kernel::wait_for_either(stop, timer) {
                Some(Woken::Second) => {}
                Some(Woken::First) | None => return,
            }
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
        let github_at = first_run(
            self.cache.github.as_ref(),
            Source::GitHub,
            GITHUB_EVERY,
            now,
        );
        self.scheduler.add(Job::Codex, CODEX_EVERY, codex_at);
        self.scheduler.add(Job::GitHub, GITHUB_EVERY, github_at);
        self.scheduler.add(Job::Claude, CLAUDE_EVERY, now);
    }

    fn run_job(&mut self, job: Job) {
        match job {
            Job::Codex => self.refresh_codex(),
            Job::GitHub => self.refresh_github(),
            Job::Claude => self.refresh_claude(),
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
                    self.outbox
                        .send(Update::Failed(Source::Codex, app_server_error.to_string()));
                }
            }
            Err(error) => self
                .outbox
                .send(Update::Failed(Source::Codex, error.to_string())),
        }
    }

    fn is_newer_than_cached_codex(&self, read_at: Timestamp) -> bool {
        self.cache
            .codex
            .as_ref()
            .is_none_or(|cached| read_at > cached.read_at)
    }

    fn accept_codex(&mut self, read: CodexLimits, read_at: Timestamp) {
        let CodexLimits { limits, plan } = read;
        let now = SystemClock.now();
        let every = if is_high(&limits, now) {
            CODEX_EVERY_WHEN_HIGH
        } else {
            CODEX_EVERY
        };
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
            match WinHttpTransport::new() {
                Ok(transport) => self.github = Some(GitHubClient::new(transport, GhCli)),
                Err(error) => {
                    self.outbox
                        .send(Update::Failed(Source::GitHub, error.to_string()));
                    return;
                }
            }
        }
        let Some(client) = self.github.as_mut() else {
            return;
        };
        match client.fetch(SystemClock.now()) {
            Ok(fetched) => {
                let reading = Reading::new(fetched.snapshot, SystemClock.now());
                self.cache.github = Some(reading.clone());
                self.save_cache();
                self.outbox.send(Update::GitHub(reading));
            }
            Err(error) => self
                .outbox
                .send(Update::Failed(Source::GitHub, error.to_string())),
        }
    }

    fn refresh_claude(&mut self) {
        let Some(reading) = claude::read_record(&self.folder.join(claude::RECORD_FILE_NAME)) else {
            return;
        };
        if self.claude_read_at != Some(reading.read_at) {
            self.claude_read_at = Some(reading.read_at);
            self.outbox.send(Update::Claude(reading));
        }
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
    fn an_expired_window_is_not_high() {
        let expired = UsageLimits {
            short: Some(window(95.0)),
            weekly: None,
        };
        assert!(!is_high(&expired, at(NOW + 7_200)));
    }
}
