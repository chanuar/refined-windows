use std::collections::HashMap;

use refined_windows_core::accessibility::Label;
use refined_windows_core::dock::DockCommand;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::{Notification, NotificationCommand, newest_by_app};
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, TextMetrics, TextStyle, Weight,
};

use crate::card_scenes::wrapped;
use crate::language::{Language, Locale};
use crate::panel_scenes::Column;
use crate::theme::{Palette, style};

pub(crate) const NOTIFICATIONS_WIDTH: f32 = 392.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 12.0;
const MOST_PER_APP: usize = 3;
const MOST: usize = 8;
const BODY_LINES: usize = 2;
const GROUP_GAP: f32 = 12.0;
const ICON_SIZE: f32 = 18.0;
const ICON_GAP: f32 = 8.0;
const ROW_INSET: f32 = 8.0;
const ROW_PADDING: f32 = 6.0;
const CLOSE_AREA: f32 = 24.0;
const CLOSE_ARM: f32 = 3.5;
const CLOSE_STROKE: f32 = 1.5;
const LINK_HEIGHT: f32 = 34.0;
const LINK_INSET: f32 = 8.0;

pub(crate) struct NotificationsPanel<'a> {
    pub(crate) notifications: &'a [Notification],
    pub(crate) icons: &'a HashMap<String, Option<Artwork>>,
}

pub(crate) fn notifications_panel(
    panel: &NotificationsPanel<'_>,
    when: impl Fn(&Notification) -> String,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(
        metrics,
        palette,
        NOTIFICATIONS_WIDTH,
        PADDING_X,
        PADDING_TOP,
    );
    draw_header(&mut column, !panel.notifications.is_empty(), locale);
    let groups = newest_by_app(panel.notifications, MOST_PER_APP, MOST);
    if groups.is_empty() {
        column.gap(GROUP_GAP);
        column.line(
            locale.pick("No tienes notificaciones", "No notifications"),
            style(13.0, Weight::Regular, palette.secondary()),
        );
    }
    let mut shown = 0;
    for group in groups {
        column.gap(GROUP_GAP);
        column.divider();
        column.gap(GROUP_GAP);
        let icon = panel
            .icons
            .get(&group.app.user_model_id)
            .and_then(Option::as_ref);
        draw_app(
            &mut column,
            or_unknown(&group.app.name, locale.pick("Aplicación", "App")),
            icon,
        );
        shown += group.notifications.len();
        for notification in group.notifications {
            draw_row(&mut column, notification, &when(notification), locale);
        }
    }
    column.gap(GROUP_GAP);
    column.divider();
    column.gap(4.0);
    draw_windows_link(&mut column, panel.notifications.len() - shown, locale);
    column.into_scene(NOTIFICATIONS_WIDTH, PADDING_BOTTOM)
}

fn draw_header(column: &mut Column<'_>, can_dismiss: bool, locale: Locale) {
    let palette = column.palette;
    let title = style(16.0, Weight::Semibold, palette.text());
    let heading = locale.pick("Notificaciones", "Notifications");
    let dismiss_all = locale.pick("Borrar todas", "Clear all");
    if !can_dismiss {
        column.line(heading, title);
        return;
    }
    let link = style(12.0, Weight::Regular, palette.link);
    let top = column.y;
    let width = column.measure(dismiss_all, link).width;
    column.spread(heading, title, dismiss_all, link);
    column.hits.push(HitArea {
        area: Area::new(
            column.right - width - LINK_INSET,
            top - LINK_INSET / 2.0,
            width + LINK_INSET * 2.0,
            column.y - top + LINK_INSET,
        ),
        action: Action::Notifications(NotificationCommand::DismissAll),
    });
}

fn or_unknown<'a>(text: &'a str, unknown: &'a str) -> &'a str {
    if text.is_empty() { unknown } else { text }
}

fn draw_app(column: &mut Column<'_>, name: &str, icon: Option<&Artwork>) {
    let name_style = style(12.0, Weight::Semibold, column.palette.secondary());
    let height = column.measure(name, name_style).height;
    let mut left = column.left;
    if let Some(artwork) = icon {
        column.shapes.push(Shape::Image {
            area: Area::new(left, column.y, ICON_SIZE, ICON_SIZE),
            radius: 0.0,
            artwork: artwork.clone(),
        });
        left += ICON_SIZE + ICON_GAP;
    }
    let top = column.y;
    column.gap((ICON_SIZE - height) / 2.0);
    column.text_at(name, name_style, left, Some(column.right - left));
    column.y = top + ICON_SIZE + 2.0;
}

fn draw_row(column: &mut Column<'_>, notification: &Notification, when: &str, locale: Locale) {
    let palette = column.palette;
    let top = column.y;
    column.gap(ROW_PADDING);
    let shown_title = or_unknown(
        &notification.title,
        locale.pick("Notificación sin texto", "Notification without text"),
    );
    let title = style(13.0, Weight::Regular, palette.text());
    let quiet = style(12.0, Weight::Regular, palette.secondary());
    let text_right = column.right - CLOSE_AREA;
    let when_width = column.measure(when, quiet).width;
    let title_room = (text_right - when_width - ICON_GAP - column.left).max(0.0);
    column.text_at(when, quiet, text_right - when_width, None);
    let size = column.text_at(shown_title, title, column.left, Some(title_room));
    column.gap(size.height);
    for line in body_lines(column, &notification.body, quiet, text_right - column.left) {
        let size = column.text_at(&line, quiet, column.left, Some(text_right - column.left));
        column.gap(size.height);
    }
    column.gap(ROW_PADDING);
    let close = Area::new(
        column.right - CLOSE_AREA + ROW_INSET,
        top + ROW_PADDING - 3.0,
        CLOSE_AREA,
        CLOSE_AREA,
    );
    draw_cross(column, close);
    column.labels.push(Label {
        area: close,
        text: format!("{}: {shown_title}", locale.pick("Borrar", "Clear")),
        checked: None,
    });
    column.hits.push(HitArea {
        area: close,
        action: Action::Notifications(NotificationCommand::Dismiss(notification.id)),
    });
    column.hits.push(HitArea {
        area: Area::new(
            column.left - ROW_INSET,
            top,
            column.width() + ROW_INSET * 2.0,
            column.y - top,
        ),
        action: Action::Notifications(NotificationCommand::OpenApp(
            notification.app.user_model_id.clone(),
        )),
    });
}

fn body_lines(column: &Column<'_>, body: &str, quiet: TextStyle, room: f32) -> Vec<String> {
    let mut lines = wrapped(body, room, |text| column.measure(text, quiet).width);
    if lines.len() > BODY_LINES {
        let rest = lines.split_off(BODY_LINES - 1);
        lines.push(rest.join(" "));
    }
    lines
}

fn draw_cross(column: &mut Column<'_>, area: Area) {
    let (x, y) = (area.left + area.width / 2.0, area.top + area.height / 2.0);
    for rise in [CLOSE_ARM, -CLOSE_ARM] {
        column.shapes.push(Shape::Line {
            from: Point {
                x: x - CLOSE_ARM,
                y: y - rise,
            },
            to: Point {
                x: x + CLOSE_ARM,
                y: y + rise,
            },
            stroke: CLOSE_STROKE,
            color: column.palette.secondary(),
        });
    }
}

fn draw_windows_link(column: &mut Column<'_>, left_out: usize, locale: Locale) {
    let label = match left_out {
        0 => locale
            .pick(
                "Abrir el centro de Windows",
                "Open the Windows notification center",
            )
            .to_owned(),
        more => match locale.language {
            Language::Spanish => format!("Ver {more} más en el centro de Windows"),
            Language::English => format!("See {more} more in the notification center"),
        },
    };
    let label_style = style(13.0, Weight::Regular, column.palette.label());
    let height = column.measure(&label, label_style).height;
    let top = column.y;
    column.gap((LINK_HEIGHT - height) / 2.0);
    column.text_at(&label, label_style, column.left, Some(column.width()));
    column.hits.push(HitArea {
        area: Area::new(
            column.left - ROW_INSET,
            top,
            column.width() + ROW_INSET * 2.0,
            LINK_HEIGHT,
        ),
        action: Action::Dock(DockCommand::OpenNotifications),
    });
    column.y = top + LINK_HEIGHT;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use refined_windows_core::notifications::{NotificationId, NotifyingApp};
    use refined_windows_core::time::Timestamp;

    fn notification(id: u32, app: &str, body: &str) -> Notification {
        Notification {
            id: NotificationId(id),
            app: NotifyingApp {
                user_model_id: app.to_owned(),
                name: app.to_owned(),
            },
            title: format!("Aviso {id}"),
            body: body.to_owned(),
            at: Timestamp::from_unix_seconds(i64::from(id)),
        }
    }

    fn scene(notifications: &[Notification]) -> Scene {
        notifications_panel(
            &NotificationsPanel {
                notifications,
                icons: &HashMap::new(),
            },
            |_| "9:05".to_owned(),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        )
    }

    fn texts(scene: &Scene) -> Vec<&str> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_empty_panel_says_so_and_has_nothing_to_delete() {
        let scene = scene(&[]);
        assert!(texts(&scene).contains(&"No tienes notificaciones"));
        assert_eq!(
            scene.hits.iter().map(|hit| &hit.action).collect::<Vec<_>>(),
            vec![&Action::Dock(DockCommand::OpenNotifications)]
        );
    }

    #[test]
    fn a_row_opens_its_app_and_its_cross_deletes_it() {
        let scene = scene(&[notification(7, "Correo", "Hola")]);
        let open = Action::Notifications(NotificationCommand::OpenApp("Correo".to_owned()));
        let dismiss = Action::Notifications(NotificationCommand::Dismiss(NotificationId(7)));
        let area_of = |action: &Action| {
            scene
                .hits
                .iter()
                .find(|hit| hit.action == *action)
                .map(|hit| hit.area)
                .expect("a hit area")
        };
        let middle = |area: Area| Point {
            x: area.left + area.width / 2.0,
            y: area.top + area.height / 2.0,
        };
        assert_eq!(
            scene.hit(middle(area_of(&dismiss))).map(|hit| &hit.action),
            Some(&dismiss)
        );
        assert_eq!(
            scene.hit(middle(area_of(&open))).map(|hit| &hit.action),
            Some(&open)
        );
    }

    #[test]
    fn a_long_list_is_cut_and_says_how_many_are_left() {
        let list: Vec<Notification> = (0..30)
            .map(|id| notification(id, &format!("App {}", id % 2), "Hola"))
            .collect();
        let scene = scene(&list);
        assert!(texts(&scene).contains(&"Ver 24 más en el centro de Windows"));
        assert!(scene.size.height < 700.0);
    }

    #[test]
    fn a_long_body_takes_two_lines_and_keeps_every_word_in_them() {
        let body = "palabra ".repeat(60);
        let scene = scene(&[notification(1, "Correo", &body)]);
        let lines: Vec<&str> = texts(&scene)
            .into_iter()
            .filter(|text| text.contains("palabra"))
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.join(" "), body.trim());
    }
}
