use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, Size, TextMetrics, Weight,
};

use crate::format;
use crate::local_time::LocalDateTime;
use crate::pill_scenes::PILL_HEIGHT;
use crate::status_area::{Network, Volume};
use crate::theme::{Palette, icon_style, style};

const PADDING_X: f32 = 14.0;
const ICON_SIZE: f32 = 15.0;
const ICON_GAP: f32 = 12.0;
const GROUP_GAP: f32 = 16.0;
const TIME_SIZE: f32 = 12.5;
const DATE_SIZE: f32 = 11.0;
const LINE_GAP: f32 = 0.0;
const CAPSULE_ALPHA: u8 = 22;
const DIVIDER_ALPHA: u8 = 46;
const DIVIDER_HEIGHT: f32 = 16.0;
const WIRELESS: char = '\u{E701}';
const WIRED: char = '\u{E839}';
const OFFLINE: char = '\u{F384}';
const MUTED: char = '\u{E74F}';
const VOLUME_LEVELS: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];

pub(crate) struct StatusReading {
    pub(crate) now: LocalDateTime,
    pub(crate) network: Network,
    pub(crate) volume: Option<Volume>,
}

pub(crate) fn status_scene(
    reading: &StatusReading,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> Scene {
    let icons: Vec<String> = [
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
    let lines = [format::clock(reading.now), format::short_date(reading.now)];
    let line_sizes = [
        metrics.measure(&lines[0], line_styles[0]),
        metrics.measure(&lines[1], line_styles[1]),
    ];
    let column = line_sizes.iter().map(|size| size.width).fold(0.0, f32::max);
    let icons_width = icon_sizes.iter().map(|size| size.width).sum::<f32>()
        + ICON_GAP * (count_of(icons.len()) - 1.0).max(0.0);
    let quick_end = PADDING_X + icons_width + GROUP_GAP / 2.0;
    let width = PADDING_X * 2.0 + icons_width + GROUP_GAP + column;
    let mut scene = Scene::new(Size {
        width,
        height: PILL_HEIGHT,
    });
    scene.shapes.push(Shape::Box {
        area: Area::new(0.0, 0.0, width, PILL_HEIGHT),
        radius: PILL_HEIGHT / 2.0,
        fill: palette.ink(CAPSULE_ALPHA),
    });
    scene.shapes.push(Shape::Line {
        from: Point {
            x: quick_end,
            y: (PILL_HEIGHT - DIVIDER_HEIGHT) / 2.0,
        },
        to: Point {
            x: quick_end,
            y: f32::midpoint(PILL_HEIGHT, DIVIDER_HEIGHT),
        },
        stroke: 1.0,
        color: palette.ink(DIVIDER_ALPHA),
    });
    let mut left = PADDING_X;
    for (icon, size) in icons.into_iter().zip(&icon_sizes) {
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: left,
                y: (PILL_HEIGHT - size.height) / 2.0,
            },
            text: icon,
            style: icon_style,
            max_width: None,
        });
        left += size.width + ICON_GAP;
    }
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
    scene.hits.push(HitArea {
        area: Area::new(0.0, 0.0, quick_end, PILL_HEIGHT),
        action: Action::Dock(DockCommand::OpenQuickSettings),
    });
    scene.hits.push(HitArea {
        area: Area::new(quick_end, 0.0, width - quick_end, PILL_HEIGHT),
        action: Action::Dock(DockCommand::OpenNotifications),
    });
    scene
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
    use crate::pill_scenes::tests::FixedWidthText;

    fn reading(network: Network, volume: Option<Volume>) -> StatusReading {
        StatusReading {
            now: LocalDateTime::at(2026, 3, 7, 9, 5),
            network,
            volume,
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
    fn icons_open_quick_settings_and_the_clock_opens_notifications() {
        let scene = status_scene(
            &reading(Network::Wired, None),
            &Palette::dark(),
            &FixedWidthText,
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
