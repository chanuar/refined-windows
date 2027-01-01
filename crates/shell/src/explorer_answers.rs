use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{OnceLock, mpsc};
use std::thread::{self, Thread};
use std::time::Duration;

use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, QUNS_RUNNING_D3D_FULL_SCREEN, SHAppBarMessage,
    SHQueryUserNotificationState,
};

use crate::notifier::Notifier;

/// The bar starts without the first answers when Explorer takes longer.
const LONGEST_START: Duration = Duration::from_millis(300);

static ASKED: AtomicU8 = AtomicU8::new(0);
static ANSWERS: AtomicU8 = AtomicU8::new(0);
static ASKER: OnceLock<Thread> = OnceLock::new();

/// What only Explorer knows. It may take any time to answer, so a thread asks, and the shell goes
/// on with the last answer until it changes.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Question {
    RunsInExclusiveFullscreen,
    AutohidesTaskbar,
}

impl Question {
    const ALL: [Self; 2] = [Self::RunsInExclusiveFullscreen, Self::AutohidesTaskbar];

    const fn bit(self) -> u8 {
        1 << self as u8
    }

    fn ask(self) -> bool {
        match self {
            Self::RunsInExclusiveFullscreen => runs_in_exclusive_fullscreen(),
            Self::AutohidesTaskbar => autohides_taskbar(),
        }
    }

    pub(crate) fn last_answer(self) -> bool {
        ASKED.fetch_or(self.bit(), Ordering::SeqCst);
        if let Some(asker) = ASKER.get() {
            asker.unpark();
        }
        ANSWERS.load(Ordering::SeqCst) & self.bit() != 0
    }
}

pub(crate) fn start(notifier: Notifier) {
    let (ready, started) = mpsc::channel();
    let asker = thread::Builder::new()
        .name("explorer-answers".to_owned())
        .spawn(move || {
            ANSWERS.store(answers_to(u8::MAX, 0), Ordering::SeqCst);
            if ready.send(()).is_err() {
                let _posted = notifier.explorer_answered();
            }
            loop {
                if !answer_what_is_asked(notifier) {
                    thread::park();
                }
            }
        });
    if let Ok(asker) = asker {
        let _first = ASKER.set(asker.thread().clone());
        let _in_time = started.recv_timeout(LONGEST_START);
    }
}

fn answer_what_is_asked(notifier: Notifier) -> bool {
    let asked = ASKED.swap(0, Ordering::SeqCst);
    if asked == 0 {
        return false;
    }
    let before = ANSWERS.load(Ordering::SeqCst);
    let now = answers_to(asked, before);
    if now != before {
        ANSWERS.store(now, Ordering::SeqCst);
        let _posted = notifier.explorer_answered();
    }
    true
}

fn answers_to(asked: u8, before: u8) -> u8 {
    Question::ALL
        .into_iter()
        .filter(|question| asked & question.bit() != 0)
        .fold(before, |answers, question| {
            with_answer(answers, question, question.ask())
        })
}

const fn with_answer(answers: u8, question: Question, answer: bool) -> u8 {
    if answer {
        answers | question.bit()
    } else {
        answers & !question.bit()
    }
}

fn runs_in_exclusive_fullscreen() -> bool {
    // SAFETY: SHQueryUserNotificationState has no preconditions.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn autohides_taskbar() -> bool {
    let Ok(size) = u32::try_from(size_of::<APPBARDATA>()) else {
        return false;
    };
    let mut data = APPBARDATA {
        cbSize: size,
        ..APPBARDATA::default()
    };
    // SAFETY: `data` is a fully initialised APPBARDATA whose size is in `cbSize`; ABM_GETSTATE
    // only reads it.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut data) };
    u32::try_from(state).is_ok_and(|state| state & ABS_AUTOHIDE == ABS_AUTOHIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_leaves_the_others_alone() {
        let [fullscreen, autohide] = Question::ALL;
        let both = with_answer(with_answer(0, fullscreen, true), autohide, true);
        assert_eq!(both, fullscreen.bit() | autohide.bit());
        assert_eq!(with_answer(both, fullscreen, false), autohide.bit());
        assert_eq!(with_answer(autohide.bit(), autohide, true), autohide.bit());
        assert_eq!(answers_to(0, both), both);
    }
}
