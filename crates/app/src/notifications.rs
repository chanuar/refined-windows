use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::dock::AppId;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::{Notification, NotificationId, NotifyingApp};
use refined_windows_core::time::Timestamp;
use windows::Foundation::DateTime;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::Result;

use crate::app_icons;
use crate::open_windows::{self, AppSource};
use crate::toast;

const POLL_EVERY: Duration = Duration::from_secs(5);
const UNNAMED_APP: &str = "Aplicación";
const TICKS_PER_SECOND: i64 = 10_000_000;
const SECONDS_FROM_1601_TO_1970: i64 = 11_644_473_600;

enum Request {
    Read,
    Dismiss(Vec<NotificationId>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NotificationList {
    pub(crate) notifications: Vec<Notification>,
    pub(crate) icons: HashMap<String, Option<Artwork>>,
}

pub(crate) struct NotificationWatcher {
    requests: Sender<Request>,
    lists: Receiver<Option<NotificationList>>,
    list: Option<NotificationList>,
    asked_at: Option<Instant>,
    waiting: bool,
}

impl NotificationWatcher {
    pub(crate) fn start(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let (outbox, lists) = mpsc::channel();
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
            lists,
            list: None,
            asked_at: None,
            waiting: false,
        })
    }

    pub(crate) fn list(&mut self) -> Option<&NotificationList> {
        for list in self.lists.try_iter() {
            self.waiting = false;
            self.list = list;
        }
        self.list.as_ref()
    }

    pub(crate) fn read_if_due(&mut self) {
        let due = self.asked_at.is_none_or(|at| at.elapsed() >= POLL_EVERY);
        if due && !self.waiting && self.requests.send(Request::Read).is_ok() {
            self.waiting = true;
            self.asked_at = Some(Instant::now());
        }
    }

    pub(crate) fn dismiss(&mut self, id: NotificationId) {
        self.dismiss_those(|notification| notification.id == id);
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
        if self.requests.send(Request::Dismiss(ids)).is_ok() {
            self.waiting = true;
        }
    }
}

fn serve(
    inbox: &Receiver<Request>,
    outbox: &Sender<Option<NotificationList>>,
    on_change: impl Fn(),
) {
    let mut previous = None;
    let mut icons = HashMap::new();
    for request in inbox {
        if let Request::Dismiss(ids) = &request {
            dismiss(ids);
        }
        let list = read(previous.as_ref()).ok().map(|notifications| {
            load_missing_icons(&mut icons, &notifications);
            NotificationList {
                notifications,
                icons: icons.clone(),
            }
        });
        let changed = list != previous;
        previous.clone_from(&list);
        if outbox.send(list).is_err() {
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
        Err(windows::Win32::Foundation::E_ACCESSDENIED.into())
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
            previous
                .and_then(|list| {
                    list.notifications
                        .iter()
                        .find(|known| known.id == id && known.at == at)
                        .cloned()
                })
                .or_else(|| describe(&one, id, at))
        })
        .collect())
}

fn describe(one: &UserNotification, id: NotificationId, at: Timestamp) -> Option<Notification> {
    let app = one.AppInfo().ok();
    let user_model_id = app
        .as_ref()
        .and_then(|app| app.AppUserModelId().ok())
        .unwrap_or_default();
    let name = app
        .and_then(|app| app.DisplayInfo().ok()?.DisplayName().ok())
        .filter(|name| !name.is_empty())
        .map_or_else(|| UNNAMED_APP.to_owned(), |name| name.to_string_lossy());
    let texts = texts_of(one).unwrap_or_default();
    let (title, body) = title_and_body(&texts)?;
    Some(Notification {
        id,
        app: NotifyingApp {
            user_model_id: user_model_id.to_string_lossy(),
            name,
        },
        title,
        body,
        at,
    })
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
    let app = AppId::new(user_model_id);
    match open_windows::open_windows()
        .iter()
        .find(|open| open.dock.app == app)
    {
        Some(open) => open_windows::activate(open.dock.id),
        None if app_icons::is_installed(user_model_id) => {
            open_windows::launch(&format!("shell:AppsFolder\\{user_model_id}"));
        }
        None => {}
    }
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
