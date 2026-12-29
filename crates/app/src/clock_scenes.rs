use std::collections::{HashMap, HashSet};

use refined_windows_core::accessibility::Label;
use refined_windows_core::clock_panel::ClockPanelCommand;
use refined_windows_core::dock::DockCommand;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::{
    AppNotifications, Notification, NotificationCommand, newest_by_app,
};
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, TextMetrics, TextStyle, Wave, Weight, WheelArea,
};
use refined_windows_core::scroll::ListName;

use crate::calendar::{Day, Month};
use crate::card_scenes::wrapped;
use crate::format;
use crate::language::{Language, Locale};
use crate::local_time::{LocalDateTime, Weekday};
use crate::panel_rows::{ROW_HEIGHT, ROW_INSET, draw_link};
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::settings_panel::NOTIFICATIONS_DENIED_NOTE;
use crate::theme::{Palette, icon_style, style};

const PANEL_WIDTH: f32 = 392.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 10.0;
const HEADER_GAP: f32 = 12.0;
const LINE_GAP: f32 = 8.0;

const TALLEST_LIST: f32 = 372.0;
const SHORTEST_LIST: f32 = 110.0;
const SHOWN_PER_APP: usize = 1;
const BODY_LINES: usize = 2;
const GROUP_GAP: f32 = 10.0;
const ICON_SIZE: f32 = 18.0;
const ICON_GAP: f32 = 8.0;
const APP_HEIGHT: f32 = 24.0;
const ROW_PADDING: f32 = 6.0;
const MORE_HEIGHT: f32 = 26.0;
pub(crate) const CLOSE_AREA: f32 = 24.0;
const CLOSE_ARM: f32 = 3.5;
const CLOSE_STROKE: f32 = 1.5;

const CALENDAR_GAP: f32 = 8.0;
const MONTH_HEIGHT: f32 = 36.0;
const MONTH_BUTTON: f32 = 32.0;
const MONTH_GLYPH: f32 = 11.0;
const INITIALS_HEIGHT: f32 = 24.0;
const DAY_HEIGHT: f32 = 34.0;
const TODAY_RADIUS: f32 = 16.0;
const OTHER_MONTH_ALPHA: u8 = 140;
const PREVIOUS: char = '\u{E76B}';
const NEXT: char = '\u{E76C}';
const FOLD: char = '\u{E70D}';
const UNFOLD: char = '\u{E70E}';
const LINK_GAP: f32 = 4.0;
const MOON: char = '\u{E708}';
const MOON_GLYPH: f32 = 16.0;
const MOON_RADIUS: f32 = 15.0;

pub(crate) enum Notices<'a> {
    Off,
    Denied,
    Reading,
    List {
        notifications: &'a [Notification],
        icons: &'a HashMap<String, Option<Artwork>>,
    },
}

pub(crate) struct ClockPanel<'a> {
    pub(crate) notices: Notices<'a>,
    pub(crate) open_apps: &'a HashSet<String>,
    pub(crate) scrolled: f32,
    pub(crate) today: LocalDateTime,
    pub(crate) months_away: i32,
    pub(crate) show_calendar: bool,
    /// Unknown when Windows does not tell.
    pub(crate) do_not_disturb: Option<bool>,
    pub(crate) room: f32,
}

pub(crate) fn clock_panel(
    panel: &ClockPanel<'_>,
    when: impl Fn(&Notification) -> String,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> (Scene, ListLayout) {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    let has_notifications = matches!(
        &panel.notices,
        Notices::List { notifications, .. } if !notifications.is_empty()
    );
    let wave = draw_header(&mut column, panel.do_not_disturb, has_notifications, locale);
    column.gap(HEADER_GAP);
    let mut wheels = Vec::new();
    let mut layout = ListLayout::default();
    match &panel.notices {
        Notices::Off => draw_off(&mut column, locale),
        Notices::Denied => draw_lines(
            &mut column,
            locale.pick(&NOTIFICATIONS_DENIED_NOTE[0], &NOTIFICATIONS_DENIED_NOTE[1]),
        ),
        Notices::Reading => draw_lines(
            &mut column,
            &[locale.pick("Leyendo las notificaciones", "Reading the notifications")],
        ),
        Notices::List {
            notifications: [], ..
        } => draw_lines(
            &mut column,
            &[locale.pick("No tienes notificaciones", "No notifications")],
        ),
        Notices::List {
            notifications,
            icons,
        } => {
            let list = NoticeList {
                groups: newest_by_app(notifications),
                icons,
                open_apps: panel.open_apps,
                when: &when,
                locale,
            };
            let view = ListView {
                name: ListName::Notifications,
                top: column.y,
                tallest: (panel.room - column.y - height_below(panel.show_calendar))
                    .clamp(SHORTEST_LIST, TALLEST_LIST),
                scrolled: panel.scrolled,
            };
            layout = list.draw(&mut column, view);
        }
    }
    column.divider();
    let calendar_top = column.y;
    draw_calendar(&mut column, panel, locale);
    if panel.show_calendar {
        wheels.push(WheelArea {
            area: Area::new(0.0, calendar_top, PANEL_WIDTH, column.y - calendar_top),
            up: Action::ClockPanel(ClockPanelCommand::MoveMonths(-1)),
            down: Action::ClockPanel(ClockPanelCommand::MoveMonths(1)),
        });
    }
    column.divider();
    column.gap(LINK_GAP);
    draw_link(
        &mut column,
        locale.pick(
            "Sesión de concentración en Windows",
            "Focus session in Windows",
        ),
        Action::Dock(DockCommand::OpenNotifications),
    );
    let mut scene = column.into_scene(PANEL_WIDTH, PADDING_BOTTOM);
    scene.wheels = wheels;
    scene.list = layout.scroll;
    scene.wave = wave;
    (scene, layout)
}

fn height_below(show_calendar: bool) -> f32 {
    let mut weeks = 0.0;
    if show_calendar {
        weeks = INITIALS_HEIGHT;
        for _ in 0..Month::WEEKS {
            weeks += DAY_HEIGHT;
        }
    }
    let calendar = CALENDAR_GAP + MONTH_HEIGHT + weeks + CALENDAR_GAP;
    1.0 + calendar + 1.0 + LINK_GAP + ROW_HEIGHT + PADDING_BOTTOM
}

fn draw_header(
    column: &mut Column<'_>,
    do_not_disturb: Option<bool>,
    can_dismiss: bool,
    locale: Locale,
) -> Option<Wave> {
    let palette = column.palette;
    let title = style(16.0, Weight::Semibold, palette.text());
    let top = column.y;
    let height = column
        .text_at(
            locale.pick("Notificaciones", "Notifications"),
            title,
            column.left,
            None,
        )
        .height;
    let mut right = column.right;
    let wave = do_not_disturb.and_then(|on| {
        let area = Area::new(
            column.right + ROW_INSET - MONTH_BUTTON,
            top + (height - MONTH_BUTTON) / 2.0,
            MONTH_BUTTON,
            MONTH_BUTTON,
        );
        right = area.left - ROW_INSET;
        draw_do_not_disturb(column, on, area, locale)
    });
    if can_dismiss {
        let dismiss_all = locale.pick("Borrar todas", "Clear all");
        let link = style(12.0, Weight::Regular, palette.link);
        let size = column.measure(dismiss_all, link);
        let left = right - size.width;
        column.y = top + (height - size.height) / 2.0;
        column.text_at(dismiss_all, link, left, None);
        column.hits.push(HitArea {
            area: Area::new(
                left - ROW_INSET,
                top - ROW_INSET / 2.0,
                size.width + ROW_INSET * 2.0,
                height + ROW_INSET,
            ),
            action: Action::Notifications(NotificationCommand::DismissAll),
        });
    }
    column.y = top + height;
    wave
}

fn draw_do_not_disturb(
    column: &mut Column<'_>,
    on: bool,
    area: Area,
    locale: Locale,
) -> Option<Wave> {
    let palette = column.palette;
    let center = Point {
        x: area.left + area.width / 2.0,
        y: area.top + area.height / 2.0,
    };
    let color = if on {
        column.shapes.push(Shape::Circle {
            center,
            radius: MOON_RADIUS,
            fill: palette.mint,
        });
        palette.on_accent
    } else {
        palette.secondary()
    };
    let glyph = icon_style(MOON_GLYPH, color);
    centered(column, &MOON.to_string(), glyph, area);
    column.labels.push(Label {
        area,
        text: locale.pick("No molestar", "Do not disturb").to_owned(),
        checked: Some(on),
    });
    column.hits.push(HitArea {
        area,
        action: Action::ClockPanel(ClockPanelCommand::ToggleDoNotDisturb),
    });
    on.then_some(Wave {
        center,
        color: palette.mint,
    })
}

fn draw_lines(column: &mut Column<'_>, lines: &[&str]) {
    let quiet = style(13.0, Weight::Regular, column.palette.secondary());
    for line in lines {
        column.line(line, quiet);
    }
    column.gap(HEADER_GAP);
}

fn draw_off(column: &mut Column<'_>, locale: Locale) {
    let text = locale.pick(
        "La lectura de notificaciones está desactivada.",
        "Reading the notifications is turned off.",
    );
    let quiet = style(13.0, Weight::Regular, column.palette.secondary());
    column.line(text, quiet);
    column.gap(LINE_GAP / 2.0);
    let turn_on = locale.pick("Activar", "Turn on");
    let link = style(13.0, Weight::Semibold, column.palette.link);
    let size = column.measure(turn_on, link);
    let area = Area::new(
        column.left - ROW_INSET,
        column.y,
        size.width + ROW_INSET * 2.0,
        size.height + LINE_GAP,
    );
    column.gap(LINE_GAP / 2.0);
    column.line(turn_on, link);
    column.gap(LINE_GAP / 2.0);
    column.hits.push(HitArea {
        area,
        action: Action::Toggle(Preference::CountNotifications),
    });
    column.gap(LINE_GAP);
}

struct NoticeList<'a> {
    groups: Vec<AppNotifications<'a>>,
    icons: &'a HashMap<String, Option<Artwork>>,
    open_apps: &'a HashSet<String>,
    when: &'a dyn Fn(&Notification) -> String,
    locale: Locale,
}

impl NoticeList<'_> {
    fn draw(&self, column: &mut Column<'_>, view: ListView) -> ListLayout {
        draw_list(column, view, |rows| {
            for group in &self.groups {
                self.draw_group(rows, group);
            }
        })
    }

    fn draw_group(&self, rows: &mut Rows<'_>, group: &AppNotifications<'_>) {
        rows.unless_hidden(|rows| {
            rows.column.divider();
            rows.column.gap(GROUP_GAP);
            self.draw_app(rows, group);
        });
        let is_open = self.open_apps.contains(&group.app.user_model_id);
        let shown = if is_open {
            group.notifications.len()
        } else {
            SHOWN_PER_APP
        };
        for notification in group.notifications.iter().take(shown) {
            rows.unless_hidden(|rows| self.draw_notification(rows, notification));
        }
        if group.notifications.len() > SHOWN_PER_APP {
            rows.unless_hidden(|rows| self.draw_more(rows, group, is_open));
        }
        rows.column.gap(GROUP_GAP);
    }

    fn draw_app(&self, rows: &mut Rows<'_>, group: &AppNotifications<'_>) {
        let column = &mut rows.column;
        let top = column.y;
        let mut left = column.left;
        let icon = self.icons.get(&group.app.user_model_id);
        if let Some(artwork) = icon.and_then(Option::as_ref) {
            column.shapes.push(Shape::Image {
                area: Area::new(
                    left,
                    top + (APP_HEIGHT - ICON_SIZE) / 2.0,
                    ICON_SIZE,
                    ICON_SIZE,
                ),
                radius: 0.0,
                artwork: artwork.clone(),
            });
            left += ICON_SIZE + ICON_GAP;
        }
        let name = or_unknown(&group.app.name, self.locale.pick("Aplicación", "App"));
        let name_style = style(12.0, Weight::Semibold, column.palette.secondary());
        column.y = top + (APP_HEIGHT - column.measure(name, name_style).height) / 2.0;
        let mut right = column.right;
        let count = group.notifications.len();
        if count > SHOWN_PER_APP {
            let text = match self.locale.language {
                Language::Spanish => format!("Borrar las {count}"),
                Language::English => format!("Clear {count}"),
            };
            let link = style(12.0, Weight::Regular, column.palette.link);
            let width = column.measure(&text, link).width;
            right -= width;
            column.text_at(&text, link, right, None);
            rows.spots.push(Spot {
                area: Area::new(right - ROW_INSET, top, width + ROW_INSET * 2.0, APP_HEIGHT),
                name: format!("{text}: {name}"),
                action: Action::Notifications(NotificationCommand::DismissApp(
                    group.app.user_model_id.clone(),
                )),
            });
            right -= ICON_GAP;
        }
        column.text_at(name, name_style, left, Some(right - left));
        column.y = top + APP_HEIGHT;
    }

    fn draw_notification(&self, rows: &mut Rows<'_>, notification: &Notification) {
        let column = &mut rows.column;
        let palette = column.palette;
        let top = column.y;
        let when = (self.when)(notification);
        column.gap(ROW_PADDING);
        let title = or_unknown(
            &notification.title,
            self.locale
                .pick("Notificación sin texto", "Notification without text"),
        );
        let quiet = style(12.0, Weight::Regular, palette.secondary());
        let text_right = column.right - CLOSE_AREA;
        let when_width = column.measure(&when, quiet).width;
        let title_room = (text_right - when_width - ICON_GAP - column.left).max(0.0);
        column.text_at(&when, quiet, text_right - when_width, None);
        let size = column.text_at(
            title,
            style(13.0, Weight::Regular, palette.text()),
            column.left,
            Some(title_room),
        );
        column.gap(size.height);
        let room = text_right - column.left;
        for line in body_lines(column, &notification.body, quiet, room) {
            column.line(&line, quiet);
        }
        column.gap(ROW_PADDING);
        let close = Area::new(
            column.right - CLOSE_AREA + ROW_INSET,
            top + ROW_PADDING - 3.0,
            CLOSE_AREA,
            CLOSE_AREA,
        );
        draw_cross(column, close);
        rows.spots.push(Spot {
            area: close,
            name: format!("{}: {title}", self.locale.pick("Borrar", "Clear")),
            action: Action::Notifications(NotificationCommand::Dismiss(notification.id)),
        });
        let spoken = [title, &notification.body, &when];
        rows.spots.push(Spot {
            area: Area::new(
                column.left - ROW_INSET,
                top,
                column.width() + ROW_INSET * 2.0,
                column.y - top,
            ),
            name: spoken
                .into_iter()
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            action: Action::Notifications(NotificationCommand::Open(notification.id)),
        });
    }

    fn draw_more(&self, rows: &mut Rows<'_>, group: &AppNotifications<'_>, is_open: bool) {
        let left_out = group.notifications.len() - SHOWN_PER_APP;
        let text = match (is_open, self.locale.language) {
            (true, _) => self.locale.pick("Ver menos", "Show less").to_owned(),
            (false, Language::Spanish) => format!("Ver {left_out} más"),
            (false, Language::English) => format!("Show {left_out} more"),
        };
        let column = &mut rows.column;
        let link = style(12.0, Weight::Regular, column.palette.link);
        let size = column.measure(&text, link);
        let top = column.y;
        column.y = top + (MORE_HEIGHT - size.height) / 2.0;
        column.text_at(&text, link, column.left, None);
        column.y = top + MORE_HEIGHT;
        rows.spots.push(Spot {
            area: Area::new(
                column.left - ROW_INSET,
                top,
                size.width + ROW_INSET * 2.0,
                MORE_HEIGHT,
            ),
            name: format!("{text}: {}", group.app.name),
            action: Action::ClockPanel(ClockPanelCommand::ToggleApp(
                group.app.user_model_id.clone(),
            )),
        });
    }
}

fn or_unknown<'a>(text: &'a str, unknown: &'a str) -> &'a str {
    if text.is_empty() { unknown } else { text }
}

fn body_lines(column: &Column<'_>, body: &str, quiet: TextStyle, room: f32) -> Vec<String> {
    let mut lines = wrapped(body, room, |text| column.measure(text, quiet).width);
    if lines.len() > BODY_LINES {
        let rest = lines.split_off(BODY_LINES - 1);
        lines.push(rest.join(" "));
    }
    lines
}

pub(crate) fn draw_cross(column: &mut Column<'_>, area: Area) {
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

fn draw_calendar(column: &mut Column<'_>, panel: &ClockPanel<'_>, locale: Locale) {
    column.gap(CALENDAR_GAP);
    let month = Month::away_from(panel.today, panel.months_away, locale.first_day);
    draw_month_bar(column, panel, &month, locale);
    if panel.show_calendar {
        draw_initials(column, locale);
        for week in &month.weeks {
            draw_week(column, week);
        }
    }
    column.gap(CALENDAR_GAP);
}

fn draw_month_bar(column: &mut Column<'_>, panel: &ClockPanel<'_>, month: &Month, locale: Locale) {
    let top = column.y;
    let title = if panel.show_calendar {
        format::month_and_year(month.number, month.year, locale)
    } else {
        format::long_date(panel.today, locale)
    };
    let heading = style(14.0, Weight::Semibold, column.palette.text());
    let size = column.measure(&title, heading);
    column.y = top + (MONTH_HEIGHT - size.height) / 2.0;
    column.text_at(&title, heading, column.left, None);
    let fold = if panel.show_calendar {
        (
            FOLD,
            locale.pick("Plegar el calendario", "Collapse the calendar"),
            ClockPanelCommand::ToggleCalendar,
        )
    } else {
        (
            UNFOLD,
            locale.pick("Desplegar el calendario", "Expand the calendar"),
            ClockPanelCommand::ToggleCalendar,
        )
    };
    let moves = [
        (
            PREVIOUS,
            locale.pick("Mes anterior", "Previous month"),
            ClockPanelCommand::MoveMonths(-1),
        ),
        (
            NEXT,
            locale.pick("Mes siguiente", "Next month"),
            ClockPanelCommand::MoveMonths(1),
        ),
    ];
    let shown = moves.into_iter().filter(|_| panel.show_calendar);
    let buttons: Vec<_> = shown.chain([fold]).collect();
    let mut left = column.right + ROW_INSET;
    for (glyph, name, command) in buttons.into_iter().rev() {
        left -= MONTH_BUTTON;
        let area = Area::new(
            left,
            top + (MONTH_HEIGHT - MONTH_BUTTON) / 2.0,
            MONTH_BUTTON,
            MONTH_BUTTON,
        );
        let glyph_style = icon_style(MONTH_GLYPH, column.palette.text());
        centered(column, &glyph.to_string(), glyph_style, area);
        push_button(column, area, name.to_owned(), command);
    }
    let bar = Area::new(
        column.left - ROW_INSET,
        top,
        left - column.left + ROW_INSET,
        MONTH_HEIGHT,
    );
    let (name, command) = if panel.show_calendar && panel.months_away != 0 {
        (
            locale.pick("volver a hoy", "back to today"),
            ClockPanelCommand::ShowThisMonth,
        )
    } else if panel.show_calendar {
        (
            locale.pick("plegar el calendario", "collapse the calendar"),
            ClockPanelCommand::ToggleCalendar,
        )
    } else {
        (
            locale.pick("desplegar el calendario", "expand the calendar"),
            ClockPanelCommand::ToggleCalendar,
        )
    };
    push_button(column, bar, format!("{title}, {name}"), command);
    column.y = top + MONTH_HEIGHT;
}

fn push_button(column: &mut Column<'_>, area: Area, name: String, command: ClockPanelCommand) {
    column.labels.push(Label {
        area,
        text: name,
        checked: None,
    });
    column.hits.push(HitArea {
        area,
        action: Action::ClockPanel(command),
    });
}

fn draw_initials(column: &mut Column<'_>, locale: Locale) {
    let quiet = style(11.0, Weight::Regular, column.palette.secondary());
    let cells = cells(column, INITIALS_HEIGHT);
    for (weekday, area) in Weekday::week_from(locale.first_day).zip(cells) {
        centered(
            column,
            format::weekday_initial(weekday, locale),
            quiet,
            area,
        );
    }
    column.gap(INITIALS_HEIGHT);
}

fn draw_week(column: &mut Column<'_>, week: &[Day]) {
    let palette = column.palette;
    for (day, area) in week.iter().zip(cells(column, DAY_HEIGHT)) {
        if !day.in_month && !palette.has_faint_ink() {
            continue;
        }
        let (weight, color) = match (day.in_month, day.is_today) {
            (true, true) => (Weight::Semibold, palette.on_accent),
            (true, false) => (Weight::Regular, palette.text()),
            (false, _) => (Weight::Regular, palette.ink(OTHER_MONTH_ALPHA)),
        };
        if day.in_month && day.is_today {
            column.shapes.push(Shape::Circle {
                center: Point {
                    x: area.left + area.width / 2.0,
                    y: area.top + area.height / 2.0,
                },
                radius: TODAY_RADIUS,
                fill: palette.mint,
            });
        }
        centered(
            column,
            &day.number.to_string(),
            style(13.0, weight, color),
            area,
        );
    }
    column.gap(DAY_HEIGHT);
}

fn cells(column: &Column<'_>, height: f32) -> [Area; 7] {
    let width = column.width() / 7.0;
    [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        .map(|position| Area::new(column.left + position * width, column.y, width, height))
}

fn centered(column: &mut Column<'_>, text: &str, style: TextStyle, area: Area) {
    let size = column.measure(text, style);
    column.shapes.push(Shape::Text {
        origin: Point {
            x: area.left + (area.width - size.width) / 2.0,
            y: area.top + (area.height - size.height) / 2.0,
        },
        text: text.to_owned(),
        style,
        max_width: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;
    use refined_windows_core::accessibility::{Role, elements};
    use refined_windows_core::focus::{FocusStep, moved};
    use refined_windows_core::notifications::{NotificationId, NotifyingApp};
    use refined_windows_core::time::Timestamp;

    const PLENTY: f32 = 1_300.0;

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

    fn many(count: u32, apps: u32) -> Vec<Notification> {
        (0..count)
            .map(|id| notification(id, &format!("App {}", id % apps), "Hola"))
            .collect()
    }

    fn panel(open_apps: &HashSet<String>) -> ClockPanel<'_> {
        ClockPanel {
            notices: Notices::Off,
            open_apps,
            scrolled: 0.0,
            today: LocalDateTime::at(2026, 12, 27, 16, 3),
            months_away: 0,
            show_calendar: true,
            do_not_disturb: Some(false),
            room: PLENTY,
        }
    }

    fn drawn(panel: &ClockPanel<'_>, locale: Locale) -> (Scene, ListLayout) {
        clock_panel(
            panel,
            |_| "9:05".to_owned(),
            &Palette::dark(),
            &FixedWidthText,
            locale,
        )
    }

    fn with_list(
        notifications: &[Notification],
        open_apps: &[&str],
        scrolled: f32,
    ) -> (Scene, ListLayout) {
        let open_apps = open_apps.iter().map(|&app| app.to_owned()).collect();
        let icons = HashMap::new();
        drawn(
            &ClockPanel {
                notices: Notices::List {
                    notifications,
                    icons: &icons,
                },
                scrolled,
                ..panel(&open_apps)
            },
            SPANISH,
        )
    }

    fn texts_among(shapes: &[Shape]) -> Vec<&str> {
        shapes
            .iter()
            .flat_map(|shape| match shape {
                Shape::Text { text, .. } => vec![text.as_str()],
                Shape::Clipped { shapes, .. } => texts_among(shapes),
                _ => Vec::new(),
            })
            .collect()
    }

    fn texts(scene: &Scene) -> Vec<&str> {
        texts_among(&scene.shapes)
    }

    fn area_of(scene: &Scene, action: &Action) -> Area {
        scene
            .hits
            .iter()
            .find(|hit| hit.action == *action)
            .map(|hit| hit.area)
            .expect("a hit area")
    }

    fn open(id: u32) -> Action {
        Action::Notifications(NotificationCommand::Open(NotificationId(id)))
    }

    const fn middle(area: Area) -> Point {
        Point {
            x: area.left + area.width / 2.0,
            y: area.top + area.height / 2.0,
        }
    }

    #[test]
    fn the_whole_date_folds_the_calendar_and_comes_back_from_another_month() {
        let nothing = HashSet::new();
        let pressed_on_date = |show_calendar, months_away| {
            let panel = ClockPanel {
                months_away,
                show_calendar,
                ..panel(&nothing)
            };
            let (scene, _) = drawn(&panel, SPANISH);
            let area = elements(&scene)
                .into_iter()
                .find(|element| element.name.contains("calendario") || element.name.contains("hoy"))
                .expect("the date")
                .area;
            assert!(area.width > 200.0, "{area:?}");
            scene.hit(middle(area)).map(|hit| hit.action.clone())
        };
        let toggle = Some(Action::ClockPanel(ClockPanelCommand::ToggleCalendar));
        assert_eq!(pressed_on_date(true, 0), toggle);
        assert_eq!(pressed_on_date(false, 0), toggle);
        assert_eq!(pressed_on_date(false, 3), toggle);
        assert_eq!(
            pressed_on_date(true, 3),
            Some(Action::ClockPanel(ClockPanelCommand::ShowThisMonth))
        );
    }

    #[test]
    fn do_not_disturb_is_a_switch_that_sends_a_wave_only_while_on() {
        let nothing = HashSet::new();
        let shown = |do_not_disturb| {
            let panel = ClockPanel {
                do_not_disturb,
                ..panel(&nothing)
            };
            let (scene, _) = drawn(&panel, ENGLISH);
            let role = elements(&scene)
                .into_iter()
                .find(|element| element.name == "Do not disturb")
                .map(|element| element.role);
            (role, scene.wave.is_some())
        };
        assert_eq!(shown(None), (None, false));
        assert_eq!(
            shown(Some(false)),
            (Some(Role::Switch { on: false }), false)
        );
        assert_eq!(shown(Some(true)), (Some(Role::Switch { on: true }), true));
    }

    #[test]
    fn without_notifications_the_panel_says_why_and_keeps_the_calendar() {
        let nothing = HashSet::new();
        let icons = HashMap::new();
        let states = [
            (
                Notices::Off,
                "La lectura de notificaciones está desactivada.",
            ),
            (Notices::Denied, NOTIFICATIONS_DENIED_NOTE[0][0]),
            (Notices::Reading, "Leyendo las notificaciones"),
            (
                Notices::List {
                    notifications: &[],
                    icons: &icons,
                },
                "No tienes notificaciones",
            ),
        ];
        for (notices, message) in states {
            let (scene, _) = drawn(
                &ClockPanel {
                    notices,
                    ..panel(&nothing)
                },
                SPANISH,
            );
            let texts = texts(&scene);
            assert!(texts.contains(&message), "{message}");
            assert!(texts.contains(&"Diciembre de 2026"));
            assert!(!texts.contains(&"Borrar todas"));
        }
    }

    #[test]
    fn reading_can_be_turned_on_from_the_panel() {
        let nothing = HashSet::new();
        let (scene, _) = drawn(&panel(&nothing), SPANISH);
        let turn_on = Action::Toggle(Preference::CountNotifications);
        assert!(area_of(&scene, &turn_on).height > 0.0);
    }

    #[test]
    fn a_row_opens_its_app_and_its_cross_deletes_it() {
        let (scene, _) = with_list(&[notification(7, "Correo", "Hola")], &[], 0.0);
        let dismiss = Action::Notifications(NotificationCommand::Dismiss(NotificationId(7)));
        for action in [dismiss, open(7)] {
            let hit = scene.hit(middle(area_of(&scene, &action)));
            assert_eq!(hit.map(|hit| &hit.action), Some(&action));
        }
    }

    #[test]
    fn an_app_shows_its_newest_notification_until_it_is_opened() {
        let list = many(3, 1);
        let (closed, _) = with_list(&list, &[], 0.0);
        assert!(texts(&closed).contains(&"Aviso 2"));
        assert!(!texts(&closed).contains(&"Aviso 1"));
        assert!(texts(&closed).contains(&"Ver 2 más"));
        assert!(texts(&closed).contains(&"Borrar las 3"));
        let (opened, _) = with_list(&list, &["App 0"], 0.0);
        for text in ["Aviso 2", "Aviso 1", "Aviso 0", "Ver menos"] {
            assert!(texts(&opened).contains(&text), "{text}");
        }
        let (single, _) = with_list(&many(1, 1), &[], 0.0);
        assert!(!texts(&single).iter().any(|text| text.starts_with("Ver ")));
    }

    #[test]
    fn a_long_list_scrolls_inside_a_fixed_height() {
        let (short, _) = with_list(&many(20, 20), &[], 0.0);
        let (long, layout) = with_list(&many(90, 90), &[], 0.0);
        assert!((short.size.height - long.size.height).abs() < f32::EPSILON);
        assert!((layout.in_view - TALLEST_LIST).abs() < f32::EPSILON);
        assert!(texts(&long).contains(&"Aviso 89"));
        assert!(!texts(&long).contains(&"Aviso 0"));
        let (end, layout) = with_list(&many(90, 90), &[], 1.0e6);
        assert!(layout.scrolled > 0.0 && layout.scrolled < 1.0e6);
        assert!(texts(&end).contains(&"Aviso 0"));
        assert!(!texts(&end).contains(&"Aviso 89"));
    }

    #[test]
    fn what_is_scrolled_out_of_sight_cannot_be_clicked() {
        for scrolled in [0.0, 37.0, 400.0, 1.0e6] {
            let (scene, layout) = with_list(&many(40, 40), &[], scrolled);
            let list = scene.list.expect("more than fits").view;
            let (top, bottom) = (list.top, list.top + layout.in_view);
            for hit in &scene.hits {
                let in_list = matches!(
                    hit.action,
                    Action::Notifications(
                        NotificationCommand::Open(_) | NotificationCommand::Dismiss(_)
                    )
                );
                let end = hit.area.top + hit.area.height;
                assert!(
                    !in_list
                        || hit.area.height < 0.001
                        || (hit.area.top >= top && end <= bottom + 0.01)
                );
            }
        }
    }

    #[test]
    fn the_keyboard_goes_through_every_row_in_order_also_out_of_sight() {
        for scrolled in [0.0, 500.0, 1.0e6] {
            let (scene, _) = with_list(&many(40, 40), &[], scrolled);
            let mut focused = None;
            let mut rows = Vec::new();
            for _ in 0..scene.hits.len() {
                focused = moved(&scene.hits, focused, FocusStep::Next);
                let hit = &scene.hits[focused.expect("there are hits")];
                if let Action::Notifications(NotificationCommand::Open(id)) = hit.action {
                    rows.push(id.0);
                }
            }
            assert_eq!(rows, (0..40).rev().collect::<Vec<u32>>());
        }
    }

    #[test]
    fn every_place_of_the_list_is_known_whatever_is_in_view() {
        let (_, from_the_top) = with_list(&many(40, 40), &[], 0.0);
        let (_, further) = with_list(&many(40, 40), &[], 300.0);
        for (before, after) in from_the_top.places.iter().zip(&further.places) {
            assert_eq!(before.action, after.action);
            assert!((before.top - after.top).abs() < 0.01);
        }
    }

    #[test]
    fn a_low_screen_gets_a_shorter_list_and_never_none() {
        let open_apps = HashSet::new();
        let icons = HashMap::new();
        let list = many(40, 40);
        let tall = |room: f32| {
            let (scene, layout) = drawn(
                &ClockPanel {
                    notices: Notices::List {
                        notifications: &list,
                        icons: &icons,
                    },
                    room,
                    ..panel(&open_apps)
                },
                SPANISH,
            );
            (scene.size.height, layout.in_view)
        };
        let (height, list) = tall(640.0);
        assert!(height <= 641.0, "{height}");
        assert!(list < TALLEST_LIST);
        assert!((tall(200.0).1 - SHORTEST_LIST).abs() < f32::EPSILON);
    }

    #[test]
    fn a_long_body_takes_two_lines_and_keeps_every_word_in_them() {
        let body = "palabra ".repeat(60);
        let (scene, _) = with_list(&[notification(1, "Correo", &body)], &[], 0.0);
        let lines: Vec<&str> = texts(&scene)
            .into_iter()
            .filter(|text| text.contains("palabra"))
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.join(" "), body.trim());
    }

    #[test]
    fn the_calendar_folds_into_the_date_of_today() {
        let nothing = HashSet::new();
        let folded = ClockPanel {
            show_calendar: false,
            months_away: 4,
            ..panel(&nothing)
        };
        let (spanish, _) = drawn(&folded, SPANISH);
        assert!(texts(&spanish).contains(&"Domingo, 27 de diciembre"));
        assert!(!texts(&spanish).contains(&"15"));
        let (english, _) = drawn(&folded, ENGLISH);
        assert!(texts(&english).contains(&"Sunday, December 27"));
        assert_eq!(spanish.wheels, []);
    }

    #[test]
    fn the_way_back_to_today_appears_only_in_another_month() {
        let nothing = HashSet::new();
        let back = Action::ClockPanel(ClockPanelCommand::ShowThisMonth);
        let has_way_back = |months_away| {
            let (scene, _) = drawn(
                &ClockPanel {
                    months_away,
                    ..panel(&nothing)
                },
                SPANISH,
            );
            scene.hits.iter().any(|hit| hit.action == back)
        };
        assert!(!has_way_back(0));
        assert!(has_way_back(1));
    }

    #[test]
    fn every_button_has_a_spoken_name() {
        let list = many(12, 3);
        for locale in [SPANISH, ENGLISH] {
            let open_apps = HashSet::from(["App 1".to_owned()]);
            let icons = HashMap::new();
            let (scene, _) = drawn(
                &ClockPanel {
                    notices: Notices::List {
                        notifications: &list,
                        icons: &icons,
                    },
                    months_away: 1,
                    ..panel(&open_apps)
                },
                locale,
            );
            let unnamed = elements(&scene)
                .into_iter()
                .filter(|element| element.role != Role::Text && element.name.trim().is_empty())
                .count();
            assert_eq!(unnamed, 0);
        }
    }
}
