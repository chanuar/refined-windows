use crate::time::Timestamp;

const MAX_COUNTED: usize = 99;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NotifyingApp {
    pub user_model_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: NotificationId,
    pub app: NotifyingApp,
    pub title: String,
    pub body: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationCommand {
    Open(NotificationId),
    Dismiss(NotificationId),
    DismissApp(String),
    DismissAll,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AppNotifications<'a> {
    pub app: &'a NotifyingApp,
    pub notifications: Vec<&'a Notification>,
}

pub fn count_label(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=MAX_COUNTED => Some(count.to_string()),
        _ => Some(format!("{MAX_COUNTED}+")),
    }
}

pub fn newest_by_app(notifications: &[Notification]) -> Vec<AppNotifications<'_>> {
    let mut sorted: Vec<&Notification> = notifications.iter().collect();
    sorted.sort_by_key(|notification| std::cmp::Reverse((notification.at, notification.id.0)));
    let mut groups: Vec<AppNotifications<'_>> = Vec::new();
    for notification in sorted {
        match groups
            .iter_mut()
            .find(|group| group.app.user_model_id == notification.app.user_model_id)
        {
            Some(group) => group.notifications.push(notification),
            None => groups.push(AppNotifications {
                app: &notification.app,
                notifications: vec![notification],
            }),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: u32, app: &str, at: i64) -> Notification {
        Notification {
            id: NotificationId(id),
            app: NotifyingApp {
                user_model_id: app.to_owned(),
                name: app.to_uppercase(),
            },
            title: format!("Aviso {id}"),
            body: String::new(),
            at: Timestamp::from_unix_seconds(at),
        }
    }

    fn shown(groups: &[AppNotifications<'_>]) -> Vec<(String, Vec<u32>)> {
        groups
            .iter()
            .map(|group| {
                (
                    group.app.user_model_id.clone(),
                    group.notifications.iter().map(|one| one.id.0).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn the_app_with_the_newest_notification_comes_first() {
        let list = [
            notification(1, "mail", 10),
            notification(2, "chat", 30),
            notification(3, "mail", 40),
            notification(4, "chat", 20),
        ];
        assert_eq!(
            shown(&newest_by_app(&list)),
            vec![
                ("mail".to_owned(), vec![3, 1]),
                ("chat".to_owned(), vec![2, 4])
            ]
        );
    }

    #[test]
    fn notifications_of_the_same_second_keep_the_newest_first() {
        let list: Vec<Notification> = (0..3).map(|id| notification(id, "chat", 100)).collect();
        assert_eq!(
            shown(&newest_by_app(&list)),
            vec![("chat".to_owned(), vec![2, 1, 0])]
        );
        assert_eq!(shown(&newest_by_app(&[])), Vec::new());
    }

    #[test]
    fn the_count_hides_at_zero_and_stops_at_99() {
        assert_eq!(count_label(0), None);
        assert_eq!(count_label(1).as_deref(), Some("1"));
        assert_eq!(count_label(99).as_deref(), Some("99"));
        assert_eq!(count_label(100).as_deref(), Some("99+"));
    }
}
