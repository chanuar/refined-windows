use std::time::Duration;

pub const PROBE_EVERY: Duration = Duration::from_secs(4);
pub const RETRY_EVERY: Duration = Duration::from_secs(2);
pub const ANSWER_WITHIN: Duration = Duration::from_secs(1);

const MISSES_WHEN_FROZEN: u8 = 4;
const MISSES_AFTER_A_PAUSE: u8 = 8;
const LONGEST_GAP: Duration = Duration::from_secs(10);
const MOST_REQUESTS: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    NothingToWatch,
    Answered,
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsTaskbars {
    pub any_shown: bool,
    pub any_hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Nothing,
    ShowWindowsTaskbar,
    AskAppToHideIt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Following { misses: u8 },
    Showing { requests: u8 },
}

#[derive(Debug, Clone)]
pub struct FreezeWatch {
    stage: Stage,
    misses_when_frozen: u8,
    last_probe: Option<Duration>,
}

impl Default for FreezeWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl FreezeWatch {
    pub const fn new() -> Self {
        Self {
            stage: Stage::Following { misses: 0 },
            misses_when_frozen: MISSES_WHEN_FROZEN,
            last_probe: None,
        }
    }

    pub const fn next_probe_in(&self) -> Duration {
        match self.stage {
            Stage::Following { misses: 0 } => PROBE_EVERY,
            Stage::Following { .. } | Stage::Showing { .. } => RETRY_EVERY,
        }
    }

    pub fn observe(&mut self, probe: Probe, taskbars: WindowsTaskbars, at: Duration) -> Decision {
        self.notice_pause(at);
        match probe {
            Probe::NothingToWatch => {
                self.follow_from_scratch();
                Decision::Nothing
            }
            Probe::Answered => self.answered(taskbars),
            Probe::Silent => self.silent(taskbars),
        }
    }

    fn notice_pause(&mut self, at: Duration) {
        let last = self.last_probe.replace(at);
        if last.is_some_and(|last| at.saturating_sub(last) > LONGEST_GAP) {
            self.misses_when_frozen = MISSES_AFTER_A_PAUSE;
            if let Stage::Following { misses } = &mut self.stage {
                *misses = 0;
            }
        }
    }

    const fn follow_from_scratch(&mut self) {
        self.stage = Stage::Following { misses: 0 };
        self.misses_when_frozen = MISSES_WHEN_FROZEN;
    }

    const fn answered(&mut self, taskbars: WindowsTaskbars) -> Decision {
        match self.stage {
            Stage::Showing { requests } if taskbars.any_shown && requests < MOST_REQUESTS => {
                self.stage = Stage::Showing {
                    requests: requests + 1,
                };
                Decision::AskAppToHideIt
            }
            Stage::Showing { .. } | Stage::Following { .. } => {
                self.follow_from_scratch();
                Decision::Nothing
            }
        }
    }

    const fn silent(&mut self, taskbars: WindowsTaskbars) -> Decision {
        let misses = match self.stage {
            Stage::Following { misses } => misses + 1,
            Stage::Showing { .. } if taskbars.any_hidden => 1,
            Stage::Showing { .. } => {
                self.stage = Stage::Showing { requests: 0 };
                return Decision::Nothing;
            }
        };
        if misses < self.misses_when_frozen {
            self.stage = Stage::Following { misses };
            return Decision::Nothing;
        }
        self.stage = Stage::Showing { requests: 0 };
        self.misses_when_frozen = MISSES_WHEN_FROZEN;
        Decision::ShowWindowsTaskbar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIDDEN: WindowsTaskbars = WindowsTaskbars {
        any_shown: false,
        any_hidden: true,
    };
    const SHOWN: WindowsTaskbars = WindowsTaskbars {
        any_shown: true,
        any_hidden: false,
    };
    const ONE_OF_EACH: WindowsTaskbars = WindowsTaskbars {
        any_shown: true,
        any_hidden: true,
    };
    const EXPLORER_GONE: WindowsTaskbars = WindowsTaskbars {
        any_shown: false,
        any_hidden: false,
    };

    struct Desk {
        watch: FreezeWatch,
        now: Duration,
        taskbars: WindowsTaskbars,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                watch: FreezeWatch::new(),
                now: Duration::ZERO,
                taskbars: HIDDEN,
            }
        }

        fn frozen_and_showing() -> Self {
            let mut desk = Self::new();
            assert_eq!(
                desk.silences(MISSES_WHEN_FROZEN),
                Decision::ShowWindowsTaskbar
            );
            desk.taskbars = SHOWN;
            desk
        }

        fn sees(&mut self, probe: Probe) -> Decision {
            self.now += self.watch.next_probe_in();
            if probe == Probe::Silent {
                self.now += ANSWER_WITHIN;
            }
            self.watch.observe(probe, self.taskbars, self.now)
        }

        fn silences(&mut self, count: u8) -> Decision {
            for _ in 1..count {
                assert_eq!(self.sees(Probe::Silent), Decision::Nothing);
            }
            self.sees(Probe::Silent)
        }

        fn pauses(&mut self, pause: Duration) {
            self.now += pause;
        }
    }

    #[test]
    fn an_app_that_answers_is_left_alone() {
        let mut desk = Desk::new();
        for _ in 0..1000 {
            assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
            assert_eq!(desk.watch.next_probe_in(), PROBE_EVERY);
        }
    }

    #[test]
    fn a_frozen_app_brings_the_windows_taskbar_back_once() {
        let mut desk = Desk::new();
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(
            desk.silences(MISSES_WHEN_FROZEN),
            Decision::ShowWindowsTaskbar
        );
        desk.taskbars = SHOWN;
        for _ in 0..100 {
            assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        }
    }

    #[test]
    fn a_freeze_is_noticed_after_eight_seconds_and_before_sixteen() {
        let mut desk = Desk::new();
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        let last_answer = desk.now;
        assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        let first_miss = desk.now;
        assert_eq!(
            desk.silences(MISSES_WHEN_FROZEN - 1),
            Decision::ShowWindowsTaskbar
        );
        assert!(desk.now >= first_miss + Duration::from_secs(8));
        assert!(desk.now <= last_answer + Duration::from_secs(16));
    }

    #[test]
    fn after_a_miss_it_asks_again_sooner() {
        let mut desk = Desk::new();
        assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        assert_eq!(desk.watch.next_probe_in(), RETRY_EVERY);
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(desk.watch.next_probe_in(), PROBE_EVERY);
    }

    #[test]
    fn slow_answers_never_add_up() {
        let mut desk = Desk::new();
        for _ in 0..50 {
            assert_eq!(desk.silences(MISSES_WHEN_FROZEN - 1), Decision::Nothing);
            assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        }
    }

    #[test]
    fn nothing_to_watch_is_never_a_freeze() {
        let mut desk = Desk::new();
        for _ in 0..100 {
            assert_eq!(desk.sees(Probe::NothingToWatch), Decision::Nothing);
            assert_eq!(desk.watch.next_probe_in(), PROBE_EVERY);
        }
    }

    #[test]
    fn nothing_to_watch_forgets_earlier_misses() {
        let mut desk = Desk::new();
        assert_eq!(desk.silences(MISSES_WHEN_FROZEN - 1), Decision::Nothing);
        assert_eq!(desk.sees(Probe::NothingToWatch), Decision::Nothing);
        assert_eq!(desk.silences(MISSES_WHEN_FROZEN - 1), Decision::Nothing);
    }

    #[test]
    fn a_pause_forgets_misses_and_asks_for_more_of_them() {
        let mut desk = Desk::new();
        assert_eq!(desk.silences(MISSES_WHEN_FROZEN - 1), Decision::Nothing);
        desk.pauses(Duration::from_hours(8));
        assert_eq!(
            desk.silences(MISSES_AFTER_A_PAUSE),
            Decision::ShowWindowsTaskbar
        );
    }

    #[test]
    fn the_first_answer_after_a_pause_ends_the_extra_patience() {
        let mut desk = Desk::new();
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        desk.pauses(Duration::from_hours(8));
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(
            desk.silences(MISSES_WHEN_FROZEN),
            Decision::ShowWindowsTaskbar
        );
    }

    #[test]
    fn a_guard_that_keeps_oversleeping_on_a_loaded_pc_blames_nobody() {
        let mut desk = Desk::new();
        for _ in 0..100 {
            desk.pauses(LONGEST_GAP);
            assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        }
    }

    #[test]
    fn a_pause_does_not_take_the_windows_taskbar_away_from_a_frozen_app() {
        let mut desk = Desk::frozen_and_showing();
        desk.pauses(Duration::from_hours(8));
        assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        assert_eq!(desk.sees(Probe::Answered), Decision::AskAppToHideIt);
    }

    #[test]
    fn an_app_that_comes_back_is_asked_until_the_taskbar_is_hidden() {
        let mut desk = Desk::frozen_and_showing();
        assert_eq!(desk.sees(Probe::Answered), Decision::AskAppToHideIt);
        assert_eq!(desk.watch.next_probe_in(), RETRY_EVERY);
        desk.taskbars = ONE_OF_EACH;
        assert_eq!(desk.sees(Probe::Answered), Decision::AskAppToHideIt);
        desk.taskbars = HIDDEN;
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(desk.watch.next_probe_in(), PROBE_EVERY);
    }

    #[test]
    fn an_app_that_hid_it_by_itself_is_not_asked() {
        let mut desk = Desk::frozen_and_showing();
        desk.taskbars = HIDDEN;
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(desk.watch.next_probe_in(), PROBE_EVERY);
    }

    #[test]
    fn it_stops_asking_an_app_that_does_not_hide_it() {
        let mut desk = Desk::frozen_and_showing();
        for _ in 0..MOST_REQUESTS {
            assert_eq!(desk.sees(Probe::Answered), Decision::AskAppToHideIt);
        }
        for _ in 0..10 {
            assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        }
    }

    #[test]
    fn turning_the_own_taskbar_off_ends_the_requests() {
        let mut desk = Desk::frozen_and_showing();
        assert_eq!(desk.sees(Probe::NothingToWatch), Decision::Nothing);
        for _ in 0..10 {
            assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        }
    }

    #[test]
    fn hiding_it_and_freezing_again_between_probes_is_noticed() {
        let mut desk = Desk::frozen_and_showing();
        desk.taskbars = HIDDEN;
        assert_eq!(
            desk.silences(MISSES_WHEN_FROZEN),
            Decision::ShowWindowsTaskbar
        );
    }

    #[test]
    fn a_taskbar_that_could_not_be_shown_is_tried_again() {
        let mut desk = Desk::frozen_and_showing();
        desk.taskbars = ONE_OF_EACH;
        for _ in 0..5 {
            assert_eq!(
                desk.silences(MISSES_WHEN_FROZEN),
                Decision::ShowWindowsTaskbar
            );
        }
    }

    #[test]
    fn a_second_freeze_brings_it_back_again() {
        let mut desk = Desk::frozen_and_showing();
        desk.taskbars = HIDDEN;
        assert_eq!(desk.sees(Probe::Answered), Decision::Nothing);
        assert_eq!(
            desk.silences(MISSES_WHEN_FROZEN),
            Decision::ShowWindowsTaskbar
        );
    }

    #[test]
    fn a_missing_explorer_does_not_confuse_a_frozen_app() {
        let mut desk = Desk::frozen_and_showing();
        desk.taskbars = EXPLORER_GONE;
        assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        desk.taskbars = SHOWN;
        assert_eq!(desk.sees(Probe::Silent), Decision::Nothing);
        assert_eq!(desk.sees(Probe::Answered), Decision::AskAppToHideIt);
    }
}
