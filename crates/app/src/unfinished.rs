use std::convert::Infallible;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// Held by a thread whose work has to end before the app does.
#[derive(Clone)]
pub(crate) struct Unfinished {
    _until_dropped: Sender<Infallible>,
}

pub(crate) struct AllFinished(Receiver<Infallible>);

impl Unfinished {
    pub(crate) fn new() -> (Self, AllFinished) {
        let (sender, receiver) = mpsc::channel();
        let unfinished = Self {
            _until_dropped: sender,
        };
        (unfinished, AllFinished(receiver))
    }
}

impl AllFinished {
    pub(crate) fn wait(self, longest: Duration) {
        let _ended = self.0.recv_timeout(longest);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Instant;

    use super::*;

    #[test]
    fn the_end_waits_for_the_work_of_other_threads() {
        let (unfinished, all_finished) = Unfinished::new();
        let is_done = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&is_done);
        let work = unfinished.clone();
        thread::spawn(move || {
            let _until_it_ends = work;
            thread::sleep(Duration::from_millis(50));
            done.store(true, Ordering::SeqCst);
        });
        drop(unfinished);
        all_finished.wait(Duration::from_secs(30));
        assert!(is_done.load(Ordering::SeqCst));
    }

    #[test]
    fn work_that_never_ends_does_not_hold_the_app() {
        let (_unfinished, all_finished) = Unfinished::new();
        let asked_at = Instant::now();
        all_finished.wait(Duration::from_millis(20));
        assert!(asked_at.elapsed() < Duration::from_secs(10));
    }
}
