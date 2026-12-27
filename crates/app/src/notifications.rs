use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use refined_windows_core::dock::AppId;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::{Notification, NotificationId, NotifyingApp};
use refined_windows_core::time::Timestamp;
use windows::Foundation::DateTime;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::core::Result;

use crate::app_icons;
use crate::open_windows::{self, AppSource, KnownPrograms};
use crate::toast;
use crate::tray_registry::known_folder;

const CHECK_EVERY: Duration = Duration::from_secs(4);
const READ_ANYWAY_AFTER: Duration = Duration::from_mins(1);
const WINDOWS_LOG: &str = r"Microsoft\Windows\Notifications\wpndatabase.db-wal";
const TICKS_PER_SECOND: i64 = 10_000_000;
const SECONDS_FROM_1601_TO_1970: i64 = 11_644_473_600;

enum Request {
    Read,
    Dismiss(Vec<NotificationId>),
}

struct Numbered<T> {
    number: u64,
    content: T,
}

enum Answer {
    NothingNew,
    Denied,
    List(NotificationList),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LogState {
    length: u64,
    modified: SystemTime,
}

#[derive(Default)]
struct ChangeWatch {
    seen: Option<LogState>,
    read_at: Option<Instant>,
}

impl ChangeWatch {
    fn should_read(&mut self, log: Option<LogState>, now: Instant) -> bool {
        let unchanged = log.is_some() && log == self.seen;
        let recent = self
            .read_at
            .is_some_and(|at| now.duration_since(at) < READ_ANYWAY_AFTER);
        if unchanged && recent {
            return false;
        }
        self.seen = log;
        self.read_at = Some(now);
        true
    }

    fn read_failed(&mut self) {
        *self = Self::default();
    }
}

impl LogState {
    fn of(path: &Path) -> Option<Self> {
        let log = std::fs::metadata(path).ok()?;
        Some(Self {
            length: log.len(),
            modified: log.modified().ok()?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NotificationList {
    pub(crate) notifications: Vec<Notification>,
    pub(crate) icons: HashMap<String, Option<Artwork>>,
}

pub(crate) struct NotificationWatcher {
    requests: Sender<Numbered<Request>>,
    answers: Receiver<Numbered<Answer>>,
    list: Option<NotificationList>,
    denied: bool,
    asked_at: Option<Instant>,
    waiting: bool,
    sent: u64,
}

impl NotificationWatcher {
    pub(crate) fn start(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        thread::Builder::new()
            .name("notifications".to_owned())
            .spawn(move || {
                // SAFETY: COM is initialized once for this thread and uninitialized below, after
                // every object used here has been dropped.
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                serve(&inbox, &outbox, on_change);
                if initialized {
                    // SAFETY: pairs with the successful CoInitializeEx above on this thread.
                    unsafe { CoUninitialize() };
                }
            })
            .ok()?;
        Some(Self {
            requests,
            answers,
            list: None,
            denied: false,
            asked_at: None,
            waiting: false,
            sent: 0,
        })
    }

    pub(crate) fn list(&mut self) -> Option<&NotificationList> {
        for Numbered { number, content } in self.answers.try_iter() {
            if number != self.sent {
                continue;
            }
            self.waiting = false;
            match content {
                Answer::NothingNew => {}
                Answer::Denied => {
                    self.list = None;
                    self.denied = true;
                }
                Answer::List(list) => {
                    self.list = Some(list);
                    self.denied = false;
                }
            }
        }
        self.list.as_ref()
    }

    pub(crate) const fn is_denied(&self) -> bool {
        self.denied
    }

    pub(crate) fn read_if_due(&mut self) {
        let due = self.asked_at.is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        if due && !self.waiting && self.send(Request::Read) {
            self.asked_at = Some(Instant::now());
        }
    }

    pub(crate) fn dismiss(&mut self, id: NotificationId) {
        self.dismiss_those(|notification| notification.id == id);
    }

    pub(crate) fn dismiss_app(&mut self, user_model_id: &str) {
        self.dismiss_those(|notification| notification.app.user_model_id == user_model_id);
    }

    pub(crate) fn app_of(&mut self, id: NotificationId) -> Option<String> {
        let notification = self.list()?.notifications.iter().find(|one| one.id == id)?;
        Some(notification.app.user_model_id.clone())
    }

    pub(crate) fn dismiss_all(&mut self) {
        self.dismiss_those(|_| true);
    }

    fn dismiss_those(&mut self, chosen: impl Fn(&Notification) -> bool) {
        let Some(list) = &mut self.list else {
            return;
        };
        let ids = list
            .notifications
            .extract_if(.., |notification| chosen(notification))
            .map(|notification| notification.id)
            .collect();
        self.send(Request::Dismiss(ids));
    }

    fn send(&mut self, content: Request) -> bool {
        self.sent += 1;
        self.waiting = self
            .requests
            .send(Numbered {
                number: self.sent,
                content,
            })
            .is_ok();
        self.waiting
    }
}

fn serve(
    inbox: &Receiver<Numbered<Request>>,
    outbox: &Sender<Numbered<Answer>>,
    on_change: impl Fn(),
) {
    let mut previous = None;
    let mut was_denied = false;
    let mut icons = HashMap::new();
    let mut watch = ChangeWatch::default();
    let log_path = known_folder(&FOLDERID_LocalAppData).map(|folder| folder.join(WINDOWS_LOG));
    for Numbered {
        number,
        content: request,
    } in inbox
    {
        let answer = |content| outbox.send(Numbered { number, content }).is_ok();
        let log = log_path.as_deref().and_then(LogState::of);
        let should_read = match &request {
            Request::Read => watch.should_read(log, Instant::now()),
            Request::Dismiss(ids) => {
                dismiss(ids);
                true
            }
        };
        if !should_read {
            if !answer(Answer::NothingNew) {
                break;
            }
            continue;
        }
        let list = match read(previous.as_ref()) {
            Ok(notifications) => {
                load_missing_icons(&mut icons, &notifications);
                Some(NotificationList {
                    notifications,
                    icons: icons.clone(),
                })
            }
            Err(error) if error.code() == E_ACCESSDENIED => {
                watch.read_failed();
                None
            }
            Err(_) => {
                watch.read_failed();
                if !answer(Answer::NothingNew) {
                    break;
                }
                continue;
            }
        };
        let denied = list.is_none();
        let changed = list != previous || denied != was_denied;
        was_denied = denied;
        previous.clone_from(&list);
        if !answer(list.map_or(Answer::Denied, Answer::List)) {
            break;
        }
        if changed {
            on_change();
        }
    }
}

fn listener() -> Result<UserNotificationListener> {
    let listener = UserNotificationListener::Current()?;
    let status = match listener.GetAccessStatus()? {
        UserNotificationListenerAccessStatus::Unspecified => {
            listener.RequestAccessAsync()?.join()?
        }
        known => known,
    };
    if status == UserNotificationListenerAccessStatus::Allowed {
        Ok(listener)
    } else {
        Err(E_ACCESSDENIED.into())
    }
}

fn read(previous: Option<&NotificationList>) -> Result<Vec<Notification>> {
    let found = listener()?
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    Ok(found
        .into_iter()
        .filter_map(|one| {
            let id = NotificationId(one.Id().ok()?);
            let at = timestamp_of(one.CreationTime().ok()?);
            let known = previous.and_then(|list| {
                list.notifications
                    .iter()
                    .find(|known| known.id == id && known.at == at)
                    .cloned()
            });
            Some(known.unwrap_or_else(|| describe(&one, id, at)))
        })
        .collect())
}

fn describe(one: &UserNotification, id: NotificationId, at: Timestamp) -> Notification {
    let app = one.AppInfo().ok();
    let user_model_id = app
        .as_ref()
        .and_then(|app| app.AppUserModelId().ok())
        .unwrap_or_default();
    let name = app
        .and_then(|app| app.DisplayInfo().ok()?.DisplayName().ok())
        .map_or_default(|name| name.to_string_lossy());
    let texts = texts_of(one).unwrap_or_default();
    let (title, body) = title_and_body(&texts).unwrap_or_default();
    Notification {
        id,
        app: NotifyingApp {
            user_model_id: user_model_id.to_string_lossy(),
            name,
        },
        title,
        body,
        at,
    }
}

fn texts_of(one: &UserNotification) -> Result<Vec<String>> {
    Ok(one
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?
        .GetTextElements()?
        .into_iter()
        .filter_map(|element| Some(element.Text().ok()?.to_string_lossy()))
        .collect())
}

fn title_and_body(texts: &[String]) -> Option<(String, String)> {
    let mut lines = texts
        .iter()
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty());
    let title = lines.next()?;
    Some((title, lines.collect::<Vec<_>>().join(" ")))
}

const fn timestamp_of(time: DateTime) -> Timestamp {
    Timestamp::from_unix_seconds(time.universal_time / TICKS_PER_SECOND - SECONDS_FROM_1601_TO_1970)
}

fn load_missing_icons(
    icons: &mut HashMap<String, Option<Artwork>>,
    notifications: &[Notification],
) {
    icons.retain(|id, _| {
        notifications
            .iter()
            .any(|notification| notification.app.user_model_id == *id)
    });
    for notification in notifications {
        let id = &notification.app.user_model_id;
        if !icons.contains_key(id) {
            icons.insert(
                id.clone(),
                app_icons::load(&AppSource {
                    user_model_id: Some(id.clone()),
                    executable: (id == toast::APP_ID)
                        .then(|| std::env::current_exe().ok())
                        .flatten(),
                }),
            );
        }
    }
}

pub(crate) fn open_app(user_model_id: &str) {
    if user_model_id.is_empty() {
        return;
    }
    let app = AppId::new(user_model_id);
    let open = open_windows::open_windows(&mut KnownPrograms::default())
        .into_iter()
        .find(|open| open.dock.app == app);
    if let Some(open) = open {
        open_windows::activate(open.dock.id);
        return;
    }
    let id = user_model_id.to_owned();
    refined_windows_shell::launch(move || {
        app_icons::is_installed(&id).then(|| format!("shell:AppsFolder\\{id}"))
    });
}

fn dismiss(ids: &[NotificationId]) {
    let Ok(listener) = listener() else {
        return;
    };
    for id in ids {
        let _already_gone = listener.RemoveNotification(id.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|&line| line.to_owned()).collect()
    }

    #[test]
    fn the_first_text_is_the_title_and_the_rest_the_body() {
        assert_eq!(
            title_and_body(&texts(&["Ana", "Hola,\r\n¿vienes?", "Grupo"])),
            Some(("Ana".to_owned(), "Hola, ¿vienes? Grupo".to_owned()))
        );
        assert_eq!(
            title_and_body(&texts(&["", "Solo cuerpo"])),
            Some(("Solo cuerpo".to_owned(), String::new()))
        );
        assert_eq!(title_and_body(&texts(&[" ", ""])), None);
    }

    #[test]
    fn notifications_are_read_when_the_log_changes_or_after_a_while() {
        let start = Instant::now();
        let log = |length| {
            Some(LogState {
                length,
                modified: SystemTime::UNIX_EPOCH,
            })
        };
        let mut watch = ChangeWatch::default();
        assert!(watch.should_read(log(1), start));
        assert!(!watch.should_read(log(1), start + CHECK_EVERY));
        assert!(watch.should_read(log(2), start + CHECK_EVERY * 2));
        assert!(!watch.should_read(log(2), start + CHECK_EVERY * 3));
        assert!(watch.should_read(log(2), start + CHECK_EVERY * 2 + READ_ANYWAY_AFTER));
    }

    fn list_of(ids: &[u32]) -> NotificationList {
        let notifications = ids.iter().map(|&id| Notification {
            id: NotificationId(id),
            app: NotifyingApp {
                user_model_id: "chat".to_owned(),
                name: "Chat".to_owned(),
            },
            title: "Hola".to_owned(),
            body: String::new(),
            at: Timestamp::from_unix_seconds(1_900_000_000),
        });
        NotificationList {
            notifications: notifications.collect(),
            icons: HashMap::new(),
        }
    }

    #[test]
    fn an_answer_from_before_the_last_dismissal_brings_nothing_back() {
        let (requests, _inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        let mut watcher = NotificationWatcher {
            requests,
            answers,
            list: Some(list_of(&[1, 2, 3])),
            denied: false,
            asked_at: None,
            waiting: false,
            sent: 0,
        };
        watcher.dismiss(NotificationId(1));
        watcher.dismiss(NotificationId(2));
        let answer = |number, ids: &[u32]| {
            let content = Answer::List(list_of(ids));
            outbox.send(Numbered { number, content }).expect("sent");
        };
        answer(1, &[2, 3]);
        assert_eq!(watcher.list(), Some(&list_of(&[3])));
        assert!(watcher.waiting);
        answer(2, &[3, 4]);
        assert_eq!(watcher.list(), Some(&list_of(&[3, 4])));
        assert!(!watcher.waiting);
    }

    #[test]
    fn a_failed_read_is_tried_again_at_the_next_check() {
        let start = Instant::now();
        let log = Some(LogState {
            length: 1,
            modified: SystemTime::UNIX_EPOCH,
        });
        let mut watch = ChangeWatch::default();
        assert!(watch.should_read(log, start));
        watch.read_failed();
        assert!(watch.should_read(log, start + CHECK_EVERY));
        assert!(!watch.should_read(log, start + CHECK_EVERY * 2));
    }

    #[test]
    fn without_the_log_every_check_reads() {
        let start = Instant::now();
        let mut watch = ChangeWatch::default();
        assert!(watch.should_read(None, start));
        assert!(watch.should_read(None, start + CHECK_EVERY));
    }

    #[test]
    fn windows_times_become_unix_seconds() {
        let time = DateTime {
            universal_time: (SECONDS_FROM_1601_TO_1970 + 1_900_000_000) * TICKS_PER_SECOND + 5,
        };
        assert_eq!(
            timestamp_of(time),
            Timestamp::from_unix_seconds(1_900_000_000)
        );
    }

    #[test]
    #[ignore = "reads the notifications of this computer"]
    fn notifications_can_be_read_without_a_package() {
        let started = Instant::now();
        let list = read(None).expect("access to the notifications");
        println!("{} read in {:?}", list.len(), started.elapsed());
        let again = Instant::now();
        let known = NotificationList {
            notifications: list,
            icons: HashMap::new(),
        };
        let second = read(Some(&known)).expect("second read");
        println!("second read in {:?}", again.elapsed());
        assert_eq!(second.len(), known.notifications.len());
    }
}
