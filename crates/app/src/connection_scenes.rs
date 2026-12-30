use refined_windows_core::accessibility::Label;
use refined_windows_core::connections::{ConnectionsCommand, ConnectionsView, RadioKind};
use refined_windows_core::corners;
use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::{Action, Area, Color, HitArea, Scene, TextMetrics, Weight};
use refined_windows_core::slider::Level;

use crate::connection_form::ConnectionForm;
use crate::connections::{ConnectionsReading, JoinState, Screen};
use crate::format;
use crate::joining_scenes::{draw_network, draw_new_devices, join_problem_text};
use crate::language::{Language, Locale};
use crate::panel_rows::{
    BUTTON_SIZE, GAP, GLYPH_SIZE, KNOB_RADIUS, OPENS, ROW_INSET, SECTION_GAP, SWITCH_WIDTH,
    draw_link, draw_slider, draw_switch, glyph_in, row_area,
};
use crate::panel_scenes::Column;
use crate::radios::{DeviceKind, Link, PairedDevice, RadioProblem};
use crate::theme::{Palette, style};
use crate::wifi::{NearbyNetworks, WifiNetwork};
use crate::wifi_profile::Security;

const PANEL_WIDTH: f32 = 360.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 14.0;
const TILE_HEIGHT: f32 = 56.0;
const TILE_RADIUS: f32 = corners::CARD;
pub(crate) const BUTTON_GAP: f32 = 10.0;
const TILE_PADDING: f32 = 12.0;
const TILE_FILL_ALPHA: u8 = 20;
const DETAILS_WIDTH: f32 = 34.0;
const TALL_ROW_HEIGHT: f32 = 46.0;
const MOST_NETWORKS: usize = 7;
const MOST_DEVICES: usize = 8;
const BACK: char = '\u{E72B}';
const BLUETOOTH: char = '\u{E702}';
const WIRED: char = '\u{E839}';
const BRIGHTNESS: char = '\u{E706}';
const LOCATION: char = '\u{E81D}';
const WIFI_BARS: [char; 4] = ['\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];

pub(crate) fn connections_panel(
    reading: &ConnectionsReading,
    view: ConnectionsView,
    form: &ConnectionForm,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    match view {
        ConnectionsView::Main => draw_main(&mut column, reading, locale),
        ConnectionsView::Wifi => draw_wifi(&mut column, reading, locale),
        ConnectionsView::Network => draw_network(&mut column, reading, form, locale),
        ConnectionsView::Bluetooth => draw_bluetooth(&mut column, reading, locale),
        ConnectionsView::NewDevices => draw_new_devices(&mut column, reading, form, locale),
    }
    let mut scene = column.into_scene(PANEL_WIDTH, PADDING_BOTTOM);
    if scene.hits.iter().any(|hit| hit.action.is_field()) {
        scene.hides_text = form.wants_password() && !form.shows_text;
        let shown = if scene.hides_text {
            form.shown()
        } else {
            form.plain()
        };
        scene.typed = Some(shown.text().to_owned());
    }
    scene
}

fn draw_main(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    column.line(
        locale.pick("Conexiones", "Connections"),
        style(16.0, Weight::Semibold, column.palette.text()),
    );
    column.gap(SECTION_GAP);
    draw_tiles(column, reading, locale);
    if let Some((kind, problem)) = reading.problem {
        draw_problem(column, problem_text(kind, problem, locale));
    }
    if reading.wired {
        draw_tall_row(
            column,
            WIRED,
            "Ethernet",
            locale.pick("Conectado por cable", "Connected by cable"),
            None,
        );
        column.gap(4.0);
    }
    for screen in &reading.screens {
        draw_brightness(column, screen, reading.screens.len() > 1, locale);
    }
    draw_link(
        column,
        locale.pick("Más ajustes de Windows", "More Windows settings"),
        Action::Dock(DockCommand::OpenQuickSettings),
    );
}

struct Tile {
    kind: RadioKind,
    on: bool,
    glyph: char,
    note: String,
    details: ConnectionsView,
}

fn draw_tiles(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    let wifi = reading.wifi_on.map(|on| Tile {
        kind: RadioKind::Wifi,
        on,
        glyph: WIFI_BARS[3],
        note: match &reading.wifi_name {
            Some(name) if on => name.clone(),
            _ => state_name(on, locale).to_owned(),
        },
        details: ConnectionsView::Wifi,
    });
    let bluetooth = reading.bluetooth_on.map(|on| Tile {
        kind: RadioKind::Bluetooth,
        on,
        glyph: BLUETOOTH,
        note: if on {
            connected_count(&reading.devices, locale)
        } else {
            state_name(on, locale).to_owned()
        },
        details: ConnectionsView::Bluetooth,
    });
    let tiles: Vec<Tile> = wifi.into_iter().chain(bluetooth).collect();
    let width = match tiles.len() {
        0 => return,
        1 => column.width(),
        _ => (column.width() - BUTTON_GAP) / 2.0,
    };
    let top = column.y;
    let mut left = column.left;
    for tile in &tiles {
        draw_tile(
            column,
            tile,
            Area::new(left, top, width, TILE_HEIGHT),
            locale,
        );
        left += width + BUTTON_GAP;
    }
    column.y = top + TILE_HEIGHT + SECTION_GAP;
}

fn draw_tile(column: &mut Column<'_>, tile: &Tile, area: Area, locale: Locale) {
    let palette = column.palette;
    let (fill, name_color, note_color) = if tile.on {
        (palette.mint, palette.on_accent, palette.on_accent)
    } else {
        (
            palette.ink(TILE_FILL_ALPHA),
            palette.text(),
            palette.secondary(),
        )
    };
    column.fill(area, TILE_RADIUS, fill);
    let icon = Area::new(area.left + TILE_PADDING, area.top, GLYPH_SIZE, area.height);
    glyph_in(column, tile.glyph, icon, name_color);
    let details = Area::new(
        area.left + area.width - DETAILS_WIDTH,
        area.top,
        DETAILS_WIDTH,
        area.height,
    );
    glyph_in(column, OPENS, details, note_color);
    let name = radio_name(tile.kind, locale);
    let text_left = icon.left + icon.width + 10.0;
    draw_two_lines(
        column,
        (name, name_color),
        (&tile.note, note_color),
        Area::new(text_left, area.top, details.left - text_left, area.height),
    );
    let switch = Area::new(area.left, area.top, area.width - DETAILS_WIDTH, area.height);
    column.labels.push(Label {
        area: switch,
        text: format!("{name}, {}", tile.note),
        checked: Some(tile.on),
    });
    column.hits.push(HitArea {
        area: switch,
        action: Action::Connections(ConnectionsCommand::Toggle(tile.kind)),
    });
    column.labels.push(Label {
        area: details,
        text: match tile.kind {
            RadioKind::Wifi => locale.pick("Redes wifi", "Wi-Fi networks"),
            RadioKind::Bluetooth => locale.pick("Dispositivos Bluetooth", "Bluetooth devices"),
        }
        .to_owned(),
        checked: None,
    });
    column.hits.push(HitArea {
        area: details,
        action: Action::Connections(ConnectionsCommand::Show(tile.details)),
    });
}

fn draw_brightness(column: &mut Column<'_>, screen: &Screen, named: bool, locale: Locale) {
    let palette = column.palette;
    let label = locale.pick("Brillo", "Brightness");
    let name = if named && !screen.name.is_empty() {
        format!("{label}, {}", screen.name)
    } else {
        label.to_owned()
    };
    column.spread(
        &name,
        style(13.0, Weight::Semibold, palette.text()),
        &format::percent(f64::from(screen.percent)),
        style(13.0, Weight::Regular, palette.secondary()),
    );
    column.gap(2.0);
    let top = column.y;
    let icon = Area::new(column.left - ROW_INSET, top, BUTTON_SIZE, BUTTON_SIZE);
    glyph_in(column, BRIGHTNESS, icon, palette.text());
    let left = icon.left + icon.width + 4.0;
    draw_slider(
        column,
        Level::Brightness(screen.id.clone()),
        screen.percent,
        palette.mint,
        Area::new(left, top, column.right - left, BUTTON_SIZE),
        KNOB_RADIUS,
        name,
    );
    column.y = top + BUTTON_SIZE + 8.0;
}

fn draw_wifi(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    draw_view_header(column, RadioKind::Wifi, reading, locale);
    if reading.wifi_on == Some(true) {
        draw_networks(column, reading, locale);
    } else {
        draw_note(column, locale.pick("El wifi está apagado", "Wi-Fi is off"));
    }
    column.gap(4.0);
    draw_link(
        column,
        locale.pick("Configuración de wifi de Windows", "Windows Wi-Fi settings"),
        Action::Dock(DockCommand::OpenWifiSettings),
    );
}

fn draw_networks(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    match &reading.networks {
        NearbyNetworks::Searching => {
            draw_note(
                column,
                locale.pick("Buscando redes", "Looking for networks"),
            );
        }
        NearbyNetworks::NoneInRange => {
            draw_note(
                column,
                locale.pick("No hay redes al alcance", "No networks in range"),
            );
        }
        NearbyNetworks::Unavailable => {
            draw_note(
                column,
                locale.pick(
                    "Windows no ha podido buscar redes",
                    "Windows could not look for networks",
                ),
            );
        }
        NearbyNetworks::NeedsLocation => {
            if let Some(name) = &reading.wifi_name {
                let connected = locale.pick("Conectado", "Connected");
                draw_tall_row(column, WIFI_BARS[3], name, connected, None);
            }
            draw_tall_row(
                column,
                LOCATION,
                locale.pick("Ver las redes cercanas", "See nearby networks"),
                locale.pick(
                    "Windows pide permiso de ubicación",
                    "Windows asks for location access",
                ),
                Some(Action::Dock(DockCommand::OpenLocationSettings)),
            );
        }
        NearbyNetworks::Found(networks) => {
            for network in networks.iter().take(MOST_NETWORKS) {
                draw_network_row(column, network, reading.join_of(&network.id()), locale);
            }
            draw_left_out(column, networks.len().saturating_sub(MOST_NETWORKS), locale);
        }
    }
}

fn draw_network_row(
    column: &mut Column<'_>,
    network: &WifiNetwork,
    join: Option<JoinState>,
    locale: Locale,
) {
    let id = network.id();
    let (action, does) = if network.connected {
        let leave = locale.pick("Desconectar", "Disconnect");
        (ConnectionsCommand::Leave(id), Some(leave))
    } else if join == Some(JoinState::Trying) {
        (ConnectionsCommand::Choose(id), None)
    } else {
        let choose = locale.pick("Conectar", "Connect");
        (ConnectionsCommand::Choose(id), Some(choose))
    };
    let action = if network.security == Security::Other && network.saved_as.is_none() {
        Action::Dock(DockCommand::OpenWifiNetworks)
    } else {
        Action::Connections(action)
    };
    let note = match join {
        _ if network.connected => network_note(network, locale),
        Some(JoinState::Trying) => locale.pick("Conectando", "Connecting"),
        Some(JoinState::Failed(problem)) => join_problem_text(problem, locale),
        None => network_note(network, locale),
    };
    draw_row_that_does(
        column,
        (signal_glyph(network.signal), &network.name, note),
        does,
        action,
    );
}

fn draw_bluetooth(column: &mut Column<'_>, reading: &ConnectionsReading, locale: Locale) {
    draw_view_header(column, RadioKind::Bluetooth, reading, locale);
    if reading.bluetooth_on != Some(true) {
        draw_note(
            column,
            locale.pick("El Bluetooth está apagado", "Bluetooth is off"),
        );
    } else if reading.devices.is_empty() {
        draw_note(
            column,
            locale.pick("No hay dispositivos emparejados", "No paired devices"),
        );
    } else {
        for device in reading.devices.iter().take(MOST_DEVICES) {
            draw_device(column, device, locale);
        }
        draw_left_out(
            column,
            reading.devices.len().saturating_sub(MOST_DEVICES),
            locale,
        );
    }
    column.gap(4.0);
    draw_link(
        column,
        locale.pick("Añadir un dispositivo", "Add a device"),
        Action::Connections(ConnectionsCommand::Show(ConnectionsView::NewDevices)),
    );
    draw_link(
        column,
        locale.pick(
            "Configuración de Bluetooth de Windows",
            "Windows Bluetooth settings",
        ),
        Action::Dock(DockCommand::OpenBluetoothSettings),
    );
}

fn draw_device(column: &mut Column<'_>, device: &PairedDevice, locale: Locale) {
    let state = match device.link {
        Some(Link::Changing { connect: true }) => locale.pick("Conectando", "Connecting"),
        Some(Link::Changing { connect: false }) => locale.pick("Desconectando", "Disconnecting"),
        Some(Link::Failed { connect: true }) => {
            locale.pick("No responde. ¿Está cerca?", "No answer. Is it nearby?")
        }
        Some(Link::Failed { connect: false }) => {
            locale.pick("No se ha podido desconectar", "Could not disconnect")
        }
        Some(Link::Available) | None if device.connected => locale.pick("Conectado", "Connected"),
        Some(Link::Available) | None => locale.pick("Sin conectar", "Not connected"),
    };
    let (action, does) = match device.link {
        Some(Link::Changing { connect }) => (link_action(device, connect), None),
        Some(Link::Available | Link::Failed { .. }) => (
            link_action(device, !device.connected),
            Some(if device.connected {
                locale.pick("Desconectar", "Disconnect")
            } else {
                locale.pick("Conectar", "Connect")
            }),
        ),
        None => (Action::Dock(DockCommand::OpenBluetoothSettings), None),
    };
    draw_row_that_does(
        column,
        (device_glyph(device.kind), &device.name, state),
        does,
        action,
    );
}

/// A row with what a click does written at its end.
fn draw_row_that_does(
    column: &mut Column<'_>,
    (glyph, name, note): (char, &str, &str),
    does: Option<&str>,
    action: Action,
) {
    let palette = column.palette;
    let top = column.y;
    let right = column.right;
    let does_style = style(12.0, Weight::Semibold, palette.link);
    let does = does.map(|does| (does, column.measure(does, does_style)));
    if let Some((_, size)) = does {
        column.right = right - size.width - GAP;
    }
    draw_tall_row(column, glyph, name, note, None);
    column.right = right;
    if let Some((does, size)) = does {
        let below = column.y;
        column.y = top + (TALL_ROW_HEIGHT - size.height) / 2.0;
        column.text_at(does, does_style, right - size.width, None);
        column.y = below;
    }
    column.hits.push(HitArea {
        area: row_area(column, top, TALL_ROW_HEIGHT),
        action,
    });
}

const fn link_action(device: &PairedDevice, connect: bool) -> Action {
    Action::Connections(ConnectionsCommand::Link {
        device: device.address,
        connect,
    })
}

fn draw_view_header(
    column: &mut Column<'_>,
    kind: RadioKind,
    reading: &ConnectionsReading,
    locale: Locale,
) {
    let name = radio_name(kind, locale);
    let top = draw_header(column, name, ConnectionsView::Main, locale);
    if let Some(on) = reading.radio(kind) {
        draw_switch(column, on, top, BUTTON_SIZE);
        let area = Area::new(
            column.right - SWITCH_WIDTH - ROW_INSET,
            top,
            SWITCH_WIDTH + 2.0 * ROW_INSET,
            BUTTON_SIZE,
        );
        column.labels.push(Label {
            area,
            text: name.to_owned(),
            checked: Some(on),
        });
        column.hits.push(HitArea {
            area,
            action: Action::Connections(ConnectionsCommand::Toggle(kind)),
        });
    }
    if let Some((_, problem)) = reading.problem.filter(|(failed, _)| *failed == kind) {
        draw_problem(column, problem_text(kind, problem, locale));
    }
}

/// Returns where its row starts.
pub(crate) fn draw_header(
    column: &mut Column<'_>,
    name: &str,
    before: ConnectionsView,
    locale: Locale,
) -> f32 {
    let palette = column.palette;
    let top = column.y - 6.0;
    let back = Area::new(column.left - ROW_INSET, top, BUTTON_SIZE, BUTTON_SIZE);
    glyph_in(column, BACK, back, palette.text());
    column.labels.push(Label {
        area: back,
        text: locale.pick("Volver", "Back").to_owned(),
        checked: None,
    });
    column.hits.push(HitArea {
        area: back,
        action: Action::Connections(ConnectionsCommand::GoBack(before)),
    });
    let title = style(16.0, Weight::Semibold, palette.text());
    column.y = top + (BUTTON_SIZE - column.measure(name, title).height) / 2.0;
    let left = back.left + back.width + 4.0;
    let room = column.right - SWITCH_WIDTH - GAP - left;
    column.text_at(name, title, left, Some(room));
    column.y = top + BUTTON_SIZE + 8.0;
    top
}

pub(crate) fn draw_problem(column: &mut Column<'_>, text: &str) {
    let color = column.palette.amber_text;
    column.line(text, style(12.0, Weight::Regular, color));
    column.gap(8.0);
}

const fn problem_text(kind: RadioKind, problem: RadioProblem, locale: Locale) -> &'static str {
    match (kind, problem) {
        (RadioKind::Wifi, RadioProblem::Denied) => locale.pick(
            "Windows no deja cambiar el wifi desde aquí",
            "Windows does not allow changing Wi-Fi here",
        ),
        (RadioKind::Wifi, RadioProblem::NoAdapter) => locale.pick(
            "No se encuentra el adaptador de wifi",
            "The Wi-Fi adapter was not found",
        ),
        (RadioKind::Wifi, RadioProblem::NoAnswer) => locale.pick(
            "El wifi no ha respondido. Prueba otra vez",
            "Wi-Fi did not respond. Try again",
        ),
        (RadioKind::Bluetooth, RadioProblem::Denied) => locale.pick(
            "Windows no deja cambiar el Bluetooth desde aquí",
            "Windows does not allow changing Bluetooth here",
        ),
        (RadioKind::Bluetooth, RadioProblem::NoAdapter) => locale.pick(
            "No se encuentra el adaptador de Bluetooth",
            "The Bluetooth adapter was not found",
        ),
        (RadioKind::Bluetooth, RadioProblem::NoAnswer) => locale.pick(
            "El Bluetooth no ha respondido. Prueba otra vez",
            "Bluetooth did not respond. Try again",
        ),
    }
}

pub(crate) fn draw_note(column: &mut Column<'_>, text: &str) {
    column.line(
        text,
        style(13.0, Weight::Regular, column.palette.secondary()),
    );
    column.gap(6.0);
}

fn draw_left_out(column: &mut Column<'_>, count: usize, locale: Locale) {
    if count > 0 {
        let text = match locale.language {
            Language::Spanish => format!("Y {count} más en Windows"),
            Language::English => format!("And {count} more in Windows"),
        };
        draw_note(column, &text);
    }
}

pub(crate) fn draw_tall_row(
    column: &mut Column<'_>,
    glyph: char,
    name: &str,
    note: &str,
    action: Option<Action>,
) {
    let palette = column.palette;
    let top = column.y;
    let icon = Area::new(column.left, top, GLYPH_SIZE, TALL_ROW_HEIGHT);
    glyph_in(column, glyph, icon, palette.text());
    let left = column.left + GLYPH_SIZE + GAP;
    draw_two_lines(
        column,
        (name, palette.label()),
        (note, palette.secondary()),
        Area::new(left, top, column.right - left, TALL_ROW_HEIGHT),
    );
    if let Some(action) = action {
        column.hits.push(HitArea {
            area: row_area(column, top, TALL_ROW_HEIGHT),
            action,
        });
    }
    column.y = top + TALL_ROW_HEIGHT;
}

fn draw_two_lines(
    column: &mut Column<'_>,
    (name, name_color): (&str, Color),
    (note, note_color): (&str, Color),
    area: Area,
) {
    let name_style = style(13.0, Weight::Semibold, name_color);
    let note_style = style(12.0, Weight::Regular, note_color);
    let name_height = column.measure(name, name_style).height;
    let note_height = column.measure(note, note_style).height;
    let room = Some(area.width.floor());
    column.y = area.top + (area.height - name_height - note_height) / 2.0;
    column.text_at(name, name_style, area.left, room);
    column.y += name_height;
    column.text_at(note, note_style, area.left, room);
}

const fn radio_name(kind: RadioKind, locale: Locale) -> &'static str {
    match kind {
        RadioKind::Wifi => locale.pick("Wifi", "Wi-Fi"),
        RadioKind::Bluetooth => "Bluetooth",
    }
}

const fn state_name(on: bool, locale: Locale) -> &'static str {
    if on {
        locale.pick("Encendido", "On")
    } else {
        locale.pick("Apagado", "Off")
    }
}

fn connected_count(devices: &[PairedDevice], locale: Locale) -> String {
    let count = devices.iter().filter(|device| device.connected).count();
    match (count, locale.language) {
        (0, _) => state_name(true, locale).to_owned(),
        (1, Language::Spanish) => "1 conectado".to_owned(),
        (_, Language::Spanish) => format!("{count} conectados"),
        (_, Language::English) => format!("{count} connected"),
    }
}

const fn network_note(network: &WifiNetwork, locale: Locale) -> &'static str {
    match (network.connected, network.secured) {
        (true, true) => locale.pick("Conectado, segura", "Connected, secured"),
        (true, false) => locale.pick("Conectado, abierta", "Connected, open"),
        (false, true) => locale.pick("Segura", "Secured"),
        (false, false) => locale.pick("Abierta", "Open"),
    }
}

const fn signal_glyph(signal: u8) -> char {
    match signal {
        0..=25 => WIFI_BARS[0],
        26..=50 => WIFI_BARS[1],
        51..=75 => WIFI_BARS[2],
        _ => WIFI_BARS[3],
    }
}

pub(crate) const fn device_glyph(kind: DeviceKind) -> char {
    match kind {
        DeviceKind::Headphones => '\u{E7F6}',
        DeviceKind::Headset => '\u{E95B}',
        DeviceKind::Speaker => '\u{E7F5}',
        DeviceKind::Mouse => '\u{E962}',
        DeviceKind::Keyboard => '\u{E92E}',
        DeviceKind::Gamepad => '\u{E7FC}',
        DeviceKind::Phone => '\u{E8EA}',
        DeviceKind::Other => BLUETOOTH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::Join;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::new_devices::PairingStep;
    use crate::new_devices::tests::new_device;
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::wifi::tests::network;
    use crate::wifi_events::JoinProblem;
    use refined_windows_core::accessibility::{Role, elements};
    use refined_windows_core::scene::Shape;

    fn device(name: &str, connected: bool) -> PairedDevice {
        PairedDevice {
            address: 1,
            name: name.to_owned(),
            kind: DeviceKind::Headphones,
            connected,
            link: Some(Link::Available),
        }
    }

    fn screen(name: &str) -> Screen {
        Screen {
            id: name.to_lowercase(),
            name: name.to_owned(),
            percent: 60,
        }
    }

    fn full() -> ConnectionsReading {
        ConnectionsReading {
            wifi_on: Some(true),
            bluetooth_on: Some(true),
            wired: true,
            wifi_name: Some("Home".to_owned()),
            networks: NearbyNetworks::Found(vec![network("Home", 90), network("Cafe", 30)]),
            devices: vec![device("Buds", true), device("Speaker", false)],
            screens: vec![screen("One"), screen("Two")],
            new_devices: vec![new_device("Bluetooth#1", "Pixel")],
            ..ConnectionsReading::default()
        }
    }

    fn panel(reading: &ConnectionsReading, view: ConnectionsView, locale: Locale) -> Scene {
        panel_with(reading, view, &ConnectionForm::default(), locale)
    }

    fn panel_with(
        reading: &ConnectionsReading,
        view: ConnectionsView,
        form: &ConnectionForm,
        locale: Locale,
    ) -> Scene {
        connections_panel(
            reading,
            view,
            form,
            &Palette::dark(),
            &FixedWidthText,
            locale,
        )
    }

    fn command(command: ConnectionsCommand) -> Action {
        Action::Connections(command)
    }

    #[test]
    fn a_password_is_only_shown_when_the_user_asks() {
        let mut form = ConnectionForm::for_network(network("Cafe", 50));
        form.set_text("12345678");
        let draw =
            |form: &ConnectionForm| panel_with(&full(), ConnectionsView::Network, form, SPANISH);
        let hidden = draw(&form);
        assert_eq!(hidden.typed, Some("\u{25CF}".repeat(8)));
        assert!(!format!("{hidden:?}").contains("12345678"));
        let is_password = |scene: &Scene| {
            elements(scene)
                .iter()
                .any(|element| element.role == Role::Field { is_password: true })
        };
        assert!(is_password(&hidden));
        form.shows_text = true;
        let shown = draw(&form);
        assert_eq!(shown.typed.as_deref(), Some("12345678"));
        assert!(!is_password(&shown));
    }

    #[test]
    fn an_open_network_asks_before_joining_and_needs_no_password() {
        let open = WifiNetwork {
            secured: false,
            security: Security::Open,
            ..network("Cafe", 50)
        };
        let form = ConnectionForm::for_network(open);
        let scene = panel_with(&full(), ConnectionsView::Network, &form, ENGLISH);
        assert_eq!(scene.typed, None);
        assert!(does(&scene, &command(ConnectionsCommand::Submit)));
        assert!(!does(&scene, &command(ConnectionsCommand::EditText)));
    }

    #[test]
    fn a_network_row_joins_leaves_or_says_why_it_could_not() {
        let mut reading = full();
        let cafe = network("Cafe", 30).id();
        let connected = WifiNetwork {
            connected: true,
            ..network("Home", 90)
        };
        reading.networks = NearbyNetworks::Found(vec![connected.clone(), network("Cafe", 30)]);
        reading.join = Some(Join {
            network: cafe.clone(),
            state: JoinState::Failed(JoinProblem::WrongPassword),
        });
        let scene = panel(&reading, ConnectionsView::Wifi, SPANISH);
        assert!(does(
            &scene,
            &command(ConnectionsCommand::Leave(connected.id()))
        ));
        assert!(does(&scene, &command(ConnectionsCommand::Choose(cafe))));
        assert!(texts(&scene).contains(&"Contraseña incorrecta"));
    }

    #[test]
    fn a_network_that_needs_an_account_opens_windows() {
        let office = WifiNetwork {
            security: Security::Other,
            ..network("Office", 80)
        };
        let reading = ConnectionsReading {
            networks: NearbyNetworks::Found(vec![office]),
            ..full()
        };
        let scene = panel(&reading, ConnectionsView::Wifi, SPANISH);
        assert!(does(&scene, &Action::Dock(DockCommand::OpenWifiNetworks)));
    }

    #[test]
    fn a_code_is_compared_before_pairing() {
        let mut reading = full();
        let pixel = new_device("Bluetooth#1", "Pixel");
        let scene = panel(&reading, ConnectionsView::NewDevices, SPANISH);
        assert!(does(
            &scene,
            &command(ConnectionsCommand::Pair(pixel.id.clone()))
        ));
        reading.pairing = Some((pixel, PairingStep::CompareCode("482913".to_owned())));
        let scene = panel(&reading, ConnectionsView::NewDevices, SPANISH);
        assert!(texts(&scene).contains(&"482913"));
        for accept in [true, false] {
            let answer = ConnectionsCommand::AnswerPairing { accept };
            assert!(does(&scene, &command(answer)));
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

    fn does(scene: &Scene, action: &Action) -> bool {
        scene.hits.iter().any(|hit| hit.action == *action)
    }

    #[test]
    fn the_first_view_has_both_radios_the_cable_and_a_slider_for_each_screen() {
        let scene = panel(&full(), ConnectionsView::Main, SPANISH);
        for text in [
            "Home",
            "1 conectado",
            "Ethernet",
            "Brillo, One",
            "Brillo, Two",
        ] {
            assert!(texts(&scene).contains(&text), "{text}");
        }
        assert_eq!(scene.sliders.len(), 2);
        for kind in [RadioKind::Wifi, RadioKind::Bluetooth] {
            assert!(does(
                &scene,
                &Action::Connections(ConnectionsCommand::Toggle(kind))
            ));
        }
    }

    #[test]
    fn a_pc_without_radios_or_brightness_only_keeps_the_way_to_windows() {
        let scene = panel(
            &ConnectionsReading::default(),
            ConnectionsView::Main,
            ENGLISH,
        );
        assert_eq!(scene.hits.len(), 1);
        assert!(does(&scene, &Action::Dock(DockCommand::OpenQuickSettings)));
    }

    #[test]
    fn a_radio_that_is_off_lists_nothing() {
        let off = ConnectionsReading {
            wifi_on: Some(false),
            bluetooth_on: Some(false),
            ..full()
        };
        let wifi = panel(&off, ConnectionsView::Wifi, SPANISH);
        assert!(texts(&wifi).contains(&"El wifi está apagado"));
        assert!(!texts(&wifi).contains(&"Cafe"));
        let bluetooth = panel(&off, ConnectionsView::Bluetooth, ENGLISH);
        assert!(texts(&bluetooth).contains(&"Bluetooth is off"));
        assert!(!texts(&bluetooth).contains(&"Buds"));
    }

    #[test]
    fn without_location_access_the_list_says_how_to_get_it() {
        let denied = ConnectionsReading {
            networks: NearbyNetworks::NeedsLocation,
            ..full()
        };
        let scene = panel(&denied, ConnectionsView::Wifi, SPANISH);
        assert!(texts(&scene).contains(&"Home"));
        assert!(does(
            &scene,
            &Action::Dock(DockCommand::OpenLocationSettings)
        ));
    }

    #[test]
    fn a_refused_switch_says_why_in_every_view() {
        for (kind, view) in [
            (RadioKind::Wifi, ConnectionsView::Main),
            (RadioKind::Wifi, ConnectionsView::Wifi),
            (RadioKind::Bluetooth, ConnectionsView::Bluetooth),
        ] {
            let refused = ConnectionsReading {
                problem: Some((kind, RadioProblem::Denied)),
                ..full()
            };
            let text = problem_text(kind, RadioProblem::Denied, SPANISH);
            assert!(texts(&panel(&refused, view, SPANISH)).contains(&text));
        }
    }

    #[test]
    fn no_networks_is_not_an_endless_search() {
        for (networks, text) in [
            (NearbyNetworks::Searching, "Buscando redes"),
            (NearbyNetworks::NoneInRange, "No hay redes al alcance"),
            (
                NearbyNetworks::Unavailable,
                "Windows no ha podido buscar redes",
            ),
        ] {
            let reading = ConnectionsReading { networks, ..full() };
            let scene = panel(&reading, ConnectionsView::Wifi, SPANISH);
            assert!(texts(&scene).contains(&text), "{text}");
        }
    }

    #[test]
    fn headphones_connect_with_a_click_and_other_devices_open_windows() {
        let clicks = |link, connected| {
            let reading = ConnectionsReading {
                devices: vec![PairedDevice {
                    link,
                    ..device("Buds", connected)
                }],
                ..full()
            };
            panel(&reading, ConnectionsView::Bluetooth, SPANISH)
        };
        let link = |connect| Action::Connections(ConnectionsCommand::Link { device: 1, connect });
        assert!(does(&clicks(Some(Link::Available), false), &link(true)));
        assert!(does(&clicks(Some(Link::Available), true), &link(false)));
        let failed = clicks(Some(Link::Failed { connect: true }), false);
        assert!(does(&failed, &link(true)));
        let changing = clicks(Some(Link::Changing { connect: true }), false);
        assert!(texts(&changing).contains(&"Conectando"));
        assert!(does(&changing, &link(true)));
        assert!(!texts(&changing).contains(&"Conectar"));
        let settings = Action::Dock(DockCommand::OpenBluetoothSettings);
        let opening = |scene: &Scene| {
            scene
                .hits
                .iter()
                .filter(|hit| hit.action == settings)
                .count()
        };
        assert_eq!(opening(&clicks(None, true)), 2);
        let adding = ConnectionsCommand::Show(ConnectionsView::NewDevices);
        assert!(does(&clicks(None, true), &command(adding)));
    }

    #[test]
    fn long_lists_say_how_many_are_left_out() {
        let crowded = ConnectionsReading {
            networks: NearbyNetworks::Found(
                (0..9)
                    .map(|index| network(&format!("Net{index}"), 50))
                    .collect(),
            ),
            ..full()
        };
        let scene = panel(&crowded, ConnectionsView::Wifi, ENGLISH);
        assert!(texts(&scene).contains(&"And 2 more in Windows"));
    }

    #[test]
    fn every_control_has_a_spoken_name_in_every_view() {
        for view in [
            ConnectionsView::Main,
            ConnectionsView::Wifi,
            ConnectionsView::Network,
            ConnectionsView::Bluetooth,
            ConnectionsView::NewDevices,
        ] {
            for locale in [SPANISH, ENGLISH] {
                let form = ConnectionForm::for_network(network("Cafe", 50));
                let scene = panel_with(&full(), view, &form, locale);
                let controls = elements(&scene)
                    .into_iter()
                    .filter(|element| element.role != Role::Text);
                for element in controls {
                    assert!(
                        element
                            .name
                            .chars()
                            .any(|letter| letter.is_ascii_alphabetic()),
                        "{view:?}: {:?}",
                        element.name
                    );
                }
            }
        }
    }

    #[test]
    fn signal_bars_follow_the_strength() {
        assert_eq!(signal_glyph(10), WIFI_BARS[0]);
        assert_eq!(signal_glyph(50), WIFI_BARS[1]);
        assert_eq!(signal_glyph(75), WIFI_BARS[2]);
        assert_eq!(signal_glyph(99), WIFI_BARS[3]);
    }
}
