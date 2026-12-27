use refined_windows_core::accessibility::Label;
use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, TextMetrics, TextStyle, Weight,
};
use refined_windows_core::slider::{Level, Slider};
use refined_windows_core::sound::SoundCommand;

use crate::audio::{OutputKind, Volume};
use crate::format;
use crate::language::Locale;
use crate::panel_scenes::Column;
use crate::sound::{AppVolume, Output, SoundReading};
use crate::theme::{Palette, dimmed, icon_style, style};

const PANEL_WIDTH: f32 = 360.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const ROW_INSET: f32 = 8.0;
const SECTION_GAP: f32 = 12.0;
const BAR_HEIGHT: f32 = 6.0;
const KNOB_RADIUS: f32 = 8.0;
const APP_KNOB_RADIUS: f32 = 6.0;
const BUTTON_SIZE: f32 = 32.0;
const GLYPH_SIZE: f32 = 16.0;
const ROW_HEIGHT: f32 = 34.0;
const APP_ROW_HEIGHT: f32 = 48.0;
const APP_ICON_SIZE: f32 = 24.0;
const APP_NAME_HEIGHT: f32 = 20.0;
const PERCENT_WIDTH: f32 = 64.0;
const GAP: f32 = 12.0;
const MOST_APPS: usize = 6;
const MUTED: char = '\u{E74F}';
const LEVELS: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
const SPEAKERS: char = '\u{E7F5}';
const HEADPHONES: char = '\u{E7F6}';
const HEADSET: char = '\u{E95B}';
const SCREEN: char = '\u{E7F4}';
const OPENS: char = '\u{E76C}';

pub(crate) const fn volume_glyph(volume: Volume) -> char {
    if volume.muted {
        return MUTED;
    }
    match volume.percent {
        0 => LEVELS[0],
        1..=33 => LEVELS[1],
        34..=66 => LEVELS[2],
        _ => LEVELS[3],
    }
}

pub(crate) fn volume_text(volume: Volume, locale: Locale) -> String {
    if volume.muted {
        locale.pick("Silenciado", "Muted").to_owned()
    } else {
        format::percent(f64::from(volume.percent))
    }
}

pub(crate) fn sound_panel(
    reading: &SoundReading,
    main: Volume,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    column.line(
        locale.pick("Sonido", "Sound"),
        style(16.0, Weight::Semibold, palette.text()),
    );
    column.gap(SECTION_GAP);
    draw_main_volume(&mut column, main, locale);
    start_section(&mut column, locale.pick("Salida", "Output"));
    for output in &reading.outputs {
        draw_output(&mut column, output, locale);
    }
    start_section(&mut column, locale.pick("Aplicaciones", "Apps"));
    draw_apps(&mut column, &reading.apps, locale);
    column.gap(4.0);
    draw_settings_link(&mut column, locale);
    column.into_scene(PANEL_WIDTH, PADDING_BOTTOM)
}

fn start_section(column: &mut Column<'_>, title: &str) {
    let palette = column.palette;
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(SECTION_GAP);
    column.line(title, style(12.0, Weight::Semibold, palette.secondary()));
    column.gap(4.0);
}

fn draw_main_volume(column: &mut Column<'_>, main: Volume, locale: Locale) {
    let palette = column.palette;
    let name = locale.pick("Volumen", "Volume");
    column.spread(
        name,
        style(13.0, Weight::Semibold, palette.text()),
        &volume_text(main, locale),
        style(13.0, Weight::Regular, palette.secondary()),
    );
    column.gap(2.0);
    let top = column.y;
    let button = Area::new(column.left - ROW_INSET, top, BUTTON_SIZE, BUTTON_SIZE);
    glyph_in(column, volume_glyph(main), button);
    column.labels.push(Label {
        area: button,
        text: locale.pick("Silenciar", "Mute").to_owned(),
        checked: Some(main.muted),
    });
    column.hits.push(HitArea {
        area: button,
        action: Action::Sound(SoundCommand::ToggleMute),
    });
    let left = button.left + button.width + 4.0;
    draw_slider(
        column,
        Level::MainVolume,
        main,
        Area::new(left, top, column.right - left, BUTTON_SIZE),
        KNOB_RADIUS,
        name.to_owned(),
    );
    column.y = top + BUTTON_SIZE;
}

fn draw_slider(
    column: &mut Column<'_>,
    level: Level,
    volume: Volume,
    area: Area,
    knob: f32,
    spoken_name: String,
) {
    let palette = column.palette;
    let track = Area::new(
        area.left + knob,
        area.top + (area.height - BAR_HEIGHT) / 2.0,
        area.width - knob * 2.0,
        BAR_HEIGHT,
    );
    let knob_x = track.left + track.width * f32::from(volume.percent) / 100.0;
    let bar = Area::new(area.left, track.top, area.width, BAR_HEIGHT);
    let filled = if volume.percent == 0 {
        0.0
    } else {
        (knob_x - area.left) / area.width
    };
    column.bar_at(bar, filled, dimmed(palette.mint, volume.muted));
    column.shapes.push(Shape::Circle {
        center: Point {
            x: knob_x,
            y: area.top + area.height / 2.0,
        },
        radius: knob,
        fill: palette.text().with_alpha(u8::MAX),
    });
    column.labels.push(Label {
        area,
        text: spoken_name,
        checked: None,
    });
    column.hits.push(HitArea {
        area,
        action: Action::Slide(level.clone()),
    });
    column.sliders.push(Slider {
        level,
        track,
        percent: volume.percent,
    });
}

fn draw_output(column: &mut Column<'_>, output: &Output, locale: Locale) {
    let palette = column.palette;
    let top = column.y;
    let icon = Area::new(column.left, top, GLYPH_SIZE, ROW_HEIGHT);
    glyph_in(column, output_glyph(output.kind), icon);
    let mark_style = style(12.0, Weight::Semibold, palette.mint);
    let mark = locale.pick("En uso", "In use");
    let mark_width = if output.in_use {
        let width = column.measure(mark, mark_style).width;
        text_in_row(column, mark, mark_style, column.right - width, width, top);
        width + GAP
    } else {
        0.0
    };
    let left = column.left + GLYPH_SIZE + GAP;
    let room = column.right - left - mark_width;
    let name_style = style(13.0, Weight::Regular, palette.label());
    text_in_row(column, &output.name, name_style, left, room, top);
    column.hits.push(HitArea {
        area: row_area(column, top, ROW_HEIGHT),
        action: Action::Sound(SoundCommand::UseOutput(output.id.clone())),
    });
    column.y = top + ROW_HEIGHT;
}

fn draw_apps(column: &mut Column<'_>, apps: &[AppVolume], locale: Locale) {
    let note_style = style(12.0, Weight::Regular, column.palette.secondary());
    if apps.is_empty() {
        let text = locale.pick(
            "Ninguna aplicación está usando el sonido",
            "No app is using sound",
        );
        column.line(text, note_style);
        column.gap(6.0);
    }
    for app in shown_apps(apps) {
        draw_app(column, app, locale);
    }
    let left_out = apps.len().saturating_sub(MOST_APPS);
    if left_out > 0 {
        column.line(
            &match locale.language {
                crate::language::Language::Spanish => format!("Y {left_out} más en Windows"),
                crate::language::Language::English => format!("And {left_out} more in Windows"),
            },
            note_style,
        );
        column.gap(6.0);
    }
}

fn shown_apps(apps: &[AppVolume]) -> Vec<&AppVolume> {
    let mut quiet_left_out = apps.len().saturating_sub(MOST_APPS);
    apps.iter()
        .rev()
        .filter(|app| {
            let left_out = quiet_left_out > 0 && !app.is_playing;
            quiet_left_out -= usize::from(left_out);
            !left_out
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(MOST_APPS)
        .collect()
}

fn draw_app(column: &mut Column<'_>, app: &AppVolume, locale: Locale) {
    let palette = column.palette;
    let top = column.y;
    if let Some(artwork) = &app.icon {
        column.shapes.push(Shape::Image {
            area: Area::new(
                column.left,
                top + (APP_ROW_HEIGHT - APP_ICON_SIZE) / 2.0,
                APP_ICON_SIZE,
                APP_ICON_SIZE,
            ),
            radius: 0.0,
            artwork: artwork.clone(),
        });
    }
    let left = column.left + APP_ICON_SIZE + GAP;
    let percent = volume_text(app.volume, locale);
    let percent_style = style(12.0, Weight::Regular, palette.secondary());
    let percent_width = column.measure(&percent, percent_style).width;
    column.y = top + 6.0;
    column.text_at(&percent, percent_style, column.right - percent_width, None);
    column.text_at(
        &app.name,
        style(13.0, Weight::Regular, palette.label()),
        left,
        Some(column.right - left - PERCENT_WIDTH),
    );
    let slider = Area::new(
        left,
        top + APP_NAME_HEIGHT + 3.0,
        column.right - left,
        APP_ROW_HEIGHT - APP_NAME_HEIGHT - 3.0,
    );
    draw_slider(
        column,
        Level::AppVolume(app.key.clone()),
        app.volume,
        slider,
        APP_KNOB_RADIUS,
        format!("{} {}", locale.pick("Volumen de", "Volume of"), app.name),
    );
    column.y = top + APP_ROW_HEIGHT;
}

fn draw_settings_link(column: &mut Column<'_>, locale: Locale) {
    let top = column.y;
    let color = column.palette.secondary();
    let arrow = icon_style(11.0, color);
    let arrow_text = OPENS.to_string();
    let width = column.measure(&arrow_text, arrow).width;
    text_in_row(column, &arrow_text, arrow, column.right - width, width, top);
    text_in_row(
        column,
        locale.pick("Ajustes de sonido de Windows", "Windows sound settings"),
        style(13.0, Weight::Regular, color),
        column.left,
        column.width() - width - GAP,
        top,
    );
    column.hits.push(HitArea {
        area: row_area(column, top, ROW_HEIGHT),
        action: Action::Dock(DockCommand::OpenSoundSettings),
    });
    column.y = top + ROW_HEIGHT;
}

fn row_area(column: &Column<'_>, top: f32, height: f32) -> Area {
    Area::new(
        column.left - ROW_INSET,
        top,
        column.width() + ROW_INSET * 2.0,
        height,
    )
}

fn text_in_row(
    column: &mut Column<'_>,
    text: &str,
    style: TextStyle,
    left: f32,
    room: f32,
    top: f32,
) {
    column.y = top + (ROW_HEIGHT - column.measure(text, style).height) / 2.0;
    column.text_at(text, style, left, Some(room.ceil()));
}

fn glyph_in(column: &mut Column<'_>, glyph: char, area: Area) {
    let style = icon_style(GLYPH_SIZE, column.palette.text());
    let text = glyph.to_string();
    let size = column.measure(&text, style);
    column.shapes.push(Shape::Text {
        origin: Point {
            x: area.left + (area.width - size.width) / 2.0,
            y: area.top + (area.height - size.height) / 2.0,
        },
        text,
        style,
        max_width: None,
    });
}

const fn output_glyph(kind: OutputKind) -> char {
    match kind {
        OutputKind::Speakers => SPEAKERS,
        OutputKind::Headphones => HEADPHONES,
        OutputKind::Headset => HEADSET,
        OutputKind::Screen => SCREEN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::sound::tests::app;
    use refined_windows_core::accessibility::{Role, elements};

    const HALF: Volume = Volume {
        percent: 50,
        muted: false,
    };

    fn output(name: &str, in_use: bool) -> Output {
        Output {
            id: name.to_lowercase(),
            name: name.to_owned(),
            kind: OutputKind::Speakers,
            in_use,
        }
    }

    fn reading(apps: Vec<AppVolume>) -> SoundReading {
        SoundReading {
            main: Some(HALF),
            outputs: vec![output("Speakers", true), output("Screen", false)],
            apps,
        }
    }

    fn panel(reading: &SoundReading, main: Volume, locale: Locale) -> Scene {
        sound_panel(reading, main, &Palette::dark(), &FixedWidthText, locale)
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
    fn pressing_where_the_knob_is_keeps_the_level() {
        for percent in [0, 1, 37, 50, 99, 100] {
            let scene = panel(
                &reading(vec![app("Music", percent)]),
                Volume {
                    percent,
                    muted: false,
                },
                SPANISH,
            );
            let knobs = scene.shapes.iter().filter_map(|shape| match shape {
                Shape::Circle { center, .. } => Some(center.x),
                _ => None,
            });
            for (slider, knob) in scene.sliders.iter().zip(knobs) {
                assert_eq!(slider.percent_at(knob), percent, "{:?}", slider.level);
            }
            assert_eq!(scene.sliders.len(), 2);
        }
    }

    #[test]
    fn screen_readers_get_every_slider_with_its_name_and_level() {
        let scene = panel(&reading(vec![app("Music", 80)]), HALF, ENGLISH);
        let sliders: Vec<(String, Role)> = elements(&scene)
            .into_iter()
            .filter(|element| matches!(element.role, Role::Slider { .. }))
            .map(|element| (element.name, element.role))
            .collect();
        assert_eq!(
            sliders,
            [
                ("Volume".to_owned(), Role::Slider { percent: 50 }),
                ("Volume of Music".to_owned(), Role::Slider { percent: 80 }),
            ]
        );
        assert!(
            elements(&scene)
                .iter()
                .all(|element| !element.name.is_empty())
        );
    }

    #[test]
    fn the_output_in_use_is_marked_and_any_of_them_can_be_chosen() {
        let scene = panel(&reading(Vec::new()), HALF, SPANISH);
        assert_eq!(
            texts(&scene)
                .iter()
                .filter(|text| **text == "En uso")
                .count(),
            1
        );
        for id in ["speakers", "screen"] {
            let choose = Action::Sound(SoundCommand::UseOutput(id.to_owned()));
            assert!(scene.hits.iter().any(|hit| hit.action == choose));
        }
        assert!(texts(&scene).contains(&"Ninguna aplicación está usando el sonido"));
    }

    #[test]
    fn muted_sound_says_so_instead_of_a_percent() {
        let muted = Volume {
            muted: true,
            ..HALF
        };
        let scene = panel(&reading(Vec::new()), muted, ENGLISH);
        assert!(texts(&scene).contains(&"Muted"));
        assert!(texts(&scene).contains(&MUTED.to_string().as_str()));
        assert!(!texts(&scene).contains(&"50%"));
    }

    #[test]
    fn a_long_list_leaves_out_the_quiet_apps_first_and_says_how_many() {
        let mut apps: Vec<AppVolume> = (0..8)
            .map(|index| app(&format!("App{index}"), 50))
            .collect();
        apps[1].is_playing = false;
        apps[7].is_playing = false;
        let names: Vec<&str> = shown_apps(&apps)
            .iter()
            .map(|app| app.name.as_str())
            .collect();
        assert_eq!(names, ["App0", "App2", "App3", "App4", "App5", "App6"]);
        let scene = panel(&reading(apps), HALF, SPANISH);
        assert!(texts(&scene).contains(&"Y 2 más en Windows"));
    }

    #[test]
    fn volume_glyphs_follow_the_level_and_mute() {
        let at = |percent, muted| volume_glyph(Volume { percent, muted });
        assert_eq!(at(80, true), MUTED);
        assert_eq!(at(0, false), LEVELS[0]);
        assert_eq!(at(20, false), LEVELS[1]);
        assert_eq!(at(60, false), LEVELS[2]);
        assert_eq!(at(100, false), LEVELS[3]);
    }
}
