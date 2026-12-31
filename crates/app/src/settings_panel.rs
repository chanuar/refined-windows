use refined_windows_core::accessibility::Label;
use refined_windows_core::corners;
use refined_windows_core::hotkey::Shortcut;
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Scene, Shape, TextMetrics, Weight,
};
use refined_windows_core::version::Version;

use crate::app_updates::{CURRENT, DOWNLOAD_PAGE};
use crate::card_scenes::wrapped;
use crate::language::{Language, LanguageChoice, Locale};
use crate::panel_rows::{ROW_HEIGHT, SECTION_GAP, SWITCH_WIDTH, draw_switch, row_area};
use crate::panel_scenes::Column;
use crate::theme::{Palette, style};

pub(crate) const SETTINGS_PANEL_WIDTH: f32 = 340.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const CHIP_PADDING_X: f32 = 8.0;
const CHIP_HEIGHT: f32 = 22.0;
const CHIP_FILL_ALPHA: u8 = 26;
const STARTUP_BLOCKED_NOTE: [[&str; 2]; 2] = [
    [
        "Windows lo tiene desactivado. Actívalo en",
        "Configuración > Aplicaciones > Inicio.",
    ],
    [
        "Windows has it turned off. Turn it on in",
        "Settings > Apps > Startup.",
    ],
];

pub(crate) const NOTIFICATIONS_DENIED_NOTE: [[&str; 2]; 2] = [
    [
        "Windows no deja leerlas. Actívalo en Configuración >",
        "Privacidad y seguridad > Notificaciones.",
    ],
    [
        "Windows does not let the app read them. Turn it on in",
        "Settings > Privacy & security > Notifications.",
    ],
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
    pub(crate) windows_key_opens_start: bool,
    pub(crate) show_recent_files: bool,
    pub(crate) check_for_updates: bool,
    pub(crate) claude_sessions: bool,
    /// Its hooks could not be added to the settings of Claude Code.
    pub(crate) claude_hooks_failed: bool,
    pub(crate) version: VersionRows,
    pub(crate) pills: Vec<PillSwitch>,
    pub(crate) language: LanguageChoice,
    pub(crate) hotkeys: Vec<HotkeyRow>,
    pub(crate) problems: Vec<&'static str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct VersionRows {
    pub(crate) newer: Option<Version>,
    pub(crate) note: Option<String>,
    pub(crate) failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PillSwitch {
    pub(crate) pill: usize,
    pub(crate) label: &'static str,
    pub(crate) shown: bool,
    pub(crate) notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HotkeyRow {
    pub(crate) shortcut: Shortcut,
    pub(crate) hotkey: String,
    pub(crate) state: HotkeyState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum HotkeyState {
    #[default]
    Idle,
    Recording,
    Failed(String),
}

fn taskbar_rows(column: &mut Column<'_>, panel: &SettingsPanel, palette: &Palette, locale: Locale) {
    switch_row(
        column,
        locale.pick(
            "Islas cuando ninguna ventana toca la barra",
            "Islands when no window touches the bar",
        ),
        panel.taskbar_islands,
        Preference::TaskbarIslands,
    );
    switch_row(
        column,
        locale.pick(
            "Contar las notificaciones junto al reloj",
            "Count notifications next to the clock",
        ),
        panel.count_notifications,
        Preference::CountNotifications,
    );
    if panel.notifications_denied {
        let [spanish, english] = NOTIFICATIONS_DENIED_NOTE;
        warn(column, &locale.pick(spanish, english), palette);
    }
    switch_row(
        column,
        locale.pick(
            "La tecla Windows abre este menú de inicio",
            "The Windows key opens this Start menu",
        ),
        panel.windows_key_opens_start,
        Preference::WindowsKeyOpensStart,
    );
    switch_row(
        column,
        locale.pick(
            "Archivos recientes en el menú de inicio",
            "Recent files in the Start menu",
        ),
        panel.show_recent_files,
        Preference::ShowRecentFiles,
    );
}

pub(crate) fn settings_panel(
    panel: &SettingsPanel,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(
        metrics,
        palette,
        SETTINGS_PANEL_WIDTH,
        PADDING_X,
        PADDING_TOP,
    );
    column.line(
        locale.pick("Ajustes", "Settings"),
        style(16.0, Weight::Semibold, palette.text()),
    );
    for problem in &panel.problems {
        column.line(problem, style(11.0, Weight::Regular, palette.amber_text));
    }
    column.gap(8.0);
    switch_row(
        &mut column,
        locale.pick("Iniciar con Windows", "Start with Windows"),
        panel.start_with_windows,
        Preference::StartWithWindows,
    );
    if panel.startup_blocked {
        let [spanish, english] = STARTUP_BLOCKED_NOTE;
        warn(&mut column, &locale.pick(spanish, english), palette);
    }
    switch_row(
        &mut column,
        locale.pick(
            "Avisar al 80% y al 92% de uso",
            "Warn me at 80% and 92% usage",
        ),
        panel.usage_alerts,
        Preference::UsageAlerts,
    );
    switch_row(
        &mut column,
        locale.pick(
            "Sustituir la barra de tareas de Windows",
            "Replace the Windows taskbar",
        ),
        panel.own_taskbar,
        Preference::OwnTaskbar,
    );
    if panel.own_taskbar {
        taskbar_rows(&mut column, panel, palette, locale);
    }
    claude_rows(&mut column, panel, locale);
    language_row(&mut column, panel.language, locale);
    for row in &panel.hotkeys {
        hotkey_row(&mut column, row, locale);
    }
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(SECTION_GAP);
    column.line(
        locale.pick("Píldoras", "Pills"),
        style(12.0, Weight::Semibold, palette.secondary()),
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
    version_rows(&mut column, panel, locale);
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(4.0);
    action_row(
        &mut column,
        locale.pick("Salir de Refined Windows", "Quit Refined Windows"),
        Action::Quit,
    );
    column.into_scene(SETTINGS_PANEL_WIDTH, PADDING_BOTTOM)
}

fn claude_rows(column: &mut Column<'_>, panel: &SettingsPanel, locale: Locale) {
    let palette = column.palette;
    switch_row(
        column,
        locale.pick(
            "Sesiones de Claude Code en la barra",
            "Claude Code sessions in the bar",
        ),
        panel.claude_sessions,
        Preference::ClaudeSessions,
    );
    let (note, color) = if panel.claude_sessions && panel.claude_hooks_failed {
        (
            locale.pick(
                "No se han podido cambiar los ajustes de Claude Code, así que no cuenta lo que hace.",
                "The settings of Claude Code could not be changed, so it does not tell what it does.",
            ),
            palette.amber_text,
        )
    } else {
        (
            locale.pick(
                "Al activarlo se añaden hooks a los ajustes de Claude Code. Antes se guarda una copia, y al desactivarlo se quitan.",
                "Turning it on adds hooks to the settings of Claude Code. A copy is kept first, and turning it off removes them.",
            ),
            palette.secondary(),
        )
    };
    wrapped_note(column, note, color);
}

fn warn(column: &mut Column<'_>, lines: &[&str], palette: &Palette) {
    for line in lines {
        column.line(line, style(11.0, Weight::Regular, palette.amber_text));
    }
}

fn switch_row(column: &mut Column<'_>, label: &str, on: bool, preference: Preference) {
    let top = column.y;
    row_label(column, label, top);
    draw_switch(column, on, top, ROW_HEIGHT);
    column.labels.push(Label {
        area: row_area(column, top, ROW_HEIGHT),
        text: label.to_owned(),
        checked: Some(on),
    });
    finish_row(column, top, Action::Toggle(preference));
}

fn hotkey_row(column: &mut Column<'_>, row: &HotkeyRow, locale: Locale) {
    let palette = column.palette;
    let top = column.y;
    let label = match row.shortcut {
        Shortcut::FirstPanel => locale.pick("Atajo del primer panel", "First panel shortcut"),
        Shortcut::Clipboard => locale.pick("Atajo del portapapeles", "Clipboard shortcut"),
        Shortcut::ClaudeTask => locale.pick(
            "Atajo de nueva tarea para Claude",
            "New task for Claude shortcut",
        ),
    };
    row_label(column, label, top);
    let (chip_text, chip_color) = match &row.state {
        HotkeyState::Recording => (
            locale.pick("Pulsa la combinación", "Press the keys"),
            palette.amber_text,
        ),
        HotkeyState::Idle | HotkeyState::Failed(_) => (row.hotkey.as_str(), palette.text()),
    };
    chip(column, chip_text, chip_color, top);
    finish_row(column, top, Action::RecordHotkey(row.shortcut));
    let (note, color) = match &row.state {
        HotkeyState::Idle => return,
        HotkeyState::Recording => (
            locale
                .pick("Esc para cancelar.", "Esc to cancel.")
                .to_owned(),
            palette.secondary(),
        ),
        HotkeyState::Failed(tried) => (
            match locale.language {
                Language::Spanish => {
                    format!("No se pudo usar {tried}. Puede que otra aplicación ya lo use.")
                }
                Language::English => {
                    format!("{tried} could not be used. Another app may be using it.")
                }
            },
            palette.amber_text,
        ),
    };
    wrapped_note(column, &note, color);
}

fn version_rows(column: &mut Column<'_>, panel: &SettingsPanel, locale: Locale) {
    let palette = column.palette;
    let VersionRows {
        newer,
        note,
        failed,
    } = &panel.version;
    switch_row(
        column,
        locale.pick(
            "Avisar cuando haya una versión nueva",
            "Tell me when there is a new version",
        ),
        panel.check_for_updates,
        Preference::CheckForUpdates,
    );
    if let Some(newer) = newer {
        let label = match locale.language {
            Language::Spanish => format!("Versión {newer} disponible"),
            Language::English => format!("Version {newer} is available"),
        };
        chip_row(
            column,
            &label,
            locale.pick("Descargar", "Download"),
            Action::OpenUrl(DOWNLOAD_PAGE.to_owned()),
        );
    }
    let label = match (locale.language, newer) {
        (Language::Spanish, None) => format!("Versión {CURRENT}"),
        (Language::English, None) => format!("Version {CURRENT}"),
        (Language::Spanish, Some(_)) => format!("Tienes la {CURRENT}"),
        (Language::English, Some(_)) => format!("You have {CURRENT}"),
    };
    chip_row(
        column,
        &label,
        locale.pick("Comprobar ahora", "Check now"),
        Action::CheckForUpdates,
    );
    if let Some(note) = note {
        let color = if *failed {
            palette.amber_text
        } else {
            palette.secondary()
        };
        wrapped_note(column, note, color);
    }
}

fn chip_row(column: &mut Column<'_>, label: &str, chip_text: &str, action: Action) {
    let top = column.y;
    row_label(column, label, top);
    chip(column, chip_text, column.palette.text(), top);
    column.labels.push(Label {
        area: row_area(column, top, ROW_HEIGHT),
        text: format!("{label}: {chip_text}"),
        checked: None,
    });
    finish_row(column, top, action);
}

fn wrapped_note(column: &mut Column<'_>, note: &str, color: Color) {
    let note_style = style(11.0, Weight::Regular, color);
    for line in wrapped(note, column.width(), |text| {
        column.measure(text, note_style).width
    }) {
        column.line(&line, note_style);
    }
}

fn language_row(column: &mut Column<'_>, choice: LanguageChoice, locale: Locale) {
    chip_row(
        column,
        locale.pick("Idioma", "Language"),
        choice.name(locale),
        Action::Toggle(Preference::Language),
    );
}

fn chip(column: &mut Column<'_>, text: &str, color: Color, top: f32) {
    let palette = column.palette;
    let chip_style = style(12.0, Weight::Semibold, color);
    let size = column.measure(text, chip_style);
    let chip = Area::new(
        column.right - size.width - 2.0 * CHIP_PADDING_X,
        top + (ROW_HEIGHT - CHIP_HEIGHT) / 2.0,
        size.width + 2.0 * CHIP_PADDING_X,
        CHIP_HEIGHT,
    );
    column.fill(chip, corners::ROW, palette.ink(CHIP_FILL_ALPHA));
    column.shapes.push(Shape::Text {
        origin: Point {
            x: chip.left + CHIP_PADDING_X,
            y: chip.top + (CHIP_HEIGHT - size.height) / 2.0,
        },
        text: text.to_owned(),
        style: chip_style,
        max_width: None,
    });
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

fn finish_row(column: &mut Column<'_>, top: f32, action: Action) {
    column.hits.push(HitArea {
        area: row_area(column, top, ROW_HEIGHT),
        action,
    });
    column.y = top + ROW_HEIGHT;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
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
            windows_key_opens_start: true,
            show_recent_files: true,
            check_for_updates: true,
            claude_sessions: true,
            claude_hooks_failed: false,
            version: VersionRows::default(),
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
            language: LanguageChoice::Automatic,
            hotkeys: vec![
                HotkeyRow {
                    shortcut: Shortcut::FirstPanel,
                    hotkey: "Ctrl+Alt+B".to_owned(),
                    state,
                },
                HotkeyRow {
                    shortcut: Shortcut::Clipboard,
                    hotkey: "Win+Alt+V".to_owned(),
                    state: HotkeyState::Idle,
                },
            ],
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
        let scene = settings_panel(
            &panel(HotkeyState::Idle),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let actions: Vec<&Action> = scene.hits.iter().map(|hit| &hit.action).collect();
        assert_eq!(
            actions,
            vec![
                &Action::Toggle(Preference::StartWithWindows),
                &Action::Toggle(Preference::UsageAlerts),
                &Action::Toggle(Preference::OwnTaskbar),
                &Action::Toggle(Preference::ClaudeSessions),
                &Action::Toggle(Preference::Language),
                &Action::RecordHotkey(Shortcut::FirstPanel),
                &Action::RecordHotkey(Shortcut::Clipboard),
                &Action::Toggle(Preference::ShowPill(0)),
                &Action::Toggle(Preference::ShowPill(1)),
                &Action::Toggle(Preference::CheckForUpdates),
                &Action::CheckForUpdates,
                &Action::Quit,
            ]
        );
    }

    #[test]
    fn problems_and_missing_data_are_explained() {
        let scene = settings_panel(
            &panel(HotkeyState::Idle),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!(texts(&scene).contains(&"No se han podido guardar los ajustes"));
        assert!(texts(&scene).contains(&"Sin datos: falta GitHub CLI (gh)"));
    }

    #[test]
    fn a_blocked_startup_says_where_to_turn_it_on() {
        let mut state = panel(HotkeyState::Idle);
        let explained = |state: &SettingsPanel| {
            let scene = settings_panel(state, &Palette::dark(), &FixedWidthText, SPANISH);
            texts(&scene).contains(&"Configuración > Aplicaciones > Inicio.")
        };
        assert!(!explained(&state));
        state.startup_blocked = true;
        assert!(explained(&state));
    }

    #[test]
    fn rows_do_not_overlap() {
        let scene = settings_panel(
            &panel(HotkeyState::Idle),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        for pair in scene.hits.windows(2) {
            assert!(pair[0].area.top + pair[0].area.height <= pair[1].area.top);
        }
        let last = scene.hits.last().expect("rows");
        assert!(last.area.top + last.area.height <= scene.size.height);
    }

    #[test]
    fn switches_show_their_state() {
        let dark = Palette::dark();
        let scene = settings_panel(
            &panel(HotkeyState::Idle),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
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
            vec![
                dark.track(),
                MINT,
                dark.track(),
                MINT,
                MINT,
                dark.track(),
                MINT
            ]
        );
    }

    #[test]
    fn a_new_version_can_be_downloaded_from_its_page() {
        let mut state = panel(HotkeyState::Idle);
        let download = Action::OpenUrl(DOWNLOAD_PAGE.to_owned());
        let drawn = |state: &SettingsPanel| {
            settings_panel(state, &Palette::dark(), &FixedWidthText, SPANISH)
        };
        assert!(drawn(&state).hits.iter().all(|hit| hit.action != download));
        state.version = VersionRows {
            newer: Version::parse("999.0.0"),
            note: Some("Comprobado a las 21:30.".to_owned()),
            failed: false,
        };
        let scene = drawn(&state);
        assert!(scene.hits.iter().any(|hit| hit.action == download));
        assert!(texts(&scene).contains(&"Versión 999.0.0 disponible"));
        assert!(texts(&scene).contains(&"Comprobado a las 21:30."));
    }

    #[test]
    fn denied_notifications_are_explained_under_their_switch() {
        let explained = |own_taskbar, notifications_denied| {
            let panel = SettingsPanel {
                own_taskbar,
                notifications_denied,
                ..panel(HotkeyState::Idle)
            };
            texts(&settings_panel(
                &panel,
                &Palette::dark(),
                &FixedWidthText,
                SPANISH,
            ))
            .contains(&NOTIFICATIONS_DENIED_NOTE[0][0])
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
            &FixedWidthText,
            SPANISH
        )));
        state.own_taskbar = true;
        assert!(islands(&settings_panel(
            &state,
            &Palette::dark(),
            &FixedWidthText,
            SPANISH
        )));
    }

    #[test]
    fn the_hotkey_row_follows_the_recording_state() {
        let idle = settings_panel(
            &panel(HotkeyState::Idle),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!(texts(&idle).contains(&"Ctrl+Alt+B"));
        let recording = settings_panel(
            &panel(HotkeyState::Recording),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!(texts(&recording).contains(&"Pulsa la combinación"));
        assert!(texts(&recording).contains(&"Esc para cancelar."));
        let failed = settings_panel(
            &panel(HotkeyState::Failed("Ctrl+Alt+X".to_owned())),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let texts = texts(&failed);
        assert!(
            texts
                .join(" ")
                .contains("No se pudo usar Ctrl+Alt+X. Puede que otra aplicación ya lo use.")
        );
        assert!(
            !texts.contains(&"No se pudo usar Ctrl+Alt+X. Puede que otra aplicación ya lo use.")
        );
    }
}
