use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use refined_windows_shell::start_com_thread;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastNotificationManager, ToastNotificationManagerForUser, ToastNotificationMode,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, PWSTR, Result, interface};

use crate::own_process;

pub(crate) const COMMAND: &str = "do-not-disturb";
const ON: &str = "on";
const OFF: &str = "off";
const QUIET_HOURS_SETTINGS: GUID = GUID::from_u128(0xf533_21fa_34f8_4b7f_b9a3_3618_77cb_94cf);
const LONGEST_CHANGE: Duration = Duration::from_secs(1);
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// Windows tells whether it is on, but has no documented way to change it. This interface is
/// internal, so it is only called from a process of its own that ends at once.
#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    fn user_selected_profile(&self, profile: *mut PWSTR) -> HRESULT;
    fn set_user_selected_profile(&self, profile: PCWSTR) -> HRESULT;
}

pub(crate) fn run(wanted: &str) -> ExitCode {
    let profile = match wanted {
        ON => "Microsoft.QuietHoursProfile.PriorityOnly",
        OFF => "Microsoft.QuietHoursProfile.Unrestricted",
        _ => return ExitCode::from(2),
    };
    if choose(profile).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn choose(profile: &str) -> Result<()> {
    // SAFETY: this process ends right after, so COM is never uninitialized by hand.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    // SAFETY: COM is initialized on this thread and a class without the interface only fails.
    let settings: IQuietHoursSettings =
        unsafe { CoCreateInstance(&QUIET_HOURS_SETTINGS, None, CLSCTX_ALL) }?;
    let profile = HSTRING::from(profile);
    // SAFETY: `settings` is live and `profile` is null terminated and outlives the call.
    unsafe { settings.set_user_selected_profile(PCWSTR(profile.as_ptr())) }.ok()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Published {
    on: Option<bool>,
    /// The last change that is done, well or not.
    applied: u64,
}

type Shared = Arc<Mutex<Published>>;

struct Change {
    number: u64,
    on: bool,
}

pub(crate) struct DoNotDisturb {
    changes: Sender<Change>,
    published: Shared,
    asked: Change,
}

impl DoNotDisturb {
    pub(crate) fn start(on_change: impl Fn() + Clone + Send + Sync + 'static) -> Option<Self> {
        let (changes, inbox) = mpsc::channel();
        let published = Shared::default();
        let shared = Arc::clone(&published);
        start_com_thread(COMMAND, COINIT_MULTITHREADED, move || {
            let _ended = serve(&inbox, &shared, on_change);
        })
        .ok()?;
        Some(Self::new(changes, published))
    }

    const fn new(changes: Sender<Change>, published: Shared) -> Self {
        Self {
            changes,
            published,
            asked: Change {
                number: 0,
                on: false,
            },
        }
    }

    /// `None` while Windows has not said it. What the user asked for shows at once.
    pub(crate) fn is_on(&self) -> Option<bool> {
        let published = *lock(&self.published);
        let waits = published.applied < self.asked.number;
        published
            .on
            .map(|on| if waits { self.asked.on } else { on })
    }

    pub(crate) fn toggle(&mut self) {
        let Some(on) = self.is_on() else {
            return;
        };
        self.asked = Change {
            number: self.asked.number + 1,
            on: !on,
        };
        let _sent = self.changes.send(Change { ..self.asked });
    }
}

fn lock(published: &Shared) -> MutexGuard<'_, Published> {
    published.lock().unwrap_or_else(PoisonError::into_inner)
}

fn serve(
    inbox: &Receiver<Change>,
    published: &Shared,
    on_change: impl Fn() + Clone + Send + Sync + 'static,
) -> Result<()> {
    let manager = ToastNotificationManager::GetDefault()?;
    let publish = {
        let published = Arc::clone(published);
        move |manager: &ToastNotificationManagerForUser, applied: Option<u64>| {
            let on = is_on(manager);
            let mut published = lock(&published);
            let before = *published;
            *published = Published {
                on,
                applied: applied.unwrap_or(before.applied),
            };
            if *published != before {
                drop(published);
                on_change();
            }
        }
    };
    publish(&manager, None);
    let heard = publish.clone();
    let registered = manager.NotificationModeChanged(&TypedEventHandler::<
        ToastNotificationManagerForUser,
        _,
    >::new(move |manager, _| {
        if let Some(manager) = manager.as_ref() {
            heard(manager, None);
        }
        Ok(())
    }))?;
    while let Ok(change) = inbox.recv() {
        let change = inbox.try_iter().last().unwrap_or(change);
        if own_process::succeeds([COMMAND, if change.on { ON } else { OFF }]) {
            wait_until(&manager, change.on);
        }
        publish(&manager, Some(change.number));
    }
    manager.RemoveNotificationModeChanged(registered)
}

fn is_on(manager: &ToastNotificationManagerForUser) -> Option<bool> {
    let mode = manager.NotificationMode().ok()?;
    Some(mode != ToastNotificationMode::Unrestricted)
}

fn wait_until(manager: &ToastNotificationManagerForUser, on: bool) {
    let deadline = Instant::now() + LONGEST_CHANGE;
    while is_on(manager) != Some(on) && Instant::now() < deadline {
        std::thread::sleep(LOOK_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(on: Option<bool>) -> (DoNotDisturb, Receiver<Change>) {
        let (changes, inbox) = mpsc::channel();
        let published = Arc::new(Mutex::new(Published { on, applied: 0 }));
        (DoNotDisturb::new(changes, published), inbox)
    }

    #[test]
    fn a_press_shows_at_once_and_windows_has_the_last_word() {
        let (mut state, inbox) = told(Some(false));
        state.toggle();
        assert_eq!(state.is_on(), Some(true));
        let change = inbox.try_recv().expect("the change is sent");
        assert!(change.on);
        lock(&state.published).applied = change.number;
        assert_eq!(state.is_on(), Some(false));
    }

    #[test]
    fn two_quick_presses_leave_it_as_it_was() {
        let (mut state, inbox) = told(Some(false));
        state.toggle();
        state.toggle();
        assert_eq!(state.is_on(), Some(false));
        assert!(!inbox.try_iter().last().expect("two changes").on);
    }

    #[test]
    fn nothing_is_asked_before_windows_answers() {
        let (mut state, inbox) = told(None);
        state.toggle();
        assert_eq!(state.is_on(), None);
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    #[ignore = "turns do not disturb of this computer on and off"]
    fn windows_tells_every_change() {
        let (heard, changes) = mpsc::channel();
        let state = DoNotDisturb::start(move || {
            let _sent = heard.send(());
        })
        .expect("it starts");
        let wait = || changes.recv_timeout(Duration::from_secs(3));
        wait().expect("the first reading");
        let before = state.is_on().expect("a reading");
        let profile = |on: bool| run_here(if on { ON } else { OFF });
        profile(!before);
        let told = wait();
        let during = state.is_on();
        profile(before);
        let back = wait();
        assert_eq!(during, Some(!before));
        assert_eq!(told, Ok(()));
        assert_eq!(back, Ok(()));
        assert_eq!(state.is_on(), Some(before));
    }

    fn run_here(wanted: &'static str) {
        let ran = std::thread::spawn(move || run(wanted)).join();
        assert_eq!(ran.expect("it does not panic"), ExitCode::SUCCESS);
    }
}
