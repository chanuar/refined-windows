use std::time::Duration;

use crate::time::Timestamp;

#[derive(Debug, Clone)]
pub struct Scheduler<J> {
    jobs: Vec<Job<J>>,
}

#[derive(Debug, Clone, Copy)]
struct Job<J> {
    id: J,
    every: Duration,
    next_at: Timestamp,
    held: Option<Hold>,
}

#[derive(Debug, Clone, Copy)]
struct Hold {
    until: Timestamp,
    wait: Duration,
}

impl<J> Job<J> {
    /// A clock that is set back does not make a hold longer.
    fn held_until(&mut self, now: Timestamp) -> Option<Timestamp> {
        let hold = self.held.as_mut()?;
        hold.until = hold.until.min(now.plus(hold.wait));
        (hold.until > now).then_some(hold.until)
    }
}

impl<J: Copy + PartialEq> Default for Scheduler<J> {
    fn default() -> Self {
        Self::new()
    }
}

impl<J: Copy + PartialEq> Scheduler<J> {
    pub const fn new() -> Self {
        Self { jobs: Vec::new() }
    }

    pub fn add(&mut self, id: J, every: Duration, first_at: Timestamp) {
        self.remove(id);
        self.jobs.push(Job {
            id,
            every,
            next_at: first_at,
            held: None,
        });
    }

    pub fn set_interval(&mut self, id: J, every: Duration, now: Timestamp) {
        if let Some(job) = self.job_mut(id) {
            job.every = every;
            let next_at = job.next_at.min(now.plus(every));
            job.next_at = job.held_until(now).unwrap_or(next_at);
        }
    }

    /// It waits this long even if its interval changes. Only `run_soon` ends the wait.
    pub fn hold(&mut self, id: J, wait: Duration, now: Timestamp) {
        if let Some(job) = self.job_mut(id) {
            let until = now.plus(wait);
            job.next_at = until;
            job.held = Some(Hold { until, wait });
        }
    }

    pub fn is_held(&self, id: J, now: Timestamp) -> bool {
        let job = self.jobs.iter().find(|job| job.id == id);
        job.and_then(|job| job.held)
            .is_some_and(|hold| hold.until > now)
    }

    pub fn reschedule(&mut self, id: J, every: Duration, now: Timestamp) {
        if let Some(job) = self.job_mut(id) {
            job.every = every;
            job.next_at = now.plus(every);
            job.held = None;
        }
    }

    pub fn run_soon(&mut self, id: J, now: Timestamp) {
        if let Some(job) = self.job_mut(id) {
            job.next_at = now;
            job.held = None;
        }
    }

    pub fn remove(&mut self, id: J) {
        self.jobs.retain(|job| job.id != id);
    }

    pub fn next_due(&self) -> Option<Timestamp> {
        self.jobs.iter().map(|job| job.next_at).min()
    }

    pub fn take_due(&mut self, now: Timestamp) -> Vec<J> {
        let mut due = Vec::new();
        for job in &mut self.jobs {
            let next_at = job.next_at.min(now.plus(job.every));
            job.next_at = job.held_until(now).unwrap_or(next_at);
            if job.next_at <= now {
                due.push(job.id);
                job.held = None;
                job.next_at = now.plus(job.every);
            }
        }
        due
    }

    fn job_mut(&mut self, id: J) -> Option<&mut Job<J>> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Task {
        Fast,
        Slow,
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix_seconds(seconds)
    }

    fn scheduler() -> Scheduler<Task> {
        let mut scheduler = Scheduler::new();
        scheduler.add(Task::Fast, Duration::from_mins(1), at(100));
        scheduler.add(Task::Slow, Duration::from_mins(15), at(400));
        scheduler
    }

    #[test]
    fn reschedule_can_push_a_job_later() {
        let start = Timestamp::from_unix_seconds(1_000);
        let mut scheduler = Scheduler::new();
        scheduler.add('a', Duration::from_secs(60), start);
        scheduler.reschedule('a', Duration::from_secs(3_600), start);
        assert_eq!(
            scheduler.next_due(),
            Some(start.plus(Duration::from_secs(3_600)))
        );
        assert_eq!(
            scheduler.take_due(start.plus(Duration::from_secs(60))),
            Vec::<char>::new()
        );
    }

    #[test]
    fn a_held_job_waits_whatever_its_interval_is() {
        let hour = Duration::from_hours(1);
        let mut scheduler = scheduler();
        scheduler.hold(Task::Fast, hour, at(100));
        scheduler.set_interval(Task::Fast, Duration::from_secs(5), at(200));
        assert!(scheduler.is_held(Task::Fast, at(3_699)));
        assert!(!scheduler.take_due(at(3_699)).contains(&Task::Fast));
        assert!(scheduler.take_due(at(3_700)).contains(&Task::Fast));
        assert!(!scheduler.is_held(Task::Fast, at(3_700)));
        assert!(scheduler.take_due(at(3_705)).contains(&Task::Fast));
    }

    #[test]
    fn a_held_job_runs_when_it_is_asked_for() {
        let mut scheduler = scheduler();
        scheduler.hold(Task::Fast, Duration::from_hours(1), at(100));
        scheduler.run_soon(Task::Fast, at(200));
        assert_eq!(scheduler.take_due(at(200)), vec![Task::Fast]);
    }

    #[test]
    fn a_clock_set_back_does_not_make_a_hold_longer() {
        let mut scheduler = Scheduler::new();
        scheduler.add('a', Duration::from_secs(60), at(0));
        scheduler.hold('a', Duration::from_hours(1), at(100_000));
        assert_eq!(scheduler.take_due(at(1_000)), Vec::<char>::new());
        assert_eq!(scheduler.next_due(), Some(at(4_600)));
        scheduler.set_interval('a', Duration::from_secs(5), at(2_000));
        assert_eq!(scheduler.take_due(at(4_599)), Vec::<char>::new());
        assert_eq!(scheduler.take_due(at(4_600)), vec!['a']);
    }

    #[test]
    fn a_clock_set_back_delays_a_job_one_interval_at_most() {
        let mut scheduler = Scheduler::new();
        scheduler.add('a', Duration::from_secs(60), at(10_000));
        assert_eq!(scheduler.take_due(at(1_000)), Vec::<char>::new());
        assert_eq!(scheduler.next_due(), Some(at(1_060)));
    }

    #[test]
    fn an_empty_scheduler_has_nothing_due() {
        let mut empty: Scheduler<Task> = Scheduler::new();
        assert_eq!(empty.next_due(), None);
        assert_eq!(empty.take_due(at(1_000)), Vec::<Task>::new());
    }

    #[test]
    fn next_due_is_the_earliest_job() {
        assert_eq!(scheduler().next_due(), Some(at(100)));
    }

    #[test]
    fn nothing_runs_before_its_time() {
        assert_eq!(scheduler().take_due(at(99)), Vec::<Task>::new());
    }

    #[test]
    fn a_due_job_runs_once_and_is_rescheduled_from_now() {
        let mut scheduler = scheduler();
        assert_eq!(scheduler.take_due(at(100)), vec![Task::Fast]);
        assert_eq!(scheduler.take_due(at(100)), Vec::<Task>::new());
        assert_eq!(scheduler.next_due(), Some(at(160)));
    }

    #[test]
    fn after_a_long_sleep_each_job_runs_once_without_catching_up() {
        let mut scheduler = scheduler();
        assert_eq!(scheduler.take_due(at(10_000)), vec![Task::Fast, Task::Slow]);
        assert_eq!(scheduler.next_due(), Some(at(10_060)));
        assert_eq!(scheduler.take_due(at(10_059)), Vec::<Task>::new());
    }

    #[test]
    fn run_soon_makes_a_job_due_now() {
        let mut scheduler = scheduler();
        scheduler.run_soon(Task::Slow, at(50));
        assert_eq!(scheduler.take_due(at(50)), vec![Task::Slow]);
    }

    #[test]
    fn a_shorter_interval_brings_the_next_run_closer() {
        let mut scheduler = scheduler();
        scheduler.take_due(at(400));
        scheduler.set_interval(Task::Slow, Duration::from_mins(1), at(420));
        assert!(scheduler.take_due(at(480)).contains(&Task::Slow));
    }

    #[test]
    fn a_longer_interval_does_not_postpone_the_next_run() {
        let mut scheduler = scheduler();
        scheduler.set_interval(Task::Fast, Duration::from_mins(5), at(0));
        assert_eq!(scheduler.next_due(), Some(at(100)));
    }

    #[test]
    fn adding_a_job_again_replaces_it() {
        let mut scheduler = scheduler();
        scheduler.add(Task::Fast, Duration::from_mins(2), at(900));
        assert_eq!(scheduler.next_due(), Some(at(400)));
    }

    #[test]
    fn a_removed_job_never_runs_again() {
        let mut scheduler = scheduler();
        scheduler.remove(Task::Fast);
        assert_eq!(scheduler.next_due(), Some(at(400)));
        assert_eq!(scheduler.take_due(at(10_000)), vec![Task::Slow]);
        scheduler.run_soon(Task::Fast, at(10_001));
        assert_eq!(scheduler.take_due(at(10_001)), Vec::<Task>::new());
    }

    #[test]
    fn unknown_jobs_are_ignored() {
        let mut only_fast = Scheduler::new();
        only_fast.add(Task::Fast, Duration::from_mins(1), at(100));
        only_fast.run_soon(Task::Slow, at(0));
        only_fast.set_interval(Task::Slow, Duration::from_mins(1), at(0));
        assert_eq!(only_fast.next_due(), Some(at(100)));
    }
}
