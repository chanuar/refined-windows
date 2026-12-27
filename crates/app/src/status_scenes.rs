use refined_windows_core::dock::DockCommand;
use refined_windows_core::notifications::count_label;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
};

use crate::format;
use crate::language::Locale;
use crate::local_time::LocalDateTime;
use crate::pill_scenes::PILL_HEIGHT;
use crate::status_area::{Network, Volume};
use crate::theme::{Palette, icon_style, style};

const PADDING_X: f32 = 14.0;
const SECTION_PADDING: f32 = 12.0;
const ICON_SIZE: f32 = 15.0;
const ICON_GAP: f32 = 12.0;
const TIME_SIZE: f32 = 13.0;
const DATE_SIZE: f32 = 11.0;
const LINE_GAP: f32 = 0.0;
const BADGE_HEIGHT: f32 = 18.0;
const BADGE_PADDING: f32 = 5.5;
const BADGE_TEXT_SIZE: f32 = 11.0;
const SHOW_TRAY: char = '\u{E70E}';
const WIRELESS: char = '\u{E701}';
const WIRED: char = '\u{E839}';
const OFFLINE: char = '\u{F384}';
const MUTED: char = '\u{E74F}';
const VOLUME_LEVELS: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];

pub(crate) struct StatusReading {
    pub(crate) now: LocalDateTime,
    pub(crate) network: Network,
    pub(crate) volume: Option<Volume>,
    pub(crate) notifications: usize,
    pub(crate) has_tray: bool,
}

pub(crate) fn status_scene(
    reading: &StatusReading,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let icons: Vec<String> = [
        reading.has_tray.then_some(SHOW_TRAY),
        Some(network_glyph(reading.network)),
        reading.volume.map(volume_glyph),
    ]
    .into_iter()
    .flatten()
    .map(String::from)
    .collect();
    let icon_style = icon_style(ICON_SIZE, palette.text());
    let icon_sizes: Vec<Size> = icons
        .iter()
        .map(|icon| metrics.measure(icon, icon_style))
        .collect();
    let line_styles = [
        style(TIME_SIZE, Weight::Semibold, palette.text()),
        style(DATE_SIZE, Weight::Regular, palette.secondary()),
    ];
    let lines = [
        format::clock(reading.now, locale),
        format::short_date(reading.now, locale),
    ];
    let line_sizes = [
        metrics.measure(&lines[0], line_styles[0]),
        metrics.measure(&lines[1], line_styles[1]),
    ];
    let column = line_sizes.iter().map(|size| size.width).fold(0.0, f32::max);
    let chevron = icon_sizes.first().filter(|_| reading.has_tray);
    let tray_end = chevron.map(|size| PADDING_X + size.width + SECTION_PADDING);
    let quick_start = tray_end.map_or(PADDING_X, |end| end + SECTION_PADDING);
    let quick_sizes = &icon_sizes[usize::from(reading.has_tray)..];
    let quick_width = quick_sizes.iter().map(|size| size.width).sum::<f32>()
        + ICON_GAP * (count_of(quick_sizes.len()) - 1.0).max(0.0);
    let quick_end = quick_start + quick_width + SECTION_PADDING;
    let badge = count_label(reading.notifications)
        .map(|label| Badge::new(label, quick_end + SECTION_PADDING, palette, metrics));
    let clock_start = badge.as_ref().map_or(quick_end, |badge| {
        badge.area.left + badge.area.width + SECTION_PADDING
    });
    let width = clock_start + SECTION_PADDING + column + PADDING_X;
    let mut scene = Scene::new(Size {
        width,
        height: PILL_HEIGHT,
    });
    let mut left = tray_end.map_or(quick_start, |_| PADDING_X);
    for (index, (icon, size)) in icons.into_iter().zip(&icon_sizes).enumerate() {
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: left,
                y: (PILL_HEIGHT - size.height) / 2.0,
            },
            text: icon,
            style: icon_style,
            max_width: None,
        });
        left = if index == 0 && reading.has_tray {
            quick_start
        } else {
            left + size.width + ICON_GAP
        };
    }
    let spoken_time = lines.join(", ");
    let column_right = width - PADDING_X;
    let block = line_sizes[0].height + LINE_GAP + line_sizes[1].height;
    let mut top = (PILL_HEIGHT - block) / 2.0;
    for ((line, size), style) in lines.into_iter().zip(line_sizes).zip(line_styles) {
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: column_right - size.width,
                y: top,
            },
            text: line,
            style,
            max_width: None,
        });
        top += size.height + LINE_GAP;
    }
    push_icon_hits(&mut scene, tray_end, quick_end, locale);
    if let Some(badge) = badge {
        let area = Area::new(quick_end, 0.0, clock_start - quick_end, PILL_HEIGHT);
        scene.label(
            area,
            format!(
                "{}: {}",
                locale.pick("Notificaciones", "Notifications"),
                badge.label
            ),
        );
        scene.hits.push(HitArea {
            area,
            action: Action::ShowNotifications,
        });
        badge.draw(&mut scene, palette);
    }
    push_clock_hit(&mut scene, clock_start, width, spoken_time);
    scene
}

fn push_clock_hit(scene: &mut Scene, left: f32, right: f32, spoken_time: String) {
    let area = Area::new(left, 0.0, right - left, PILL_HEIGHT);
    scene.label(area, spoken_time);
    scene.hits.push(HitArea {
        area,
        action: Action::Dock(DockCommand::OpenNotifications),
    });
}

fn push_icon_hits(scene: &mut Scene, tray_end: Option<f32>, end: f32, locale: Locale) {
    if let Some(tray_end) = tray_end {
        let tray = Area::new(0.0, 0.0, tray_end, PILL_HEIGHT);
        scene.label(tray, locale.pick("Iconos de la bandeja", "Tray icons"));
        scene.hits.push(HitArea {
            area: tray,
            action: Action::ShowTray,
        });
    }
    let start = tray_end.unwrap_or(0.0);
    let quick_settings = Area::new(start, 0.0, end - start, PILL_HEIGHT);
    scene.label(
        quick_settings,
        locale.pick("Red y volumen", "Network and volume"),
    );
    scene.hits.push(HitArea {
        area: quick_settings,
        action: Action::Dock(DockCommand::OpenQuickSettings),
    });
}

struct Badge {
    label: String,
    style: TextStyle,
    text: Size,
    area: Area,
}

impl Badge {
    fn new(label: String, left: f32, palette: &Palette, metrics: &dyn TextMetrics) -> Self {
        let style = style(BADGE_TEXT_SIZE, Weight::Semibold, palette.on_accent);
        let text = metrics.measure(&label, style);
        let width = (text.width + BADGE_PADDING * 2.0).max(BADGE_HEIGHT);
        Self {
            label,
            style,
            text,
            area: Area::new(
                left,
                (PILL_HEIGHT - BADGE_HEIGHT) / 2.0,
                width,
                BADGE_HEIGHT,
            ),
        }
    }

    fn draw(self, scene: &mut Scene, palette: &Palette) {
        scene.shapes.push(Shape::Box {
            area: self.area,
            radius: BADGE_HEIGHT / 2.0,
            fill: palette.mint,
        });
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: self.area.left + (self.area.width - self.text.width) / 2.0,
                y: (PILL_HEIGHT - self.text.height) / 2.0,
            },
            text: self.label,
            style: self.style,
            max_width: None,
        });
    }
}

fn count_of(items: usize) -> f32 {
    f32::from(u16::try_from(items).unwrap_or(u16::MAX))
}

const fn network_glyph(network: Network) -> char {
    match network {
        Network::Offline => OFFLINE,
        Network::Wired => WIRED,
        Network::Wireless => WIRELESS,
    }
}

const fn volume_glyph(volume: Volume) -> char {
    if volume.muted {
        return MUTED;
    }
    match volume.percent {
        0 => VOLUME_LEVELS[0],
        1..=33 => VOLUME_LEVELS[1],
        34..=66 => VOLUME_LEVELS[2],
        _ => VOLUME_LEVELS[3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use refined_windows_core::highlight::{Glass, highlight_at};

    fn reading(network: Network, volume: Option<Volume>) -> StatusReading {
        StatusReading {
            now: LocalDateTime::at(2026, 3, 7, 9, 5),
            network,
            volume,
            notifications: 0,
            has_tray: false,
        }
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_group_shows_network_volume_time_and_date() {
        let volume = Volume {
            percent: 50,
            muted: false,
        };
        let scene = status_scene(
            &reading(Network::Wireless, Some(volume)),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(
            texts(&scene),
            vec![
                WIRELESS.to_string(),
                VOLUME_LEVELS[2].to_string(),
                "09:05".to_owned(),
                "sáb 7 mar".to_owned()
            ]
        );
    }

    #[test]
    fn the_group_draws_no_glass_of_its_own() {
        let scene = status_scene(
            &reading(Network::Wired, None),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!(
            scene
                .shapes
                .iter()
                .all(|shape| matches!(shape, Shape::Text { .. }))
        );
    }

    #[test]
    fn icons_open_quick_settings_and_the_clock_opens_notifications() {
        let scene = status_scene(
            &reading(Network::Wired, None),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let at = |x: f32| {
            scene
                .hit(Point {
                    x,
                    y: PILL_HEIGHT / 2.0,
                })
                .map(|hit| hit.action.clone())
        };
        assert_eq!(at(12.0), Some(Action::Dock(DockCommand::OpenQuickSettings)));
        assert_eq!(
            at(scene.size.width - 12.0),
            Some(Action::Dock(DockCommand::OpenNotifications))
        );
    }

    #[test]
    fn the_count_opens_our_panel_and_the_clock_still_opens_the_one_from_windows() {
        let scene_with = |notifications| {
            status_scene(
                &StatusReading {
                    notifications,
                    ..reading(Network::Wired, None)
                },
                &Palette::dark(),
                &FixedWidthText,
                SPANISH,
            )
        };
        let without = scene_with(0);
        let with = scene_with(120);
        assert!(with.size.width > without.size.width);
        assert!(texts(&with).contains(&"99+".to_owned()));
        let count = with
            .hits
            .iter()
            .find(|hit| hit.action == Action::ShowNotifications)
            .expect("the count can be clicked");
        let at = |x: f32| {
            with.hit(Point {
                x,
                y: PILL_HEIGHT / 2.0,
            })
            .map(|hit| hit.action.clone())
        };
        assert_eq!(
            at(count.area.left + count.area.width / 2.0),
            Some(Action::ShowNotifications)
        );
        assert_eq!(
            at(with.size.width - 12.0),
            Some(Action::Dock(DockCommand::OpenNotifications))
        );
        assert!(
            !without
                .hits
                .iter()
                .any(|hit| hit.action == Action::ShowNotifications)
        );
    }

    #[test]
    fn the_arrow_appears_with_the_tray_and_opens_it() {
        let scene = status_scene(
            &StatusReading {
                has_tray: true,
                ..reading(Network::Wired, None)
            },
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(texts(&scene)[0], SHOW_TRAY.to_string());
        let at = |x: f32| {
            scene
                .hit(Point { x, y: 10.0 })
                .map(|hit| hit.action.clone())
        };
        assert_eq!(at(16.0), Some(Action::ShowTray));
        assert_eq!(at(44.0), Some(Action::Dock(DockCommand::OpenQuickSettings)));
    }

    fn every_state() -> Vec<StatusReading> {
        let volume = Volume {
            percent: 50,
            muted: false,
        };
        let mut states = Vec::new();
        for has_tray in [false, true] {
            for volume in [None, Some(volume)] {
                for notifications in [0, 1, 12, 120] {
                    states.push(StatusReading {
                        notifications,
                        has_tray,
                        ..reading(Network::Wired, volume)
                    });
                }
            }
        }
        states
    }

    fn text_areas(scene: &Scene) -> Vec<Area> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text {
                    origin,
                    text,
                    style,
                    ..
                } => {
                    let size = FixedWidthText.measure(text, *style);
                    Some(Area::new(origin.x, origin.y, size.width, size.height))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_hover_wraps_its_content_with_the_same_margin_on_both_sides() {
        for state in every_state() {
            let scene = status_scene(&state, &Palette::dark(), &FixedWidthText, SPANISH);
            let window = Size {
                width: scene.size.width,
                height: 42.0,
            };
            let origin = Point { x: 0.0, y: 3.0 };
            for hit in &scene.hits {
                let middle = Point {
                    x: hit.area.left + hit.area.width / 2.0,
                    y: 21.0,
                };
                let lit = highlight_at(&scene, origin, window, Glass::Capsule, middle)
                    .expect("every part of the group lights up");
                let content: Vec<Area> = text_areas(&scene)
                    .into_iter()
                    .filter(|text| {
                        hit.area.contains(Point {
                            x: text.left,
                            y: 18.0,
                        })
                    })
                    .collect();
                let start = content
                    .iter()
                    .map(|text| text.left)
                    .fold(f32::MAX, f32::min);
                let end = content
                    .iter()
                    .map(|text| text.left + text.width)
                    .fold(0.0, f32::max);
                let before = start - lit.area.left;
                let after = lit.area.left + lit.area.width - end;
                assert!(
                    (before - after).abs() < 0.1,
                    "{:?}: {before} {after}",
                    hit.action
                );
                assert!(before >= 8.0, "{:?}: {before}", hit.action);
                for text in content {
                    for x in [text.left, text.left + text.width] {
                        for y in [text.top, text.top + text.height] {
                            let corner = Point { x, y: y + origin.y };
                            assert!(lit.contains(corner), "{:?}: {corner:?}", hit.action);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_parts_of_the_group_leave_no_gap_between_them() {
        for state in every_state() {
            let scene = status_scene(&state, &Palette::dark(), &FixedWidthText, SPANISH);
            let mut areas: Vec<Area> = scene.hits.iter().map(|hit| hit.area).collect();
            areas.sort_by(|first, second| first.left.total_cmp(&second.left));
            let mut reached = 0.0;
            for area in areas {
                assert!((area.left - reached).abs() < 0.01);
                reached = area.left + area.width;
            }
            assert!((reached - scene.size.width).abs() < 0.01);
        }
    }

    #[test]
    fn volume_glyphs_follow_the_level_and_mute() {
        let at = |percent, muted| volume_glyph(Volume { percent, muted });
        assert_eq!(at(80, true), MUTED);
        assert_eq!(at(0, false), VOLUME_LEVELS[0]);
        assert_eq!(at(20, false), VOLUME_LEVELS[1]);
        assert_eq!(at(60, false), VOLUME_LEVELS[2]);
        assert_eq!(at(100, false), VOLUME_LEVELS[3]);
        assert_eq!(network_glyph(Network::Offline), OFFLINE);
    }
}
