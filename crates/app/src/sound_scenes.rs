use refined_windows_core::accessibility::Label;
use refined_windows_core::corners;
use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::{Action, Area, HitArea, Scene, Shape, TextMetrics, Weight};
use refined_windows_core::slider::Level;
use refined_windows_core::sound::SoundCommand;

use crate::audio::{OutputKind, Volume};
use crate::format;
use crate::language::Locale;
use crate::panel_rows::{
    BUTTON_SIZE, GAP, GLYPH_SIZE, KNOB_RADIUS, ROW_HEIGHT, ROW_INSET, SECTION_GAP, draw_link,
    draw_slider, glyph_in, row_area, start_section, text_in_row,
};
use crate::panel_scenes::{Column, on_the_same_line};
use crate::sound::{AppVolume, Output, SoundReading};
use crate::theme::{Palette, dimmed, style};

const PANEL_WIDTH: f32 = 360.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const APP_KNOB_RADIUS: f32 = 6.0;
const APP_ROW_HEIGHT: f32 = 48.0;
const APP_ICON_SIZE: f32 = 24.0;
const APP_NAME_HEIGHT: f32 = 20.0;
const PERCENT_WIDTH: f32 = 64.0;
const MOST_APPS: usize = 6;
const LIST_RADIUS: f32 = corners::ROW;
const LIST_FILL_ALPHA: u8 = 20;
const ARROW_SIZE: f32 = 16.0;
const OPENS_UPWARDS: char = '\u{E70E}';
const CLOSES: char = '\u{E70D}';
const MUTED: char = '\u{E74F}';
const LEVELS: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
const SPEAKERS: char = '\u{E7F5}';
const HEADPHONES: char = '\u{E7F6}';
const HEADSET: char = '\u{E95B}';
const SCREEN: char = '\u{E7F4}';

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
    outputs_open: bool,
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
    column.gap(6.0);
    draw_outputs(&mut column, &reading.outputs, outputs_open, locale);
    start_section(&mut column, locale.pick("Aplicaciones", "Apps"));
    if reading.apps_known {
        draw_apps(&mut column, &reading.apps, locale);
    }
    column.gap(4.0);
    draw_link(
        &mut column,
        locale.pick(
            "Configuración de sonido de Windows",
            "Windows sound settings",
        ),
        Action::Dock(DockCommand::OpenSoundSettings),
    );
    column.into_scene(PANEL_WIDTH, PADDING_BOTTOM)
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
    glyph_in(column, volume_glyph(main), button, palette.text());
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
        main.percent,
        dimmed(palette.mint, main.muted),
        Area::new(left, top, column.right - left, BUTTON_SIZE),
        KNOB_RADIUS,
        name.to_owned(),
    );
    column.y = top + BUTTON_SIZE;
}

/// The list opens upwards, so its button stays under the pointer while the panel grows.
fn draw_outputs(column: &mut Column<'_>, outputs: &[Output], open: bool, locale: Locale) {
    let in_use = outputs.iter().find(|output| output.in_use);
    if open {
        for output in outputs.iter().filter(|output| !output.in_use) {
            draw_output(column, output);
        }
    }
    let label = locale.pick("Salida", "Output");
    let name = in_use.map_or(label, |output| output.name.as_str());
    let kind = in_use.map_or(OutputKind::Speakers, |output| output.kind);
    let area = row_area(column, column.y, ROW_HEIGHT);
    let can_choose = outputs.iter().any(|output| !output.in_use);
    if can_choose {
        let palette = column.palette;
        column.fill(area, LIST_RADIUS, palette.ink(LIST_FILL_ALPHA));
        let arrow = Area::new(column.right - ARROW_SIZE, column.y, ARROW_SIZE, ROW_HEIGHT);
        let glyph = if open { CLOSES } else { OPENS_UPWARDS };
        glyph_in(column, glyph, arrow, palette.secondary());
        let does = if open {
            locale.pick("ocultar las demás", "hide the others")
        } else {
            locale.pick("ver las demás", "show the others")
        };
        column.labels.push(Label {
            area,
            text: format!("{label}: {name}, {does}"),
            checked: None,
        });
        column.hits.push(HitArea {
            area,
            action: Action::Sound(SoundCommand::ToggleOutputs),
        });
    }
    let room = if can_choose { ARROW_SIZE + GAP } else { 0.0 };
    draw_output_name(column, kind, name, room);
}

fn draw_output(column: &mut Column<'_>, output: &Output) {
    column.hits.push(HitArea {
        area: row_area(column, column.y, ROW_HEIGHT),
        action: Action::Sound(SoundCommand::UseOutput(output.id.clone())),
    });
    draw_output_name(column, output.kind, &output.name, 0.0);
}

fn draw_output_name(column: &mut Column<'_>, kind: OutputKind, name: &str, taken: f32) {
    let palette = column.palette;
    let top = column.y;
    let icon = Area::new(column.left, top, GLYPH_SIZE, ROW_HEIGHT);
    glyph_in(column, output_glyph(kind), icon, palette.text());
    let left = column.left + GLYPH_SIZE + GAP;
    let room = column.right - left - taken;
    let name_style = style(13.0, Weight::Regular, palette.label());
    text_in_row(column, name, name_style, left, room, top);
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
    let name = match &app.other_output {
        Some(output) => format!("{}, {output}", app.name),
        None => app.name.clone(),
    };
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
    let percent_size = column.measure(&percent, percent_style);
    column.y = top + 6.0;
    let name_size = column.text_at(
        &name,
        style(13.0, Weight::Regular, palette.label()),
        left,
        Some(column.right - left - PERCENT_WIDTH),
    );
    column.y += on_the_same_line(name_size.height, percent_size.height);
    column.text_at(
        &percent,
        percent_style,
        column.right - percent_size.width,
        None,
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
        app.volume.percent,
        dimmed(palette.mint, app.volume.muted),
        slider,
        APP_KNOB_RADIUS,
        format!("{} {}", locale.pick("Volumen de", "Volume of"), name),
    );
    column.y = top + APP_ROW_HEIGHT;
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
            apps_known: true,
        }
    }

    fn panel(reading: &SoundReading, main: Volume, locale: Locale) -> Scene {
        sound_panel(
            reading,
            main,
            false,
            &Palette::dark(),
            &FixedWidthText,
            locale,
        )
    }

    fn with_outputs_open(reading: &SoundReading, locale: Locale) -> Scene {
        sound_panel(
            reading,
            HALF,
            true,
            &Palette::dark(),
            &FixedWidthText,
            locale,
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
    fn the_closed_list_only_shows_the_output_in_use() {
        let scene = panel(&reading(Vec::new()), HALF, SPANISH);
        assert!(texts(&scene).contains(&"Speakers"));
        assert!(!texts(&scene).contains(&"Screen"));
        assert!(texts(&scene).contains(&"Ninguna aplicación está usando el sonido"));
        assert!(
            elements(&scene)
                .iter()
                .any(|element| element.name == "Salida: Speakers, ver las demás")
        );
    }

    #[test]
    fn the_open_list_offers_the_others_above_a_button_that_does_not_move() {
        let from_bottom = |scene: &Scene| {
            let list = Action::Sound(SoundCommand::ToggleOutputs);
            let hit = scene.hits.iter().find(|hit| hit.action == list);
            hit.map(|hit| scene.size.height - hit.area.top)
        };
        let closed = panel(&reading(Vec::new()), HALF, SPANISH);
        let open = with_outputs_open(&reading(Vec::new()), SPANISH);
        assert!(from_bottom(&open).is_some());
        assert_eq!(from_bottom(&open), from_bottom(&closed));
        let chosen: Vec<&Action> = open
            .hits
            .iter()
            .map(|hit| &hit.action)
            .filter(|action| matches!(action, Action::Sound(SoundCommand::UseOutput(_))))
            .collect();
        assert_eq!(
            chosen,
            [&Action::Sound(SoundCommand::UseOutput("screen".to_owned()))]
        );
    }

    #[test]
    fn an_app_that_sounds_somewhere_else_says_where() {
        let elsewhere = AppVolume {
            other_output: Some("Screen".to_owned()),
            ..app("Music", 40)
        };
        let scene = panel(&reading(vec![elsewhere]), HALF, SPANISH);
        assert!(texts(&scene).contains(&"Music, Screen"));
    }

    #[test]
    fn apps_that_were_not_read_yet_are_not_said_to_be_silent() {
        let mut unread = reading(Vec::new());
        unread.apps_known = false;
        let scene = panel(&unread, HALF, ENGLISH);
        assert!(!texts(&scene).contains(&"No app is using sound"));
    }

    #[test]
    fn a_single_output_has_no_list() {
        let mut only = reading(Vec::new());
        only.outputs.truncate(1);
        let scene = panel(&only, HALF, ENGLISH);
        assert!(texts(&scene).contains(&"Speakers"));
        let list = Action::Sound(SoundCommand::ToggleOutputs);
        assert!(!scene.hits.iter().any(|hit| hit.action == list));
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
