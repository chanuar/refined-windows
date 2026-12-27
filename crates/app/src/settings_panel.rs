use refined_windows_core::accessibility::Label;
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, TextMetrics, Weight,
};

use crate::panel_scenes::Column;
use crate::theme::{Palette, style};

pub(crate) const SETTINGS_PANEL_WIDTH: f32 = 340.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const ROW_HEIGHT: f32 = 34.0;
const ROW_INSET: f32 = 8.0;
const SECTION_GAP: f32 = 12.0;
const SWITCH_WIDTH: f32 = 36.0;
const SWITCH_HEIGHT: f32 = 20.0;
const KNOB_INSET: f32 = 2.0;
const CHIP_PADDING_X: f32 = 8.0;
const CHIP_HEIGHT: f32 = 22.0;
const CHIP_FILL_ALPHA: u8 = 26;
const STARTUP_BLOCKED_NOTE: [&str; 2] = [
    "Windows lo tiene desactivado. Actívalo en",
    "Configuración > Aplicaciones > Inicio.",
];

const NOTIFICATIONS_DENIED_NOTE: [&str; 2] = [
    "Windows no deja leerlas. Actívalo en Configuración >",
    "Privacidad y seguridad > Notificaciones.",
];

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is the state of one switch row"
)]
pub(crate) struct SettingsPanel {
    pub(crate) start_with_windows: bool,
    pub(crate) startup_blocked: bool,
    pub(crate) usage_alerts: bool,
    pub(crate) own_taskbar: bool,
    pub(crate) taskbar_islands: bool,
    pub(crate) count_notifications: bool,
    pub(crate) notifications_denied: bool,
    pub(crate) pills: Vec<PillSwitch>,
    pub(crate) hotkey: String,
    pub(crate) hotkey_state: HotkeyState,
    pub(crate) problems: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PillSwitch {
    pub(crate) pill: usize,
    pub(crate) label: &'static str,
    pub(crate) shown: bool,
    pub(crate) notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HotkeyState {
    Idle,
    Recording,
    Failed(String),
}

pub(crate) fn settings_panel(
    panel: &SettingsPanel,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> Scene {
    let mut column = Column::new(
        metrics,
        palette,
        SETTINGS_PANEL_WIDTH,
        PADDING_X,
        PADDING_TOP,
    );
    column.line("Ajustes", style(15.0, Weight::Semibold, palette.text()));
    for problem in &panel.problems {
        column.line(problem, style(11.0, Weight::Regular, palette.amber_text));
    }
    column.gap(8.0);
    switch_row(
        &mut column,
        "Iniciar con Windows",
        panel.start_with_windows,
        Preference::StartWithWindows,
    );
    if panel.startup_blocked {
        warn(&mut column, &STARTUP_BLOCKED_NOTE, palette);
    }
    switch_row(
        &mut column,
        "Avisar al pasar del 80 % de uso",
        panel.usage_alerts,
        Preference::UsageAlerts,
    );
    switch_row(
        &mut column,
        "Barra de tareas propia",
        panel.own_taskbar,
        Preference::OwnTaskbar,
    );
    if panel.own_taskbar {
        switch_row(
            &mut column,
            "Islas cuando ninguna ventana toca la barra",
            panel.taskbar_islands,
            Preference::TaskbarIslands,
        );
        switch_row(
            &mut column,
            "Contar las notificaciones junto al reloj",
            panel.count_notifications,
            Preference::CountNotifications,
        );
        if panel.notifications_denied {
            warn(&mut column, &NOTIFICATIONS_DENIED_NOTE, palette);
        }
    }
    hotkey_row(&mut column, &panel.hotkey, &panel.hotkey_state);
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(SECTION_GAP);
    column.line(
        "Píldoras",
        style(11.0, Weight::Semibold, palette.secondary()),
    );
    column.gap(2.0);
    for pill in &panel.pills {
        switch_row(
            &mut column,
            pill.label,
            pill.shown,
            Preference::ShowPill(pill.pill),
        );
        for note in &pill.notes {
            column.line(note, style(11.0, Weight::Regular, palette.secondary()));
        }
    }
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(4.0);
    action_row(&mut column, "Salir de Refined Windows", Action::Quit);
    column.into_scene(SETTINGS_PANEL_WIDTH, PADDING_BOTTOM)
}

fn warn(column: &mut Column<'_>, lines: &[&str], palette: &Palette) {
    for line in lines {
        column.line(line, style(11.0, Weight::Regular, palette.amber_text));
    }
}

fn switch_row(column: &mut Column<'_>, label: &str, on: bool, preference: Preference) {
    let palette = column.palette;
    let top = column.y;
    row_label(column, label, top);
    let track = Area::new(
        column.right - SWITCH_WIDTH,
        top + (ROW_HEIGHT - SWITCH_HEIGHT) / 2.0,
        SWITCH_WIDTH,
        SWITCH_HEIGHT,
    );
    column.fill(
        track,
        SWITCH_HEIGHT / 2.0,
        if on { palette.mint } else { palette.track() },
    );
    let knob_radius = SWITCH_HEIGHT / 2.0 - KNOB_INSET;
    let knob_x = if on {
        track.left + track.width - KNOB_INSET - knob_radius
    } else {
        track.left + KNOB_INSET + knob_radius
    };
    column.shapes.push(Shape::Circle {
        center: Point {
            x: knob_x,
            y: track.top + SWITCH_HEIGHT / 2.0,
        },
        radius: knob_radius,
        fill: if on {
            palette.switch_knob()
        } else {
            palette.text()
        },
    });
    column.labels.push(Label {
        area: row_area(column, top),
        text: label.to_owned(),
        checked: Some(on),
    });
    finish_row(column, top, Action::Toggle(preference));
}

fn hotkey_row(column: &mut Column<'_>, hotkey: &str, state: &HotkeyState) {
    let palette = column.palette;
    let top = column.y;
    row_label(column, "Atajo de teclado", top);
    let (chip_text, chip_color) = match state {
        HotkeyState::Recording => ("Pulsa la combinación", palette.amber_text),
        HotkeyState::Idle | HotkeyState::Failed(_) => (hotkey, palette.text()),
    };
    let chip_style = style(12.0, Weight::Semibold, chip_color);
    let size = column.measure(chip_text, chip_style);
    let chip = Area::new(
        column.right - size.width - 2.0 * CHIP_PADDING_X,
        top + (ROW_HEIGHT - CHIP_HEIGHT) / 2.0,
        size.width + 2.0 * CHIP_PADDING_X,
        CHIP_HEIGHT,
    );
    column.fill(chip, 6.0, palette.ink(CHIP_FILL_ALPHA));
    column.shapes.push(Shape::Text {
        origin: Point {
            x: chip.left + CHIP_PADDING_X,
            y: chip.top + (CHIP_HEIGHT - size.height) / 2.0,
        },
        text: chip_text.to_owned(),
        style: chip_style,
        max_width: None,
    });
    finish_row(column, top, Action::RecordHotkey);
    let (note, color) = match state {
        HotkeyState::Idle => (
            "Abre el primer panel. Púlsalo para cambiarlo.".to_owned(),
            palette.secondary(),
        ),
        HotkeyState::Recording => ("Esc para cancelar.".to_owned(), palette.secondary()),
        HotkeyState::Failed(tried) => (
            format!("No se pudo usar {tried}. Puede que otra aplicación ya lo use."),
            palette.amber_text,
        ),
    };
    column.line(&note, style(11.0, Weight::Regular, color));
}

fn action_row(column: &mut Column<'_>, label: &str, action: Action) {
    let top = column.y;
    row_label(column, label, top);
    finish_row(column, top, action);
}

fn row_label(column: &mut Column<'_>, label: &str, top: f32) {
    let palette = column.palette;
    let label_style = style(13.0, Weight::Regular, palette.label());
    let size = column.measure(label, label_style);
    let room = column.width() - SWITCH_WIDTH - 12.0;
    column.shapes.push(Shape::Text {
        origin: Point {
            x: column.left,
            y: top + (ROW_HEIGHT - size.height) / 2.0,
        },
        text: label.to_owned(),
        style: label_style,
        max_width: Some(room),
    });
}

fn row_area(column: &Column<'_>, top: f32) -> Area {
    Area::new(
        column.left - ROW_INSET,
        top,
        column.width() + 2.0 * ROW_INSET,
        ROW_HEIGHT,
    )
}

fn finish_row(column: &mut Column<'_>, top: f32, action: Action) {
    column.hits.push(HitArea {
        area: row_area(column, top),
        action,
    });
    column.y = top + ROW_HEIGHT;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pill_scenes::tests::FixedWidthText;
    use refined_windows_core::scene::Color;

    use crate::theme::MINT;

    fn panel(state: HotkeyState) -> SettingsPanel {
        SettingsPanel {
            start_with_windows: false,
            startup_blocked: false,
            usage_alerts: true,
            own_taskbar: false,
            taskbar_islands: false,
            count_notifications: false,
            notifications_denied: false,
            pills: vec![
                PillSwitch {
                    pill: 0,
                    label: "GitHub",
                    shown: true,
                    notes: vec!["Sin datos: falta GitHub CLI (gh)".to_owned()],
                },
                PillSwitch {
                    pill: 1,
                    label: "Límites",
                    shown: false,
                    notes: Vec::new(),
                },
            ],
            hotkey: "Ctrl+Alt+B".to_owned(),
            hotkey_state: state,
            problems: vec!["No se han podido guardar los ajustes"],
        }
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
    fn every_row_has_its_action_in_order() {
        let scene = settings_panel(&panel(HotkeyState::Idle), &Palette::dark(), &FixedWidthText);
        let actions: Vec<&Action> = scene.hits.iter().map(|hit| &hit.action).collect();
        assert_eq!(
            actions,
            vec![
                &Action::Toggle(Preference::StartWithWindows),
                &Action::Toggle(Preference::UsageAlerts),
                &Action::Toggle(Preference::OwnTaskbar),
                &Action::RecordHotkey,
                &Action::Toggle(Preference::ShowPill(0)),
                &Action::Toggle(Preference::ShowPill(1)),
                &Action::Quit,
            ]
        );
    }

    #[test]
    fn problems_and_missing_data_are_explained() {
        let scene = settings_panel(&panel(HotkeyState::Idle), &Palette::dark(), &FixedWidthText);
        assert!(texts(&scene).contains(&"No se han podido guardar los ajustes"));
        assert!(texts(&scene).contains(&"Sin datos: falta GitHub CLI (gh)"));
    }

    #[test]
    fn a_blocked_startup_says_where_to_turn_it_on() {
        let mut state = panel(HotkeyState::Idle);
        let explained = |state: &SettingsPanel| {
            let scene = settings_panel(state, &Palette::dark(), &FixedWidthText);
            texts(&scene).contains(&"Configuración > Aplicaciones > Inicio.")
        };
        assert!(!explained(&state));
        state.startup_blocked = true;
        assert!(explained(&state));
    }

    #[test]
    fn rows_do_not_overlap() {
        let scene = settings_panel(&panel(HotkeyState::Idle), &Palette::dark(), &FixedWidthText);
        for pair in scene.hits.windows(2) {
            assert!(pair[0].area.top + pair[0].area.height <= pair[1].area.top);
        }
        let last = scene.hits.last().expect("rows");
        assert!(last.area.top + last.area.height <= scene.size.height);
    }

    #[test]
    fn switches_show_their_state() {
        let dark = Palette::dark();
        let scene = settings_panel(&panel(HotkeyState::Idle), &Palette::dark(), &FixedWidthText);
        let tracks: Vec<Color> = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Box { area, fill, .. } if (area.width - SWITCH_WIDTH).abs() < 0.01 => {
                    Some(*fill)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            tracks,
            vec![dark.track(), MINT, dark.track(), MINT, dark.track()]
        );
    }

    #[test]
    fn denied_notifications_are_explained_under_their_switch() {
        let explained = |own_taskbar, notifications_denied| {
            let panel = SettingsPanel {
                own_taskbar,
                notifications_denied,
                ..panel(HotkeyState::Idle)
            };
            texts(&settings_panel(&panel, &Palette::dark(), &FixedWidthText))
                .contains(&NOTIFICATIONS_DENIED_NOTE[0])
        };
        assert!(explained(true, true));
        assert!(!explained(true, false));
        assert!(!explained(false, true));
    }

    #[test]
    fn the_islands_row_appears_with_the_own_taskbar() {
        let mut state = panel(HotkeyState::Idle);
        let islands = |scene: &Scene| {
            scene
                .hits
                .iter()
                .any(|hit| hit.action == Action::Toggle(Preference::TaskbarIslands))
        };
        assert!(!islands(&settings_panel(
            &state,
            &Palette::dark(),
            &FixedWidthText
        )));
        state.own_taskbar = true;
        assert!(islands(&settings_panel(
            &state,
            &Palette::dark(),
            &FixedWidthText
        )));
    }

    #[test]
    fn the_hotkey_row_follows_the_recording_state() {
        let idle = settings_panel(&panel(HotkeyState::Idle), &Palette::dark(), &FixedWidthText);
        assert!(texts(&idle).contains(&"Ctrl+Alt+B"));
        let recording = settings_panel(
            &panel(HotkeyState::Recording),
            &Palette::dark(),
            &FixedWidthText,
        );
        assert!(texts(&recording).contains(&"Pulsa la combinación"));
        assert!(texts(&recording).contains(&"Esc para cancelar."));
        let failed = settings_panel(
            &panel(HotkeyState::Failed("Ctrl+Alt+X".to_owned())),
            &Palette::dark(),
            &FixedWidthText,
        );
        assert!(
            texts(&failed)
                .contains(&"No se pudo usar Ctrl+Alt+X. Puede que otra aplicación ya lo use.")
        );
    }
}
