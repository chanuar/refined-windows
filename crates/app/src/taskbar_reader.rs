use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use refined_windows_core::tray::TrayGesture;
use refined_windows_shell::start_com_thread;
use windows::Win32::System::Com::COINIT_MULTITHREADED;

use crate::error_log::Incidents;
use crate::taskbar_automation::{ActionOutcome, SystemButton, TaskbarAutomation, TaskbarButton};
use crate::tray_items::{TrayItem, TrayScanner, area_of_icon};
use crate::tray_registry::TrayKey;
use crate::unread_badges::{BadgeReader, Badges};

const LOG_NAME: &str = "Tray icons";
const BADGES_EVERY: Duration = Duration::from_secs(5);
const TRAY_EVERY: Duration = Duration::from_secs(10);
const BADGES_EVERY_UNSEEN: Duration = Duration::from_secs(20);
const TRAY_EVERY_UNSEEN: Duration = Duration::from_mins(1);
const SETTLE: Duration = Duration::from_millis(300);
const SHORTEST_GAP: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TaskbarReading {
    pub(crate) tray: Vec<TrayItem>,
    pub(crate) badges: Badges,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unanswered {
    Icon(String),
    Button(SystemButton),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Icon(TrayKey),
    Button(SystemButton),
}

/// One failure may be an icon that has just gone or moved; the second in a row is a problem.
#[derive(Debug, Default)]
struct FailedTwice {
    last: Option<Target>,
}

impl FailedTwice {
    fn after(&mut self, target: Target, outcome: ActionOutcome) -> bool {
        if outcome == ActionOutcome::Done {
            self.last = None;
            return false;
        }
        let again = self.last.as_ref() == Some(&target);
        self.last = (!again).then_some(target);
        again
    }
}

enum Request {
    SetVisible(bool),
    SetMainBarSeen(bool),
    ReadSoon,
    Act(TrayGesture, TrayKey),
    Press(SystemButton),
}

pub(crate) struct TaskbarReader {
    requests: Sender<Request>,
    latest: Arc<Mutex<Arc<TaskbarReading>>>,
    unanswered: Receiver<Unanswered>,
}

impl TaskbarReader {
    pub(crate) fn start(
        mut incidents: Incidents,
        on_change: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let latest = Arc::new(Mutex::new(Arc::default()));
        let published = Arc::clone(&latest);
        let (complaints, unanswered) = mpsc::channel();
        start_com_thread("taskbar-reader", COINIT_MULTITHREADED, move || {
            match TaskbarAutomation::new() {
                Ok(automation) => {
                    Worker::new(automation, published, complaints, incidents, on_change)
                        .run(&inbox);
                }
                Err(error) => incidents.failed(LOG_NAME, error.code()),
            }
        })
        .ok()?;
        Some(Self {
            requests,
            latest,
            unanswered,
        })
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        self.send(Request::SetVisible(visible));
    }

    /// Under a game only the bars of the other screens are left, which can wait longer.
    pub(crate) fn set_main_bar_seen(&self, seen: bool) {
        self.send(Request::SetMainBarSeen(seen));
    }

    pub(crate) fn read_soon(&self) {
        self.send(Request::ReadSoon);
    }

    pub(crate) fn act(&self, action: TrayGesture, icon: TrayKey) {
        self.send(Request::Act(action, icon));
    }

    pub(crate) fn press(&self, button: SystemButton) {
        self.send(Request::Press(button));
    }

    pub(crate) fn take_unanswered(&self) -> Vec<Unanswered> {
        self.unanswered.try_iter().collect()
    }

    pub(crate) fn latest(&self) -> Arc<TaskbarReading> {
        Arc::clone(&self.latest.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn send(&self, request: Request) {
        let _sent = self.requests.send(request);
    }
}

struct Worker<F> {
    automation: TaskbarAutomation,
    badges: BadgeReader,
    tray: TrayScanner,
    schedule: Schedule,
    published: Arc<Mutex<Arc<TaskbarReading>>>,
    failed: FailedTwice,
    complaints: Sender<Unanswered>,
    incidents: Incidents,
    on_change: F,
}

impl<F: Fn()> Worker<F> {
    fn new(
        automation: TaskbarAutomation,
        published: Arc<Mutex<Arc<TaskbarReading>>>,
        complaints: Sender<Unanswered>,
        incidents: Incidents,
        on_change: F,
    ) -> Self {
        Self {
            automation,
            badges: BadgeReader::default(),
            tray: TrayScanner::default(),
            schedule: Schedule::default(),
            published,
            failed: FailedTwice::default(),
            complaints,
            incidents,
            on_change,
        }
    }

    fn run(mut self, inbox: &Receiver<Request>) {
        while let Some(request) = next_request(inbox, self.schedule.wait(Instant::now())) {
            match request {
                Some(Request::SetVisible(visible)) => {
                    self.schedule.set_visible(visible, Instant::now());
                }
                Some(Request::SetMainBarSeen(seen)) => {
                    self.schedule.set_main_bar_seen(seen, Instant::now());
                }
                Some(Request::ReadSoon) => self.schedule.read_soon(Instant::now()),
                Some(Request::Act(action, icon)) => {
                    let outcome = self.act(action, &icon);
                    self.acted(Target::Icon(icon), outcome);
                }
                Some(Request::Press(button)) => {
                    let outcome = self.automation.press(button);
                    self.acted(Target::Button(button), outcome);
                }
                None => self.read(),
            }
        }
    }

    fn acted(&mut self, target: Target, outcome: ActionOutcome) {
        if outcome != ActionOutcome::Done {
            self.schedule.read_soon(Instant::now());
        }
        let unanswered = match &target {
            Target::Icon(icon) => self.program_of(icon).map(Unanswered::Icon),
            Target::Button(button) => Some(Unanswered::Button(*button)),
        };
        if !self.failed.after(target, outcome) {
            return;
        }
        self.incidents
            .write(LOG_NAME, format!("a click failed twice: {outcome:?}"));
        if let Some(unanswered) = unanswered
            && self.complaints.send(unanswered).is_ok()
        {
            (self.on_change)();
        }
    }

    fn program_of(&self, icon: &TrayKey) -> Option<String> {
        self.published
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tray
            .iter()
            .find(|item| item.key == *icon)
            .map(|item| item.program.clone())
    }

    fn act(&self, action: TrayGesture, icon: &TrayKey) -> ActionOutcome {
        self.tray
            .handle_of(icon)
            .map_or(ActionOutcome::IconNotFound, |handle| {
                self.automation.act(action, || area_of_icon(handle))
            })
    }

    fn read(&mut self) {
        let due = self.schedule.start_reading(Instant::now());
        let Some(buttons) = self.automation.buttons() else {
            self.incidents
                .failed(LOG_NAME, "the Windows taskbar could not be read");
            return;
        };
        self.incidents.worked(LOG_NAME);
        let previous = Arc::clone(
            &self
                .published
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let reading = self.reading_from(&buttons, due, &previous);
        if reading == *previous {
            return;
        }
        *self
            .published
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(reading);
        (self.on_change)();
    }

    fn reading_from(
        &mut self,
        buttons: &[TaskbarButton],
        due: Due,
        previous: &TaskbarReading,
    ) -> TaskbarReading {
        let scanned = match due {
            Due::Badges => None,
            Due::BadgesAndTray => self.tray.scan(buttons),
        };
        TaskbarReading {
            tray: scanned.unwrap_or_else(|| previous.tray.clone()),
            badges: self.badges.badges(buttons),
        }
    }
}

#[expect(
    clippy::option_option,
    reason = "the outer level is the end of the channel and the inner one a timeout"
)]
fn next_request(inbox: &Receiver<Request>, wait: Option<Duration>) -> Option<Option<Request>> {
    let Some(wait) = wait else {
        return inbox.recv().ok().map(Some);
    };
    match inbox.recv_timeout(wait) {
        Ok(request) => Some(Some(request)),
        Err(RecvTimeoutError::Timeout) => Some(None),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    Badges,
    BadgesAndTray,
}

#[derive(Debug, Default)]
struct Schedule {
    visible: bool,
    main_bar_unseen: bool,
    next_read: Option<Instant>,
    last_read: Option<Instant>,
    last_tray: Option<Instant>,
}

impl Schedule {
    fn wait(&self, now: Instant) -> Option<Duration> {
        let next = self.next_read.filter(|_| self.visible)?;
        Some(next.saturating_duration_since(now))
    }

    fn set_visible(&mut self, visible: bool, now: Instant) {
        if visible && !self.visible {
            self.next_read = Some(now);
            self.last_tray = None;
        }
        self.visible = visible;
    }

    fn set_main_bar_seen(&mut self, seen: bool, now: Instant) {
        let was_unseen = std::mem::replace(&mut self.main_bar_unseen, !seen);
        if seen && was_unseen {
            self.read_soon(now);
        }
    }

    const fn paces(&self) -> (Duration, Duration) {
        if self.main_bar_unseen {
            (BADGES_EVERY_UNSEEN, TRAY_EVERY_UNSEEN)
        } else {
            (BADGES_EVERY, TRAY_EVERY)
        }
    }

    fn read_soon(&mut self, now: Instant) {
        let settled = now + SETTLE;
        let earliest = self
            .last_read
            .map_or(settled, |last| settled.max(last + SHORTEST_GAP));
        self.next_read = Some(self.next_read.map_or(earliest, |next| next.min(earliest)));
        self.last_tray = None;
    }

    fn start_reading(&mut self, now: Instant) -> Due {
        let (badges_every, tray_every) = self.paces();
        self.last_read = Some(now);
        self.next_read = Some(now + badges_every);
        let tray_is_fresh = self
            .last_tray
            .is_some_and(|last| now.duration_since(last) < tray_every);
        if tray_is_fresh {
            return Due::Badges;
        }
        self.last_tray = Some(now);
        Due::BadgesAndTray
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::CoInitializeEx;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn nothing_is_read_until_the_bar_is_visible() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        assert_eq!(schedule.wait(now), None);
        schedule.read_soon(now);
        assert_eq!(schedule.wait(now), None);
        schedule.set_visible(true, now);
        assert_eq!(schedule.wait(now), Some(Duration::ZERO));
        schedule.set_visible(false, now);
        assert_eq!(schedule.wait(now), None);
    }

    #[test]
    fn showing_the_bar_again_reads_everything_at_once() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.start_reading(now);
        schedule.set_visible(false, now + SECOND);
        schedule.set_visible(true, now + 2 * SECOND);
        assert_eq!(schedule.wait(now + 2 * SECOND), Some(Duration::ZERO));
        assert_eq!(schedule.start_reading(now + 2 * SECOND), Due::BadgesAndTray);
    }

    #[test]
    fn badges_are_read_more_often_than_the_tray() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        assert_eq!(schedule.start_reading(now), Due::BadgesAndTray);
        assert_eq!(schedule.wait(now), Some(BADGES_EVERY));
        assert_eq!(schedule.start_reading(now + BADGES_EVERY), Due::Badges);
        assert_eq!(schedule.start_reading(now + TRAY_EVERY), Due::BadgesAndTray);
    }

    #[test]
    fn a_covered_main_bar_is_read_less_often_until_it_is_back() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.set_main_bar_seen(false, now);
        assert_eq!(schedule.start_reading(now), Due::BadgesAndTray);
        assert_eq!(schedule.wait(now), Some(BADGES_EVERY_UNSEEN));
        assert_eq!(
            schedule.start_reading(now + BADGES_EVERY_UNSEEN),
            Due::Badges
        );
        let back = now + BADGES_EVERY_UNSEEN + 2 * SECOND;
        schedule.set_main_bar_seen(true, back);
        assert_eq!(schedule.wait(back), Some(SETTLE));
        assert_eq!(schedule.start_reading(back + SETTLE), Due::BadgesAndTray);
        assert_eq!(schedule.wait(back + SETTLE), Some(BADGES_EVERY));
    }

    #[test]
    fn seeing_the_main_bar_as_before_reads_nothing_extra() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.start_reading(now);
        schedule.set_main_bar_seen(true, now);
        assert_eq!(schedule.wait(now), Some(BADGES_EVERY));
    }

    #[test]
    fn a_change_is_read_once_it_settles() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.start_reading(now);
        let changed = now + 2 * SECOND;
        schedule.read_soon(changed);
        schedule.read_soon(changed + SETTLE / 2);
        assert_eq!(schedule.wait(changed), Some(SETTLE));
        assert_eq!(schedule.start_reading(changed + SETTLE), Due::BadgesAndTray);
    }

    #[test]
    fn a_stream_of_changes_keeps_a_gap_between_reads() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.start_reading(now);
        schedule.read_soon(now);
        assert_eq!(schedule.wait(now), Some(SHORTEST_GAP));
    }

    #[test]
    fn a_change_never_delays_a_read_that_is_already_due() {
        let now = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set_visible(true, now);
        schedule.start_reading(now);
        let almost_due = now + 4 * SECOND + SETTLE * 3;
        let left = schedule.wait(almost_due);
        schedule.read_soon(almost_due);
        assert_eq!(schedule.wait(almost_due), left);
    }

    #[test]
    fn dropping_the_reader_ends_its_worker() {
        let (alive, ended) = mpsc::channel::<()>();
        let reader = TaskbarReader::start(Incidents::default(), move || {
            let _alive = &alive;
        })
        .expect("reader thread");
        reader.read_soon();
        assert_eq!(*reader.latest(), TaskbarReading::default());
        drop(reader);
        assert_eq!(
            ended.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    fn cpu_time(process: u32) -> Duration {
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: the handle is only used below and closed before returning.
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }.unwrap();
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the handle is open and every pointer is a valid out pointer.
        unsafe {
            GetProcessTimes(
                handle,
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        }
        .unwrap();
        // SAFETY: the handle is open and not used afterwards.
        unsafe { CloseHandle(handle) }.unwrap();
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
    }

    fn explorer() -> u32 {
        crate::open_windows::process_of(crate::taskbar_automation::responsive_taskbar().unwrap())
    }

    fn print_cost(what: &str, work: impl FnOnce()) {
        let explorer = explorer();
        let (own_before, explorer_before) = (cpu_time(std::process::id()), cpu_time(explorer));
        let started = Instant::now();
        work();
        println!(
            "{what}: {:?} elapsed, {:?} own CPU, {:?} explorer CPU",
            started.elapsed(),
            cpu_time(std::process::id()).saturating_sub(own_before),
            cpu_time(explorer).saturating_sub(explorer_before),
        );
    }

    #[test]
    #[ignore = "reads the taskbar of this machine for more than a minute"]
    fn reports_the_tray_the_badges_and_their_cost() {
        const REPEATS: u32 = 50;
        std::thread::spawn(|| {
            // SAFETY: this thread enters the multithreaded apartment once and ends right after.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            let automation = TaskbarAutomation::new().unwrap();
            let mut badges = BadgeReader::default();
            let mut tray = TrayScanner::default();
            print_cost("first read", || {
                let buttons = automation.buttons().unwrap();
                println!("badges: {:?}", badges.badges(&buttons));
                for item in tray.scan(&buttons).unwrap() {
                    println!(
                        "{} {:?} image {:?}, promoted: {}",
                        item.key.0, item.name, item.image, item.promoted
                    );
                }
            });
            let buttons = automation.buttons().unwrap();
            print_cost("50 badge reads", || {
                for _ in 0..REPEATS {
                    badges.badges(&automation.buttons().unwrap());
                }
            });
            print_cost("50 tray scans", || {
                for _ in 0..REPEATS {
                    tray.scan(&buttons).unwrap();
                }
            });
        })
        .join()
        .unwrap();
        print_cost("30 s without the reader", || {
            std::thread::sleep(Duration::from_secs(30));
        });
        let (sender, changes) = mpsc::channel();
        let reader = TaskbarReader::start(Incidents::default(), move || {
            let _sent = sender.send(());
        })
        .unwrap();
        reader.set_visible(true);
        changes.recv_timeout(Duration::from_secs(5)).unwrap();
        print_cost("30 s with the reader", || {
            std::thread::sleep(Duration::from_secs(30));
        });
        reader.set_visible(false);
        print_cost("10 s hidden", || {
            std::thread::sleep(Duration::from_secs(10));
        });
        println!(
            "{} tray items, {} more changes",
            reader.latest().tray.len(),
            changes.try_iter().count()
        );
    }

    #[test]
    #[ignore = "activates a real tray icon: set TRAY_ICON to its key and TRAY_ACTION to press or menu"]
    fn activates_the_chosen_tray_icon() {
        let icon = TrayKey(std::env::var("TRAY_ICON").unwrap());
        let action = match std::env::var("TRAY_ACTION").unwrap().as_str() {
            "press" => TrayGesture::Press,
            "menu" => TrayGesture::ShowMenu,
            other => panic!("unknown action {other}"),
        };
        // SAFETY: this thread enters the multithreaded apartment once and ends with the test.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let (complaints, _unanswered) = mpsc::channel();
        let automation = TaskbarAutomation::new().unwrap();
        let mut worker = Worker::new(
            automation,
            Arc::default(),
            complaints,
            Incidents::default(),
            || {},
        );
        worker.schedule.set_visible(true, Instant::now());
        worker.read();
        assert_eq!(worker.act(action, &icon), ActionOutcome::Done);
    }

    #[test]
    fn only_the_second_failure_in_a_row_is_reported() {
        let icon = || Target::Icon(TrayKey("7".to_owned()));
        let clock = || Target::Button(SystemButton::Clock);
        let mut failed = FailedTwice::default();
        assert!(!failed.after(icon(), ActionOutcome::Refused));
        assert!(failed.after(icon(), ActionOutcome::IconNotFound));
        assert!(!failed.after(icon(), ActionOutcome::Refused));
        assert!(!failed.after(clock(), ActionOutcome::IconNotFound));
        assert!(!failed.after(clock(), ActionOutcome::Done));
        assert!(!failed.after(clock(), ActionOutcome::IconNotFound));
        assert!(failed.after(clock(), ActionOutcome::IconNotFound));
    }

    #[test]
    fn acting_on_an_unknown_icon_does_nothing() {
        let reader = TaskbarReader::start(Incidents::default(), || {}).expect("reader thread");
        reader.act(TrayGesture::Press, TrayKey("missing".to_owned()));
        assert_eq!(*reader.latest(), TaskbarReading::default());
    }
}
