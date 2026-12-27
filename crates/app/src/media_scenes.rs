use refined_windows_core::accessibility::Label;
use refined_windows_core::media::{Artwork, MediaCommand, NowPlaying};

use crate::format;
use crate::language::Locale;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Scene, Shape, TextMetrics, Weight,
};

use crate::panel_scenes::Column;
use crate::pill_scenes::{MIDDLE, scene, text};
use crate::theme::{Palette, style};

pub(crate) const MEDIA_PANEL_WIDTH: f32 = 340.0;
const PILL_LEFT: f32 = 7.0;
const PILL_RIGHT: f32 = 8.0;
const PILL_ART: f32 = 28.0;
const PILL_ART_RADIUS: f32 = 8.0;
const PILL_TEXT_WIDTH: f32 = 150.0;
const PILL_BUTTON: f32 = 30.0;
const PILL_ICON: f32 = 14.0;
const PANEL_ART: f32 = 72.0;
const PANEL_ART_RADIUS: f32 = 12.0;
const PANEL_BUTTON: f32 = 44.0;
const PANEL_ICON: f32 = 20.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const DISABLED_ALPHA: u8 = 77;
const NOTE_ICON_ALPHA: u8 = 140;

fn subtitle(title: &str, artist: &str, app_name: &str) -> String {
    match (artist.is_empty(), app_name.is_empty()) {
        (false, true) => artist.to_owned(),
        (false, false) => format!("{artist} · {app_name}"),
        (true, _) if same_text(app_name, title) => String::new(),
        (true, _) => app_name.to_owned(),
    }
}

fn app_line(title: &str, subtitle: &str, app_name: &str) -> String {
    if same_text(app_name, title) || same_text(app_name, subtitle) {
        String::new()
    } else {
        app_name.to_owned()
    }
}

fn same_text(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

pub(crate) fn track(now: &NowPlaying) -> Track {
    let subtitle = subtitle(&now.title, &now.artist, &now.app_name);
    let app = app_line(&now.title, &subtitle, &now.app_name);
    let progress = match (now.position, now.duration) {
        (Some(position), Some(duration)) if !duration.is_zero() => Some(Progress {
            fraction: (position.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0),
            elapsed: format::track_time(position),
            total: format::track_time(duration),
        }),
        _ => None,
    };
    Track {
        title: now.title.clone(),
        subtitle,
        app,
        playing: now.playing,
        artwork: now.artwork.clone(),
        progress,
        can_toggle: now.can_toggle,
        can_next: now.can_next,
        can_previous: now.can_previous,
    }
}

pub(crate) fn accessible_name(now: &NowPlaying, locale: Locale) -> String {
    let state = if now.playing {
        locale.pick("Reproduciendo", "Playing")
    } else {
        locale.pick("En pausa", "Paused")
    };
    if now.artist.is_empty() {
        format!("{state}: {}", now.title)
    } else {
        format!(
            "{state}: {} {} {}",
            now.title,
            locale.pick("de", "by"),
            now.artist
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors one control the player may or may not offer"
)]
pub(crate) struct Track {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) app: String,
    pub(crate) playing: bool,
    pub(crate) artwork: Option<Artwork>,
    pub(crate) progress: Option<Progress>,
    pub(crate) can_toggle: bool,
    pub(crate) can_next: bool,
    pub(crate) can_previous: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Progress {
    pub(crate) fraction: f32,
    pub(crate) elapsed: String,
    pub(crate) total: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Play,
    Pause,
    Next,
    Previous,
}

pub(crate) fn media_pill(
    track: &Track,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut shapes = Vec::new();
    let mut hits = Vec::new();
    let mut labels = Vec::new();
    let art = Area::new(PILL_LEFT, MIDDLE - PILL_ART / 2.0, PILL_ART, PILL_ART);
    artwork_or_placeholder(
        &mut shapes,
        track.artwork.as_ref(),
        art,
        PILL_ART_RADIUS,
        palette,
    );
    let text_left = art.left + art.width + 10.0;
    let title_style = style(13.0, Weight::Semibold, palette.text());
    let subtitle_style = style(11.0, Weight::Regular, palette.secondary());
    let title_size = metrics.measure(&track.title, title_style);
    let subtitle_height = if track.subtitle.is_empty() {
        0.0
    } else {
        metrics.measure(&track.subtitle, subtitle_style).height
    };
    let top = (MIDDLE - f32::midpoint(title_size.height, subtitle_height)).round();
    shapes.push(trimmed(&track.title, title_style, text_left, top));
    if !track.subtitle.is_empty() {
        shapes.push(trimmed(
            &track.subtitle,
            subtitle_style,
            text_left,
            top + title_size.height,
        ));
    }
    let mut x = text_left + PILL_TEXT_WIDTH + 6.0;
    let buttons = [
        (
            play_icon(track.playing),
            MediaCommand::TogglePlayPause,
            track.can_toggle,
        ),
        (Icon::Next, MediaCommand::Next, track.can_next),
    ];
    for (icon, command, enabled) in buttons {
        let area = Area::new(x, MIDDLE - PILL_BUTTON / 2.0, PILL_BUTTON, PILL_BUTTON);
        button(
            &mut Buttons {
                shapes: &mut shapes,
                hits: &mut hits,
                labels: &mut labels,
            },
            area,
            PILL_ICON,
            icon,
            enabled.then_some(command),
            palette,
            locale,
        );
        x += PILL_BUTTON;
    }
    let mut pill = scene(x + PILL_RIGHT, shapes);
    pill.hits = hits;
    pill.labels = labels;
    pill
}

pub(crate) fn media_panel(
    track: &Track,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, MEDIA_PANEL_WIDTH, PADDING_X, PADDING_TOP);
    let top = column.y;
    let art = Area::new(column.left, top, PANEL_ART, PANEL_ART);
    artwork_or_placeholder(
        &mut column.shapes,
        track.artwork.as_ref(),
        art,
        PANEL_ART_RADIUS,
        palette,
    );
    let text_left = art.left + art.width + 14.0;
    let room = column.right - text_left;
    let lines: Vec<_> = [
        (
            &track.title,
            style(15.0, Weight::Semibold, palette.text()),
            0.0,
        ),
        (
            &track.subtitle,
            style(13.0, Weight::Regular, palette.secondary()),
            0.0,
        ),
        (
            &track.app,
            style(11.0, Weight::Regular, palette.secondary()),
            4.0,
        ),
    ]
    .into_iter()
    .filter(|(content, ..)| !content.is_empty())
    .collect();
    let height: f32 = lines
        .iter()
        .map(|(content, line_style, gap)| metrics.measure(content, *line_style).height + gap)
        .sum();
    column.y = top + ((PANEL_ART - height) / 2.0).max(0.0);
    for (content, line_style, gap) in lines {
        column.gap(gap);
        let size = column.text_at(content, line_style, text_left, Some(room));
        column.y += size.height;
    }
    column.y = top + PANEL_ART + 16.0;
    if let Some(progress) = &track.progress {
        column.bar(progress.fraction, palette.text());
        column.gap(6.0);
        let time_style = style(11.0, Weight::Regular, palette.secondary());
        column.spread(&progress.elapsed, time_style, &progress.total, time_style);
        column.gap(6.0);
    }
    let buttons = [
        (Icon::Previous, MediaCommand::Previous, track.can_previous),
        (
            play_icon(track.playing),
            MediaCommand::TogglePlayPause,
            track.can_toggle,
        ),
        (Icon::Next, MediaCommand::Next, track.can_next),
    ];
    let spacing = 18.0;
    let total = 3.0 * PANEL_BUTTON + 2.0 * spacing;
    let mut x = (MEDIA_PANEL_WIDTH - total) / 2.0;
    for (icon, command, enabled) in buttons {
        let area = Area::new(x, column.y, PANEL_BUTTON, PANEL_BUTTON);
        button(
            &mut Buttons {
                shapes: &mut column.shapes,
                hits: &mut column.hits,
                labels: &mut column.labels,
            },
            area,
            PANEL_ICON,
            icon,
            enabled.then_some(command),
            palette,
            locale,
        );
        x += PANEL_BUTTON + spacing;
    }
    column.y += PANEL_BUTTON;
    column.into_scene(MEDIA_PANEL_WIDTH, PADDING_BOTTOM)
}

const fn play_icon(playing: bool) -> Icon {
    if playing { Icon::Pause } else { Icon::Play }
}

fn trimmed(
    content: &str,
    text_style: refined_windows_core::scene::TextStyle,
    x: f32,
    y: f32,
) -> Shape {
    match text(content, text_style, Point { x, y }) {
        Shape::Text {
            origin,
            text,
            style,
            ..
        } => Shape::Text {
            origin,
            text,
            style,
            max_width: Some(PILL_TEXT_WIDTH),
        },
        other => other,
    }
}

fn artwork_or_placeholder(
    shapes: &mut Vec<Shape>,
    artwork: Option<&Artwork>,
    area: Area,
    radius: f32,
    palette: &Palette,
) {
    if let Some(artwork) = artwork {
        shapes.push(Shape::Image {
            area,
            radius,
            artwork: artwork.clone(),
        });
    } else {
        shapes.push(Shape::Box {
            area,
            radius,
            fill: palette.track(),
        });
        note_icon(shapes, area, palette.ink(NOTE_ICON_ALPHA));
    }
}

fn note_icon(shapes: &mut Vec<Shape>, area: Area, color: Color) {
    let unit = area.width / 24.0;
    let at = |x: f32, y: f32| Point {
        x: area.left + x * unit,
        y: area.top + y * unit,
    };
    shapes.push(Shape::Line {
        from: at(14.0, 7.0),
        to: at(14.0, 16.0),
        stroke: 1.5 * unit,
        color,
    });
    shapes.push(Shape::Line {
        from: at(14.0, 7.0),
        to: at(18.0, 8.0),
        stroke: 1.5 * unit,
        color,
    });
    shapes.push(Shape::Circle {
        center: at(11.5, 16.5),
        radius: 2.5 * unit,
        fill: color,
    });
}

const fn name_of(icon: Icon, locale: Locale) -> &'static str {
    match icon {
        Icon::Play => locale.pick("Reproducir", "Play"),
        Icon::Pause => locale.pick("Pausar", "Pause"),
        Icon::Next => locale.pick("Siguiente", "Next"),
        Icon::Previous => locale.pick("Anterior", "Previous"),
    }
}

struct Buttons<'a> {
    shapes: &'a mut Vec<Shape>,
    hits: &'a mut Vec<HitArea>,
    labels: &'a mut Vec<Label>,
}

fn button(
    into: &mut Buttons<'_>,
    area: Area,
    icon_size: f32,
    icon: Icon,
    command: Option<MediaCommand>,
    palette: &Palette,
    locale: Locale,
) {
    let center = Point {
        x: area.left + area.width / 2.0,
        y: area.top + area.height / 2.0,
    };
    draw_icon(
        into.shapes,
        icon,
        center,
        icon_size,
        if command.is_some() {
            palette.text()
        } else {
            palette.ink(DISABLED_ALPHA)
        },
    );
    if let Some(command) = command {
        into.labels.push(Label {
            area,
            text: name_of(icon, locale).to_owned(),
            checked: None,
        });
        into.hits.push(HitArea {
            area,
            action: Action::Media(command),
        });
    }
}

fn draw_icon(shapes: &mut Vec<Shape>, icon: Icon, center: Point, size: f32, color: Color) {
    let unit = size / 24.0;
    let at = |x: f32, y: f32| Point {
        x: center.x + (x - 12.0) * unit,
        y: center.y + (y - 12.0) * unit,
    };
    let bar = |shapes: &mut Vec<Shape>, left: f32, width: f32| {
        let corner = at(left, 5.0);
        shapes.push(Shape::Box {
            area: Area::new(corner.x, corner.y, width * unit, 14.0 * unit),
            radius: unit,
            fill: color,
        });
    };
    match icon {
        Icon::Play => shapes.push(Shape::Polygon {
            points: vec![at(7.0, 5.0), at(19.0, 12.0), at(7.0, 19.0)],
            fill: color,
        }),
        Icon::Pause => {
            bar(shapes, 6.0, 4.0);
            bar(shapes, 14.0, 4.0);
        }
        Icon::Next => {
            shapes.push(Shape::Polygon {
                points: vec![at(5.0, 5.0), at(15.0, 12.0), at(5.0, 19.0)],
                fill: color,
            });
            bar(shapes, 16.0, 3.0);
        }
        Icon::Previous => {
            bar(shapes, 5.0, 3.0);
            shapes.push(Shape::Polygon {
                points: vec![at(19.0, 5.0), at(9.0, 12.0), at(19.0, 19.0)],
                fill: color,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;

    fn track(playing: bool) -> Track {
        Track {
            title: "Canción".to_owned(),
            subtitle: "Artista · Reproductor".to_owned(),
            app: "Reproductor".to_owned(),
            playing,
            artwork: None,
            progress: Some(Progress {
                fraction: 0.5,
                elapsed: "1:00".to_owned(),
                total: "2:00".to_owned(),
            }),
            can_toggle: true,
            can_next: true,
            can_previous: false,
        }
    }

    fn actions(scene: &Scene) -> Vec<&Action> {
        scene.hits.iter().map(|hit| &hit.action).collect()
    }

    fn polygons(scene: &Scene) -> usize {
        scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Polygon { .. }))
            .count()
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
    fn the_artist_leads_the_subtitle() {
        assert_eq!(subtitle("Canción", "Artista", ""), "Artista");
        assert_eq!(
            subtitle("Canción", "Artista", "Reproductor"),
            "Artista · Reproductor"
        );
    }

    #[test]
    fn without_artist_the_subtitle_names_the_app() {
        assert_eq!(subtitle("Canción", "", "Reproductor"), "Reproductor");
    }

    #[test]
    fn without_artist_or_a_new_app_name_there_is_no_subtitle() {
        assert_eq!(subtitle("Canción", "", ""), "");
        assert_eq!(subtitle("Lanzador", "", "Lanzador"), "");
        assert_eq!(subtitle("Lanzador ", "", "lanzador"), "");
    }

    #[test]
    fn the_app_line_does_not_repeat_other_lines() {
        assert_eq!(app_line("Canción", "Artista", "Reproductor"), "Reproductor");
        assert_eq!(app_line("Canción", "Reproductor", "Reproductor"), "");
        assert_eq!(app_line("Lanzador", "", "Lanzador"), "");
        assert_eq!(app_line("Canción", "Artista", ""), "");
    }

    #[test]
    fn a_pill_without_subtitle_centers_the_title_alone() {
        let lone = Track {
            subtitle: String::new(),
            app: String::new(),
            ..track(true)
        };
        let scene = media_pill(&lone, &Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(texts(&scene), vec!["Canción"]);
        let centered_top = (MIDDLE - 13.0 * 1.3 / 2.0).round();
        let title_top = scene
            .shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Text { origin, .. } => Some(origin.y),
                _ => None,
            })
            .unwrap();
        assert!((title_top - centered_top).abs() < 0.01);
    }

    #[test]
    fn a_panel_skips_empty_lines() {
        let lone = Track {
            subtitle: String::new(),
            app: String::new(),
            ..track(true)
        };
        let scene = media_panel(&lone, &Palette::dark(), &FixedWidthText, SPANISH);
        assert!(!texts(&scene).contains(&""));
    }

    #[test]
    fn the_pill_buttons_toggle_and_skip() {
        let scene = media_pill(&track(true), &Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(
            actions(&scene),
            vec![
                &Action::Media(MediaCommand::TogglePlayPause),
                &Action::Media(MediaCommand::Next),
            ]
        );
    }

    #[test]
    fn a_paused_track_shows_play_instead_of_pause() {
        assert_eq!(
            polygons(&media_pill(
                &track(true),
                &Palette::dark(),
                &FixedWidthText,
                SPANISH
            )),
            1
        );
        assert_eq!(
            polygons(&media_pill(
                &track(false),
                &Palette::dark(),
                &FixedWidthText,
                SPANISH
            )),
            2
        );
    }

    #[test]
    fn unavailable_commands_have_no_button() {
        let scene = media_panel(&track(true), &Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(
            actions(&scene),
            vec![
                &Action::Media(MediaCommand::TogglePlayPause),
                &Action::Media(MediaCommand::Next),
            ]
        );
    }

    #[test]
    fn the_panel_shows_the_track_times() {
        let scene = media_panel(&track(true), &Palette::dark(), &FixedWidthText, SPANISH);
        let texts = texts(&scene);
        assert!(texts.contains(&"1:00"));
        assert!(texts.contains(&"2:00"));
    }
}
