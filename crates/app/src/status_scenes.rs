use refined_windows_core::dock::DockCommand;
use refined_windows_core::notifications::count_label;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
};

use crate::audio::Volume;
use crate::format;
use crate::language::Locale;
use crate::local_time::LocalDateTime;
use crate::network::Network;
use crate::pill_scenes::PILL_HEIGHT;
use crate::sound_scenes::{volume_glyph, volume_text};
use crate::theme::{Palette, icon_style, style};

const PADDING_X: f32 = 14.0;
const SECTION_PADDING: f32 = 12.0;
const ICON_SIZE: f32 = 15.0;
const TIME_SIZE: f32 = 13.0;
const DATE_SIZE: f32 = 11.0;
const BADGE_HEIGHT: f32 = 18.0;
const BADGE_PADDING: f32 = 5.5;
const BADGE_TEXT_SIZE: f32 = 11.0;
const SHOW_TRAY: char = '\u{E70E}';
const WIRELESS: char = '\u{E701}';
const WIRED: char = '\u{E839}';
const OFFLINE: char = '\u{F384}';

pub(crate) struct StatusReading {
    pub(crate) now: LocalDateTime,
    pub(crate) network: Network,
    pub(crate) volume: Option<Volume>,
    pub(crate) notifications: usize,
    pub(crate) has_tray: bool,
}

struct IconPart {
    glyph: char,
    spoken_name: String,
    action: Action,
}

fn icon_parts(reading: &StatusReading, locale: Locale) -> Vec<IconPart> {
    let tray = reading.has_tray.then(|| IconPart {
        glyph: SHOW_TRAY,
        spoken_name: locale.pick("Iconos de la bandeja", "Tray icons").to_owned(),
        action: Action::ShowTray,
    });
    let network = IconPart {
        glyph: network_glyph(reading.network),
        spoken_name: network_name(reading.network, locale).to_owned(),
        action: Action::Dock(DockCommand::OpenQuickSettings),
    };
    let volume = reading.volume.map(|volume| IconPart {
        glyph: volume_glyph(volume),
        spoken_name: format!(
            "{}: {}",
            locale.pick("Volumen", "Volume"),
            volume_text(volume, locale)
        ),
        action: Action::ShowSound,
    });
    tray.into_iter().chain([network]).chain(volume).collect()
}

pub(crate) fn status_scene(
    reading: &StatusReading,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut scene = Scene::new(Size {
        width: 0.0,
        height: PILL_HEIGHT,
    });
    let mut end = 0.0;
    for part in icon_parts(reading, locale) {
        end = push_icon(&mut scene, part, end, palette, metrics);
    }
    if let Some(label) = count_label(reading.notifications) {
        end = push_count(&mut scene, label, end, palette, metrics, locale);
    }
    push_clock(&mut scene, reading.now, end, palette, metrics, locale);
    scene
}

fn push_part(scene: &mut Scene, area: Area, spoken_name: String, action: Action) {
    scene.label(area, spoken_name);
    scene.hits.push(HitArea { area, action });
}

fn push_icon(
    scene: &mut Scene,
    part: IconPart,
    start: f32,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> f32 {
    let style = icon_style(ICON_SIZE, palette.text());
    let glyph = part.glyph.to_string();
    let size = metrics.measure(&glyph, style);
    let left = start
        + if start == 0.0 {
            PADDING_X
        } else {
            SECTION_PADDING
        };
    let end = left + size.width + SECTION_PADDING;
    scene.shapes.push(Shape::Text {
        origin: Point {
            x: left,
            y: (PILL_HEIGHT - size.height) / 2.0,
        },
        text: glyph,
        style,
        max_width: None,
    });
    let area = Area::new(start, 0.0, end - start, PILL_HEIGHT);
    push_part(scene, area, part.spoken_name, part.action);
    end
}

fn push_count(
    scene: &mut Scene,
    label: String,
    start: f32,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> f32 {
    let badge = Badge::new(label, start + SECTION_PADDING, palette, metrics);
    let end = badge.area.left + badge.area.width + SECTION_PADDING;
    push_part(
        scene,
        Area::new(start, 0.0, end - start, PILL_HEIGHT),
        format!(
            "{}: {}",
            locale.pick("Notificaciones", "Notifications"),
            badge.label
        ),
        Action::ShowNotifications,
    );
    badge.draw(scene, palette);
    end
}

fn push_clock(
    scene: &mut Scene,
    now: LocalDateTime,
    start: f32,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) {
    let lines = [
        (
            format::clock(now, locale),
            style(TIME_SIZE, Weight::Semibold, palette.text()),
        ),
        (
            format::short_date(now, locale),
            style(DATE_SIZE, Weight::Regular, palette.secondary()),
        ),
    ];
    let sizes = lines
        .each_ref()
        .map(|(line, style)| metrics.measure(line, *style));
    let column = sizes.iter().map(|size| size.width).fold(0.0, f32::max);
    let right = start + SECTION_PADDING + column;
    scene.size.width = right + PADDING_X;
    push_part(
        scene,
        Area::new(start, 0.0, scene.size.width - start, PILL_HEIGHT),
        format!("{}, {}", lines[0].0, lines[1].0),
        Action::Dock(DockCommand::OpenNotifications),
    );
    let block = sizes.iter().map(|size| size.height).sum::<f32>();
    let mut top = (PILL_HEIGHT - block) / 2.0;
    for ((text, style), size) in lines.into_iter().zip(sizes) {
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: right - size.width,
                y: top,
            },
            text,
            style,
            max_width: None,
        });
        top += size.height;
    }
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

const fn network_glyph(network: Network) -> char {
    match network {
        Network::Offline => OFFLINE,
        Network::Wired => WIRED,
        Network::Wireless => WIRELESS,
    }
}

const fn network_name(network: Network, locale: Locale) -> &'static str {
    match network {
        Network::Offline => locale.pick("Red: sin conexión", "Network: offline"),
        Network::Wired => locale.pick("Red: por cable", "Network: wired"),
        Network::Wireless => locale.pick("Red: wifi", "Network: Wi-Fi"),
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
                volume_glyph(volume).to_string(),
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
    fn the_network_opens_quick_settings_and_the_clock_opens_notifications() {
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
    fn the_volume_and_the_network_are_two_buttons_with_their_own_names() {
        let scene = status_scene(
            &reading(
                Network::Wired,
                Some(Volume {
                    percent: 42,
                    muted: false,
                }),
            ),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let name_of = |action: &Action| {
            let hit = scene.hits.iter().find(|hit| hit.action == *action)?;
            let label = scene.labels.iter().find(|label| label.area == hit.area)?;
            Some(label.text.as_str())
        };
        assert_eq!(name_of(&Action::ShowSound), Some("Volumen: 42%"));
        assert_eq!(
            name_of(&Action::Dock(DockCommand::OpenQuickSettings)),
            Some("Red: por cable")
        );
    }
}
