use refined_windows_core::accessibility::Label;
use refined_windows_core::connections::{ConnectionsCommand, ConnectionsView};
use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::{Action, Area, Color, Weight};

use crate::connection_form::ConnectionForm;
use crate::connection_scenes::{
    BUTTON_GAP, device_glyph, draw_header, draw_note, draw_problem, draw_tall_row,
};
use crate::connections::{ConnectionsReading, JoinState};
use crate::language::{Language, Locale};
use crate::new_devices::{NewDevice, PairProblem, PairingStep};
use crate::panel_rows::{BUTTON_SIZE, draw_link, glyph_in};
use crate::panel_scenes::Column;
use crate::text_box::{draw_text_line, named_hit};
use crate::theme::style;
use crate::wifi_events::JoinProblem;

const FIELD_HEIGHT: f32 = 40.0;
const FIELD_ALPHA: u8 = 28;
const FIELD_INSET: f32 = 14.0;
const WIDE_BUTTON_HEIGHT: f32 = 36.0;
const QUIET_BUTTON_ALPHA: u8 = 28;
const CODE_SIZE: f32 = 30.0;
const MOST_NEW_DEVICES: usize = 8;
const SHOW: char = '\u{E7B3}';
const HIDE: char = '\u{ED1A}';

const fn connections(command: ConnectionsCommand) -> Action {
    Action::Connections(command)
}

pub(crate) fn draw_network(
    column: &mut Column<'_>,
    reading: &ConnectionsReading,
    form: &ConnectionForm,
    locale: Locale,
) {
    let Some(network) = &form.network else {
        return;
    };
    draw_header(column, &network.name, ConnectionsView::Wifi, locale);
    if form.wants_password() {
        draw_field(column, form, locale.pick("Contraseña", "Password"), locale);
    } else {
        draw_note(column, open_network_text(locale));
    }
    let state = reading.join_of(&network.id());
    let refused = match state {
        Some(JoinState::Failed(problem)) => Some(problem),
        _ => None,
    };
    if let Some(problem) = form.problem.or(refused) {
        draw_problem(column, join_problem_text(problem, locale));
    }
    if state == Some(JoinState::Trying) {
        draw_note(column, locale.pick("Conectando", "Connecting"));
        return;
    }
    column.gap(4.0);
    let connect = locale.pick("Conectar", "Connect");
    draw_buttons(
        column,
        &[(connect, connections(ConnectionsCommand::Submit))],
    );
}

const fn open_network_text(locale: Locale) -> &'static str {
    locale.pick(
        "Red abierta, no pide contraseña",
        "Open network, it asks for no password",
    )
}

pub(crate) const fn join_problem_text(problem: JoinProblem, locale: Locale) -> &'static str {
    match problem {
        JoinProblem::ImpossiblePassword => locale.pick(
            "Usa de 8 a 63 caracteres, sin tildes ni ñ",
            "Use 8 to 63 characters, without accents",
        ),
        JoinProblem::WrongPassword => locale.pick("Contraseña incorrecta", "Wrong password"),
        JoinProblem::OutOfRange => locale.pick("Fuera de alcance", "Out of range"),
        JoinProblem::NoAnswer => locale.pick("No se ha podido conectar", "Could not connect"),
    }
}

pub(crate) fn draw_new_devices(
    column: &mut Column<'_>,
    reading: &ConnectionsReading,
    form: &ConnectionForm,
    locale: Locale,
) {
    let title = locale.pick("Añadir un dispositivo", "Add a device");
    draw_header(column, title, ConnectionsView::Bluetooth, locale);
    if reading.bluetooth_on != Some(true) {
        draw_note(
            column,
            locale.pick("El Bluetooth está apagado", "Bluetooth is off"),
        );
        return;
    }
    match &reading.pairing {
        Some((device, PairingStep::ShowCode(code))) => {
            let ask = match locale.language {
                Language::Spanish => format!("Escribe este código en {}", device.name),
                Language::English => format!("Type this code on {}", device.name),
            };
            draw_code(column, &ask, code);
        }
        Some((device, PairingStep::CompareCode(code))) => {
            let ask = match locale.language {
                Language::Spanish => format!("¿Sale este código en {}?", device.name),
                Language::English => format!("Does {} show this code?", device.name),
            };
            draw_code(column, &ask, code);
            draw_answers(column, locale.pick("Sí", "Yes"), locale.pick("No", "No"));
        }
        Some((device, PairingStep::AskCode)) => {
            let ask = match locale.language {
                Language::Spanish => format!("Código de {}", device.name),
                Language::English => format!("Code for {}", device.name),
            };
            draw_note(column, &ask);
            draw_note(
                column,
                locale.pick("Suele ser 0000 o 1234", "Often 0000 or 1234"),
            );
            draw_field(column, form, locale.pick("Código", "Code"), locale);
            draw_answers(
                column,
                locale.pick("Emparejar", "Pair"),
                locale.pick("Cancelar", "Cancel"),
            );
        }
        _ => draw_found(column, reading, locale),
    }
    column.gap(4.0);
    draw_link(
        column,
        locale.pick(
            "Configuración de Bluetooth de Windows",
            "Windows Bluetooth settings",
        ),
        Action::Dock(DockCommand::OpenBluetoothSettings),
    );
}

fn draw_found(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    draw_note(
        column,
        locale.pick(
            "Pon el dispositivo en modo emparejamiento",
            "Put the device in pairing mode",
        ),
    );
    if reading.new_devices.is_empty() {
        draw_note(
            column,
            locale.pick("Buscando dispositivos", "Looking for devices"),
        );
    }
    for device in reading.new_devices.iter().take(MOST_NEW_DEVICES) {
        let note = new_device_note(device, reading.pairing.as_ref(), locale);
        draw_tall_row(
            column,
            device_glyph(device.kind),
            &device.name,
            note,
            Some(connections(ConnectionsCommand::Pair(device.id.clone()))),
        );
    }
}

fn new_device_note(
    device: &NewDevice,
    pairing: Option<&(NewDevice, PairingStep)>,
    locale: Locale,
) -> &'static str {
    let step = pairing
        .filter(|(paired, _)| paired.id == device.id)
        .map(|(_, step)| step);
    match step {
        None => locale.pick("Sin emparejar", "Not paired"),
        Some(PairingStep::Failed(PairProblem::NoAnswer)) => {
            locale.pick("No responde. ¿Está cerca?", "No answer. Is it nearby?")
        }
        Some(PairingStep::Failed(PairProblem::WrongCode)) => {
            locale.pick("El código no coincide", "The code does not match")
        }
        Some(PairingStep::Failed(PairProblem::Refused)) => {
            locale.pick("No se ha emparejado", "It was not paired")
        }
        Some(_) => locale.pick("Emparejando", "Pairing"),
    }
}

fn draw_code(column: &mut Column<'_>, ask: &str, code: &str) {
    draw_note(column, ask);
    let color = column.palette.text();
    column.line(code, style(CODE_SIZE, Weight::Semibold, color));
    column.gap(8.0);
}

fn draw_answers(column: &mut Column<'_>, accept: &str, refuse: &str) {
    let answer = |accept| connections(ConnectionsCommand::AnswerPairing { accept });
    draw_buttons(column, &[(accept, answer(true)), (refuse, answer(false))]);
}

fn draw_field(column: &mut Column<'_>, form: &ConnectionForm, name: &str, locale: Locale) {
    let palette = column.palette;
    let hides = form.wants_password();
    let area = Area::new(column.left, column.y, column.width(), FIELD_HEIGHT);
    column.fill(area, FIELD_HEIGHT / 2.0, palette.ink(FIELD_ALPHA));
    let eye = Area::new(
        area.left + area.width - BUTTON_SIZE - 4.0,
        area.top + (FIELD_HEIGHT - BUTTON_SIZE) / 2.0,
        if hides { BUTTON_SIZE } else { 0.0 },
        BUTTON_SIZE,
    );
    if hides {
        let glyph = if form.shows_text { HIDE } else { SHOW };
        glyph_in(column, glyph, eye, palette.secondary());
        column.labels.push(Label {
            area: eye,
            text: locale
                .pick("Ver la contraseña", "Show the password")
                .to_owned(),
            checked: Some(form.shows_text),
        });
        column.hits.push(refined_windows_core::scene::HitArea {
            area: eye,
            action: connections(ConnectionsCommand::ToggleHiddenText),
        });
    }
    let shown = if hides { form.shown() } else { form.plain() };
    let right = if hides {
        eye.left
    } else {
        area.left + area.width - FIELD_INSET
    };
    let left = area.left + FIELD_INSET;
    let line = Area::new(left, area.top, right - left, area.height);
    draw_text_line(column, &shown, name, line);
    named_hit(
        column,
        area,
        name.to_owned(),
        connections(ConnectionsCommand::EditText),
    );
    column.y = area.top + FIELD_HEIGHT;
    column.gap(8.0);
}

/// The first one is what the user most likely wants.
fn draw_buttons(column: &mut Column<'_>, buttons: &[(&str, Action)]) {
    let palette = column.palette;
    let count = f32::from(u8::try_from(buttons.len()).unwrap_or(u8::MAX));
    let width = (column.width() - BUTTON_GAP * (count - 1.0)) / count;
    let top = column.y;
    let mut left = column.left;
    let looks = std::iter::once((palette.mint, palette.on_accent)).chain(std::iter::repeat((
        palette.ink(QUIET_BUTTON_ALPHA),
        palette.text(),
    )));
    for ((text, action), (fill, color)) in buttons.iter().zip(looks) {
        let area = Area::new(left, top, width, WIDE_BUTTON_HEIGHT);
        draw_button(column, area, text, fill, color);
        named_hit(column, area, (*text).to_owned(), action.clone());
        left += width + BUTTON_GAP;
    }
    column.y = top + WIDE_BUTTON_HEIGHT;
    column.gap(8.0);
}

fn draw_button(column: &mut Column<'_>, area: Area, text: &str, fill: Color, color: Color) {
    column.fill(area, area.height / 2.0, fill);
    let style = style(13.0, Weight::Semibold, color);
    let size = column.measure(text, style);
    column.y = area.top + (area.height - size.height) / 2.0;
    column.text_at(
        text,
        style,
        area.left + (area.width - size.width) / 2.0,
        None,
    );
}
