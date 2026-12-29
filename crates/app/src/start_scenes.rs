use std::cell::RefCell;
use std::path::{Path, PathBuf};

use refined_windows_core::grid_drag::{Cell, TileGrid};
use refined_windows_core::scene::{
    Action, Area, HitArea, Point, Scene, Shape, TextMetrics, TextStyle, Weight,
};
use refined_windows_core::scroll::ListName;
use refined_windows_core::start::{PowerCommand, StartCommand, StartMenu};
use refined_windows_core::text_field::TextField;
use refined_windows_core::time::Timestamp;

use crate::app_search::letter_of;
use crate::card_scenes::wrapped;
use crate::format;
use crate::installed_apps::InstalledApp;
use crate::language::Locale;
use crate::local_time::{LocalDateTime, to_local};
use crate::panel_rows::{BUTTON_SIZE, ROW_INSET, draw_link, glyph_in, row_area};
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::start_loader::IconKey;
use crate::start_menu::{StartMenuState, StartView};
use crate::text_box::{draw_text_line, named_hit};
use crate::theme::{Palette, icon_style, style};

const PANEL_WIDTH: f32 = 660.0;
const PANEL_HEIGHT: f32 = 610.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;

const FIELD_HEIGHT: f32 = 42.0;
const FIELD_ALPHA: u8 = 28;
const FIELD_INSET: f32 = 16.0;
const FIELD_GLYPH: f32 = 15.0;
const FIELD_GAP: f32 = 6.0;

const SECTION_TOP: f32 = 14.0;
const SECTION_HEIGHT: f32 = 28.0;
const SECTION_BOTTOM: f32 = 6.0;
const PINS_PER_ROW: usize = 7;
const PIN_HEIGHT: f32 = 92.0;
const PIN_ICON: f32 = 34.0;
const PIN_TOP: f32 = 10.0;
const PIN_NAME_GAP: f32 = 7.0;
const PIN_INSET: f32 = 4.0;
const PIN_LINES: usize = 2;
const ITEM_HEIGHT: f32 = 46.0;
const ITEM_ICON: f32 = 28.0;
const ITEM_GAP: f32 = 12.0;
const APP_ROW_HEIGHT: f32 = 42.0;
const LETTER_HEIGHT: f32 = 28.0;
const COLUMNS_GAP: f32 = 26.0;
const LIST_BOTTOM: f32 = 10.0;

const FOOTER_HEIGHT: f32 = 50.0;
const PERSON_RADIUS: f32 = 15.0;
const PERSON_GLYPH: f32 = 14.0;

const MENU_WIDTH: f32 = 220.0;
const MENU_PADDING: f32 = 5.0;
const MENU_ROW: f32 = 33.0;
const MENU_RADIUS: f32 = 12.0;
const MENU_TEXT_INSET: f32 = 10.0;
const MENU_GLYPH: f32 = 16.0;
const MENU_EDGE: f32 = 12.0;
const MENU_SHIFT: f32 = 44.0;
const MENU_BORDER_ALPHA: u8 = 46;

const SEARCH: char = '\u{E721}';
const PERSON: char = '\u{E77B}';
const SETTINGS: char = '\u{E713}';
const POWER: char = '\u{E7E8}';
const LOCK: char = '\u{E72E}';
const SIGN_OUT: char = '\u{F3B1}';
const SLEEP: char = '\u{E708}';
const RESTART: char = '\u{E777}';

pub(crate) struct StartPanel<'a> {
    pub(crate) state: &'a StartMenuState,
    pub(crate) pins: &'a [String],
    pub(crate) show_recent: bool,
    /// Whether the app whose menu is open is in the bar already.
    pub(crate) is_in_taskbar: bool,
    pub(crate) user: &'a str,
    pub(crate) today: LocalDateTime,
    pub(crate) room: f32,
    pub(crate) locale: Locale,
}

impl StartPanel<'_> {
    fn shows_pins(&self) -> bool {
        self.state.field.is_blank()
            && self.state.view == StartView::Pinned
            && self.state.menu.is_none()
    }
}

pub(crate) struct DrawnStart {
    pub(crate) scene: Scene,
    pub(crate) list: ListLayout,
    /// The icons in sight that are not known yet.
    pub(crate) missing_icons: Vec<IconKey>,
}

pub(crate) fn start_panel(
    panel: &StartPanel<'_>,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> DrawnStart {
    let height = PANEL_HEIGHT.min(panel.room).floor();
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    draw_search_field(
        &mut column,
        &panel.state.field,
        panel
            .locale
            .pick("Buscar apps y archivos", "Search apps and files"),
        Action::Start(StartCommand::EditSearch),
    );
    column.gap(FIELD_GAP);
    let view = ListView {
        name: ListName::Start,
        top: column.y,
        tallest: (height - FOOTER_HEIGHT - column.y).max(0.0),
        scrolled: panel.state.list.scrolled,
    };
    let body = Body {
        panel,
        missing_icons: RefCell::default(),
    };
    let first_spot = column.hits.len();
    let list = draw_list(&mut column, view, |rows| body.draw(rows));
    let grid = panel
        .shows_pins()
        .then(|| pins_grid(&column.hits[first_spot..], &list, view.top));
    column.y = height - FOOTER_HEIGHT;
    draw_footer(&mut column, panel);
    column.y = height;
    let covered = panel
        .state
        .menu
        .as_ref()
        .map_or_else(Vec::new, |menu| draw_menu(&mut column, panel, menu, height));
    let mut scene = column.into_scene(PANEL_WIDTH, 0.0);
    scene.list = list.scroll;
    scene.grid = grid;
    scene.covered = covered;
    scene.typed = Some(panel.state.field.text().to_owned());
    DrawnStart {
        scene,
        list,
        missing_icons: body.missing_icons.into_inner(),
    }
}

/// The hit areas are cut where the list ends, and the places are not.
fn pins_grid(hits: &[HitArea], list: &ListLayout, top: f32) -> TileGrid {
    let cells = hits
        .iter()
        .zip(&list.places)
        .filter_map(|(hit, place)| {
            let Action::Start(StartCommand::OpenApp(id)) = &hit.action else {
                return None;
            };
            Some(Cell {
                id: id.clone(),
                area: Area::new(
                    hit.area.left,
                    top + place.top - list.scrolled,
                    hit.area.width,
                    place.height,
                ),
            })
        })
        .collect();
    TileGrid {
        view: Area::new(0.0, top, PANEL_WIDTH, list.in_view),
        cells,
    }
}

/// The field of a panel that searches what it has. Its hint is its name too.
pub(crate) fn draw_search_field(
    column: &mut Column<'_>,
    field: &TextField,
    hint: &str,
    edit: Action,
) {
    let palette = column.palette;
    let area = Area::new(column.left, column.y, column.width(), FIELD_HEIGHT);
    column.fill(area, FIELD_HEIGHT / 2.0, palette.ink(FIELD_ALPHA));
    let glyph = icon_style(FIELD_GLYPH, palette.secondary());
    let glyph_size = column.measure(&SEARCH.to_string(), glyph);
    let glyph_top = area.top + (FIELD_HEIGHT - glyph_size.height) / 2.0;
    column.y = glyph_top;
    column.text_at(&SEARCH.to_string(), glyph, area.left + FIELD_INSET, None);

    let line = Area::new(
        area.left + FIELD_INSET + glyph_size.width + ITEM_GAP,
        area.top,
        area.width - FIELD_INSET * 2.0 - glyph_size.width - ITEM_GAP,
        area.height,
    );
    draw_text_line(column, field, hint, line);
    named_hit(column, area, hint.to_owned(), edit);
    column.y = area.top + FIELD_HEIGHT;
}

struct Body<'a> {
    panel: &'a StartPanel<'a>,
    missing_icons: RefCell<Vec<IconKey>>,
}

impl Body<'_> {
    fn draw(&self, rows: &mut Rows<'_>) {
        if !self.panel.state.field.is_blank() {
            self.draw_results(rows);
        } else if self.panel.state.view == StartView::AllApps {
            self.draw_all_apps(rows);
        } else {
            self.draw_pinned(rows);
            if self.panel.show_recent && !self.panel.state.recent.is_empty() {
                self.draw_recent(rows);
            }
        }
        rows.column.gap(LIST_BOTTOM);
    }

    fn draw_pinned(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        draw_section(
            rows,
            locale.pick("Anclado", "Pinned"),
            Some((
                locale.pick("Todas las apps", "All apps"),
                Action::Start(StartCommand::ShowAllApps),
            )),
        );
        let state = self.panel.state;
        let pinned: Vec<&InstalledApp> = self
            .panel
            .pins
            .iter()
            .filter_map(|id| state.app(id))
            .collect();
        if pinned.is_empty() && !state.apps.is_empty() {
            draw_quiet(
                rows,
                locale.pick(
                    "No hay apps ancladas. Haz clic derecho en una app para anclarla.",
                    "No pinned apps. Right-click an app to pin it.",
                ),
            );
        }
        for row in pinned.chunks(PINS_PER_ROW) {
            self.draw_pin_row(rows, row);
        }
    }

    fn draw_pin_row(&self, rows: &mut Rows<'_>, row: &[&InstalledApp]) {
        let top = rows.column.y;
        let mut left = rows.column.left;
        let width = rows.column.width() / f32::from(u8::try_from(PINS_PER_ROW).unwrap_or(1));
        for app in row {
            let area = Area::new(left, top, width, PIN_HEIGHT);
            if rows.sees(top, PIN_HEIGHT) {
                let icon = Area::new(
                    left + (width - PIN_ICON) / 2.0,
                    top + PIN_TOP,
                    PIN_ICON,
                    PIN_ICON,
                );
                self.draw_icon(rows, IconKey::App(app.id.clone()), icon);
                rows.column.y = icon.top + PIN_ICON + PIN_NAME_GAP;
                draw_centered(rows, &app.name, left + PIN_INSET, width - PIN_INSET * 2.0);
            }
            rows.spots.push(app_spot(app, area));
            left += width;
        }
        rows.column.y = top + PIN_HEIGHT;
    }

    fn draw_recent(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        draw_section(rows, locale.pick("Recientes", "Recent"), None);
        let width = (rows.column.width() - COLUMNS_GAP) / 2.0;
        let files: Vec<(&Path, &str, String)> = self
            .panel
            .state
            .recent
            .iter()
            .filter_map(|file| Some((file.path.as_path(), self.moment(file.opened)?)))
            .filter_map(|(path, opened)| Some((path, name_of(path)?, opened)))
            .collect();
        for pair in files.chunks(2) {
            let top = rows.column.y;
            let mut left = rows.column.left;
            for (path, name, opened) in pair {
                rows.column.y = top;
                self.draw_file(rows, path, name, opened, left, width);
                left += width + COLUMNS_GAP;
            }
        }
    }

    fn moment(&self, at: Timestamp) -> Option<String> {
        Some(format::moment(
            self.panel.today,
            to_local(at)?,
            self.panel.locale,
        ))
    }

    fn draw_all_apps(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        draw_section(
            rows,
            locale.pick("Todas las apps", "All apps"),
            Some((
                locale.pick("Volver", "Back"),
                Action::Start(StartCommand::ShowPinned),
            )),
        );
        let mut last = None;
        for app in &self.panel.state.apps {
            let letter = letter_of(&app.name);
            if last.replace(letter) != Some(letter) {
                draw_letter(rows, letter);
            }
            self.draw_app(rows, app, None, APP_ROW_HEIGHT);
        }
    }

    fn draw_results(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        let state = self.panel.state;
        draw_section(rows, locale.pick("Resultados", "Results"), None);
        let apps = state.found_apps();
        let files = state.found_files();
        if apps.is_empty() && files.is_empty() && !state.waits_for_files() {
            draw_quiet(
                rows,
                locale.pick(
                    "No hay apps ni archivos con ese nombre.",
                    "No apps or files with that name.",
                ),
            );
        }
        for app in apps {
            self.draw_app(rows, app, Some("App"), ITEM_HEIGHT);
        }
        let (left, width) = (rows.column.left, rows.column.width());
        for file in files {
            if let Some(name) = name_of(file) {
                let folder = folder_text(file, locale);
                self.draw_file(rows, file, name, &folder, left, width);
            }
        }
        rows.column.gap(SECTION_BOTTOM);
        let text = locale.pick("Abrir la búsqueda de Windows", "Open Windows search");
        draw_link(
            &mut rows.column,
            text,
            Action::Start(StartCommand::OpenWindowsSearch),
        );
        if let Some(hit) = rows.column.hits.pop() {
            rows.spots.push(Spot {
                area: hit.area,
                name: text.to_owned(),
                action: hit.action,
            });
        }
    }

    fn draw_app(&self, rows: &mut Rows<'_>, app: &InstalledApp, kind: Option<&str>, height: f32) {
        let top = rows.column.y;
        let item = Item {
            icon: IconKey::App(app.id.clone()),
            name: &app.name,
            detail: kind,
            left: rows.column.left,
            width: rows.column.width(),
            height,
        };
        self.draw_item(rows, &item);
        let area = row_area(&rows.column, top, height);
        rows.spots.push(app_spot(app, area));
    }

    fn draw_file(
        &self,
        rows: &mut Rows<'_>,
        path: &Path,
        name: &str,
        detail: &str,
        left: f32,
        width: f32,
    ) {
        let top = rows.column.y;
        let item = Item {
            icon: IconKey::File(PathBuf::from(path)),
            name,
            detail: Some(detail),
            left,
            width,
            height: ITEM_HEIGHT,
        };
        self.draw_item(rows, &item);
        rows.spots.push(Spot {
            area: Area::new(left - ROW_INSET, top, width + ROW_INSET * 2.0, ITEM_HEIGHT),
            name: format!("{name}, {detail}"),
            action: Action::Start(StartCommand::OpenFile(path.to_string_lossy().into_owned())),
        });
    }

    fn draw_item(&self, rows: &mut Rows<'_>, item: &Item<'_>) {
        let top = rows.column.y;
        if rows.sees(top, item.height) {
            let icon = Area::new(
                item.left,
                top + (item.height - ITEM_ICON) / 2.0,
                ITEM_ICON,
                ITEM_ICON,
            );
            self.draw_icon(rows, item.icon.clone(), icon);
            let left = item.left + ITEM_ICON + ITEM_GAP;
            let room = Some(item.width - ITEM_ICON - ITEM_GAP);
            let column = &mut rows.column;
            let name = style(13.0, Weight::Regular, column.palette.text());
            let quiet = style(12.0, Weight::Regular, column.palette.secondary());
            let name_height = column.measure(item.name, name).height;
            let detail_height = item
                .detail
                .map_or(0.0, |detail| column.measure(detail, quiet).height);
            column.y = top + (item.height - name_height - detail_height) / 2.0;
            column.text_at(item.name, name, left, room);
            if let Some(detail) = item.detail {
                column.gap(name_height);
                column.text_at(detail, quiet, left, room);
            }
        }
        rows.column.y = top + item.height;
    }

    fn draw_icon(&self, rows: &mut Rows<'_>, key: IconKey, area: Area) {
        if let Some(artwork) = self.panel.state.icons.get(&key) {
            rows.column.shapes.push(Shape::Image {
                area,
                radius: 0.0,
                artwork,
            });
            return;
        }
        let mut missing = self.missing_icons.borrow_mut();
        if !missing.contains(&key) {
            missing.push(key);
        }
    }
}

struct Item<'a> {
    icon: IconKey,
    name: &'a str,
    detail: Option<&'a str>,
    left: f32,
    width: f32,
    height: f32,
}

fn app_spot(app: &InstalledApp, area: Area) -> Spot {
    Spot {
        area,
        name: app.name.clone(),
        action: Action::Start(StartCommand::OpenApp(app.id.clone())),
    }
}

fn name_of(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

fn folder_text(path: &Path, locale: Locale) -> String {
    let folder = path.parent().and_then(name_of);
    folder.map_or_else(
        || locale.pick("Archivo", "File").to_owned(),
        |folder| format!("{} {folder}", locale.pick("En", "In")),
    )
}

fn draw_section(rows: &mut Rows<'_>, title: &str, link: Option<(&str, Action)>) {
    rows.column.gap(SECTION_TOP);
    let top = rows.column.y;
    let title_style = style(14.0, Weight::Semibold, rows.column.palette.text());
    text_in_section(&mut rows.column, title, title_style, None);
    if let Some((text, action)) = link {
        let link_style = style(12.0, Weight::Regular, rows.column.palette.link);
        let width = rows.column.measure(text, link_style).width;
        let left = rows.column.right - width;
        rows.column.y = top;
        text_in_section(&mut rows.column, text, link_style, Some(left));
        rows.spots.push(Spot {
            area: Area::new(
                left - ROW_INSET,
                top,
                width + ROW_INSET * 2.0,
                SECTION_HEIGHT,
            ),
            name: text.to_owned(),
            action,
        });
    }
    rows.column.y = top + SECTION_HEIGHT + SECTION_BOTTOM;
}

fn text_in_section(column: &mut Column<'_>, text: &str, style: TextStyle, left: Option<f32>) {
    column.y += (SECTION_HEIGHT - column.measure(text, style).height) / 2.0;
    column.text_at(text, style, left.unwrap_or(column.left), None);
}

fn draw_letter(rows: &mut Rows<'_>, letter: char) {
    rows.unless_hidden(|rows| {
        let text = letter.to_string();
        let letter = style(12.0, Weight::Semibold, rows.column.palette.link);
        let top = rows.column.y;
        rows.column.y = top + LETTER_HEIGHT - rows.column.measure(&text, letter).height - 2.0;
        rows.column.text_at(&text, letter, rows.column.left, None);
        rows.column.y = top + LETTER_HEIGHT;
    });
}

fn draw_quiet(rows: &mut Rows<'_>, text: &str) {
    let quiet = style(13.0, Weight::Regular, rows.column.palette.secondary());
    rows.column.line(text, quiet);
    rows.column.gap(ITEM_GAP);
}

fn draw_centered(rows: &mut Rows<'_>, text: &str, left: f32, room: f32) {
    let column = &mut rows.column;
    let name = style(12.0, Weight::Regular, column.palette.text());
    let mut lines = wrapped(text, room, |text| column.measure(text, name).width);
    if lines.len() > PIN_LINES {
        let rest = lines.split_off(PIN_LINES - 1);
        lines.push(rest.join(" "));
    }
    for line in lines {
        let size = column.measure(&line, name);
        let width = size.width.min(room);
        column.text_at(&line, name, left + (room - width) / 2.0, Some(room.ceil()));
        column.gap(size.height);
    }
}

fn draw_footer(column: &mut Column<'_>, panel: &StartPanel<'_>) {
    let palette = column.palette;
    let locale = panel.locale;
    let edges = (column.left, column.right);
    (column.left, column.right) = (0.0, PANEL_WIDTH);
    column.divider();
    (column.left, column.right) = edges;
    let middle = column.y + (FOOTER_HEIGHT - 1.0) / 2.0;
    let person = Area::new(
        column.left,
        middle - PERSON_RADIUS,
        PERSON_RADIUS * 2.0,
        PERSON_RADIUS * 2.0,
    );
    column.fill(person, PERSON_RADIUS, palette.ink(FIELD_ALPHA));
    let glyph = icon_style(PERSON_GLYPH, palette.text());
    let size = column.measure(&PERSON.to_string(), glyph);
    column.y = middle - size.height / 2.0;
    column.text_at(
        &PERSON.to_string(),
        glyph,
        person.left + PERSON_RADIUS - size.width / 2.0,
        None,
    );
    let name = style(13.0, Weight::Regular, palette.text());
    column.y = middle - column.measure(panel.user, name).height / 2.0;
    let name_left = person.left + person.width + ROW_INSET;
    let buttons_left = column.right - BUTTON_SIZE * 2.0;
    column.text_at(
        panel.user,
        name,
        name_left,
        Some(buttons_left - name_left - ROW_INSET),
    );
    let buttons = [
        (
            SETTINGS,
            locale.pick("Configuración de Windows", "Windows settings"),
            StartCommand::OpenWindowsSettings,
        ),
        (
            POWER,
            locale.pick("Opciones de apagado", "Power"),
            StartCommand::ShowMenu(StartMenu::Power),
        ),
    ];
    let mut left = buttons_left + ROW_INSET;
    for (glyph, name, command) in buttons {
        let area = Area::new(left, middle - BUTTON_SIZE / 2.0, BUTTON_SIZE, BUTTON_SIZE);
        glyph_in(column, glyph, area, palette.text());
        named_hit(column, area, name.to_owned(), Action::Start(command));
        left += BUTTON_SIZE;
    }
}

struct MenuItem {
    text: &'static str,
    glyph: Option<char>,
    command: StartCommand,
}

fn menu_items(panel: &StartPanel<'_>, menu: &StartMenu) -> Vec<MenuItem> {
    match menu {
        StartMenu::App(id) => app_items(panel, id),
        StartMenu::Power => power_items(panel.locale),
    }
}

fn app_items(panel: &StartPanel<'_>, id: &str) -> Vec<MenuItem> {
    let locale = panel.locale;
    let has_folder = panel
        .state
        .app(id)
        .is_some_and(|app| app.executable.is_some());
    let is_pinned = panel.pins.iter().any(|pin| pin == id);
    let id = || id.to_owned();
    let pin = if is_pinned {
        (
            locale.pick("Desanclar del inicio", "Unpin from Start"),
            StartCommand::Unpin(id()),
        )
    } else {
        (
            locale.pick("Anclar al inicio", "Pin to Start"),
            StartCommand::Pin(id()),
        )
    };
    let items = [
        Some((locale.pick("Abrir", "Open"), StartCommand::OpenApp(id()))),
        Some(pin),
        (!panel.is_in_taskbar).then(|| {
            (
                locale.pick("Anclar a la barra", "Pin to the taskbar"),
                StartCommand::PinToTaskbar(id()),
            )
        }),
        has_folder.then(|| {
            (
                locale.pick("Abrir su carpeta", "Open its folder"),
                StartCommand::ShowInFolder(id()),
            )
        }),
        Some((
            locale.pick("Desinstalar en Windows", "Uninstall in Windows"),
            StartCommand::OpenInstalledApps,
        )),
    ];
    items
        .into_iter()
        .flatten()
        .map(|(text, command)| MenuItem {
            text,
            glyph: None,
            command,
        })
        .collect()
}

fn power_items(locale: Locale) -> Vec<MenuItem> {
    [
        (LOCK, locale.pick("Bloquear", "Lock"), PowerCommand::Lock),
        (
            SIGN_OUT,
            locale.pick("Cerrar sesión", "Sign out"),
            PowerCommand::SignOut,
        ),
        (
            SLEEP,
            locale.pick("Suspender", "Sleep"),
            PowerCommand::Sleep,
        ),
        (
            RESTART,
            locale.pick("Reiniciar", "Restart"),
            PowerCommand::Restart,
        ),
        (
            POWER,
            locale.pick("Apagar", "Shut down"),
            PowerCommand::ShutDown,
        ),
    ]
    .into_iter()
    .map(|(glyph, text, command)| MenuItem {
        text,
        glyph: Some(glyph),
        command: StartCommand::Power(command),
    })
    .collect()
}

/// While a menu is open a click on the rest of the panel only closes it. Gives back what it covers.
fn draw_menu(
    column: &mut Column<'_>,
    panel: &StartPanel<'_>,
    menu: &StartMenu,
    height: f32,
) -> Vec<HitArea> {
    let items = menu_items(panel, menu);
    let tall =
        f32::from(u8::try_from(items.len()).unwrap_or(u8::MAX)) * MENU_ROW + MENU_PADDING * 2.0;
    let corner = menu_corner(column, panel.state.menu_at, menu, tall, height);
    let covered = std::mem::take(&mut column.hits);
    column.labels.clear();
    let palette = column.palette;
    let area = Area::new(corner.x, corner.y, MENU_WIDTH, tall);
    let border = Area::new(
        area.left - 1.0,
        area.top - 1.0,
        area.width + 2.0,
        area.height + 2.0,
    );
    column.fill(border, MENU_RADIUS + 1.0, palette.menu);
    column.fill(border, MENU_RADIUS + 1.0, palette.ink(MENU_BORDER_ALPHA));
    column.fill(area, MENU_RADIUS, palette.menu);
    let mut top = area.top + MENU_PADDING;
    let text_style = style(13.0, Weight::Regular, palette.text());
    for item in items {
        let row = Area::new(
            area.left + MENU_PADDING,
            top,
            area.width - MENU_PADDING * 2.0,
            MENU_ROW,
        );
        let mut left = row.left + MENU_TEXT_INSET;
        if let Some(glyph) = item.glyph {
            let place = Area::new(left, top, MENU_GLYPH, MENU_ROW);
            glyph_in(column, glyph, place, palette.text());
            left += MENU_GLYPH + MENU_TEXT_INSET;
        }
        column.y = top + (MENU_ROW - column.measure(item.text, text_style).height) / 2.0;
        column.text_at(item.text, text_style, left, None);
        named_hit(
            column,
            row,
            item.text.to_owned(),
            Action::Start(item.command),
        );
        top += MENU_ROW;
    }
    named_hit(
        column,
        Area::new(0.0, 0.0, PANEL_WIDTH, height),
        panel
            .locale
            .pick("Cerrar el menú", "Close the menu")
            .to_owned(),
        Action::Start(StartCommand::CloseMenu),
    );
    column.y = height;
    covered
}

fn menu_corner(
    column: &Column<'_>,
    at: Option<(i32, i32)>,
    menu: &StartMenu,
    tall: f32,
    height: f32,
) -> Point {
    let opener = match menu {
        StartMenu::Power => None,
        StartMenu::App(id) => column
            .hits
            .iter()
            .find(|hit| hit.action == Action::Start(StartCommand::OpenApp(id.clone()))),
    };
    let rightmost = PANEL_WIDTH - MENU_WIDTH - MENU_EDGE;
    let lowest = (height - tall - MENU_EDGE).max(MENU_EDGE);
    if let Some((x, y)) = at {
        let dips = |place: i32| f32::from(i16::try_from(place).unwrap_or_default());
        return Point {
            x: dips(x).min(rightmost),
            y: dips(y).clamp(MENU_EDGE, lowest),
        };
    }
    opener.map_or(
        Point {
            x: rightmost,
            y: height - FOOTER_HEIGHT - tall - 2.0,
        },
        |opener| Point {
            x: (opener.area.left + MENU_SHIFT).min(rightmost),
            y: (opener.area.top + opener.area.height / 2.0).clamp(MENU_EDGE, lowest),
        },
    )
}

#[cfg(test)]
mod tests {
    use refined_windows_core::accessibility::elements;
    use refined_windows_core::scroll::ScrollMove;
    use refined_windows_core::text_field::TextEdit;

    use super::*;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::recent_files::RecentFile;
    use crate::start_menu::tests::with_apps;

    const NAMES: [&str; 12] = [
        "7-Zip", "Calendar", "Camera", "Editor", "Files", "Mail", "Maps", "Music", "Notes",
        "Paint", "Photos", "Terminal",
    ];

    fn drawn(state: &StartMenuState, room: f32, locale: Locale) -> DrawnStart {
        let pins = ["id.Mail", "id.Gone", "id.Paint"].map(str::to_owned);
        start_panel(
            &StartPanel {
                state,
                pins: &pins,
                show_recent: true,
                is_in_taskbar: false,
                user: "Someone",
                today: to_local(Timestamp::from_unix_seconds(1_800_000_000)).expect("a time"),
                room,
                locale,
            },
            &Palette::dark(),
            &FixedWidthText,
        )
    }

    fn names(state: &StartMenuState) -> Vec<String> {
        elements(&drawn(state, 900.0, ENGLISH).scene)
            .into_iter()
            .filter(|element| element.action.is_some())
            .map(|element| element.name)
            .collect()
    }

    #[test]
    fn only_the_pins_can_be_dragged_and_only_while_they_are_in_sight() {
        let scene = drawn(&with_recent(), 900.0, ENGLISH).scene;
        assert_eq!(scene.list, None);
        let grid = scene.grid.as_ref().expect("the pins");
        let ids: Vec<&str> = grid.cells.iter().map(|cell| cell.id.as_str()).collect();
        assert_eq!(ids, ["id.Mail", "id.Paint"]);
        assert_eq!(grid.in_view().count(), 2);
        assert_ne!(scene.grid_tiles(), []);
        for state in states().iter().skip(1) {
            assert_eq!(drawn(state, 900.0, ENGLISH).scene.grid, None);
        }
    }

    #[test]
    fn the_places_of_the_pins_follow_the_scroll_without_being_cut() {
        let mut state = with_recent();
        let before = drawn(&state, 260.0, ENGLISH);
        state.list = before.list;
        state.list.scrolled = 60.0;
        let after = drawn(&state, 260.0, ENGLISH).scene;
        let (before, after) = (before.scene.grid.expect("pins"), after.grid.expect("pins"));
        let (first, moved) = (before.cells[0].area, after.cells[0].area);
        assert!((first.top - moved.top - 60.0).abs() < 0.01);
        assert!((moved.height - PIN_HEIGHT).abs() < 0.01);
    }

    fn with_recent() -> StartMenuState {
        let mut state = with_apps(&NAMES);
        state.recent = vec![RecentFile {
            path: PathBuf::from(r"C:\Notes\list.txt"),
            opened: Timestamp::from_unix_seconds(1_799_999_000),
        }];
        state
    }

    fn states() -> Vec<StartMenuState> {
        let mut all_apps = with_recent();
        all_apps.run(&StartCommand::ShowAllApps);
        let mut searching = with_recent();
        searching.typed(&TextEdit::Insert("ma".to_owned()));
        let mut nothing = with_recent();
        nothing.typed(&TextEdit::Insert("zzz".to_owned()));
        let mut power = with_recent();
        power.run(&StartCommand::ShowMenu(StartMenu::Power));
        let mut app = with_recent();
        app.run(&StartCommand::ShowMenu(StartMenu::App(
            "id.Mail".to_owned(),
        )));
        vec![with_recent(), all_apps, searching, nothing, power, app]
    }

    #[test]
    fn pinned_apps_that_are_installed_come_in_their_order() {
        let names = names(&with_recent());
        let place = |name: &str| names.iter().position(|other| other == name);
        assert!(place("Mail").expect("pinned") < place("Paint").expect("pinned"));
        assert_eq!(place("Editor"), None);
        assert!(names.iter().any(|name| name.starts_with("list.txt, ")));
    }

    #[test]
    fn every_button_has_a_name_in_both_languages() {
        for state in states() {
            for locale in [SPANISH, ENGLISH] {
                for element in elements(&drawn(&state, 900.0, locale).scene) {
                    assert!(!element.name.trim().is_empty(), "{element:?}");
                }
            }
        }
    }

    #[test]
    fn the_panel_keeps_its_size_and_fits_the_room() {
        for state in states() {
            for room in [900.0, 480.5] {
                let scene = drawn(&state, room, SPANISH).scene;
                assert_eq!(scene.size.height, PANEL_HEIGHT.min(room).floor());
                for hit in &scene.hits {
                    let bottom = hit.area.top + hit.area.height;
                    assert!(
                        hit.area.top >= 0.0 && bottom <= scene.size.height,
                        "{hit:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_open_menu_leaves_nothing_else_to_press() {
        let mut state = with_recent();
        state.run(&StartCommand::ShowMenu(StartMenu::App(
            "id.Mail".to_owned(),
        )));
        assert_eq!(
            names(&state)[1..],
            [
                "Open",
                "Unpin from Start",
                "Pin to the taskbar",
                "Open its folder",
                "Uninstall in Windows"
            ]
        );
        state.run(&StartCommand::ShowMenu(StartMenu::Power));
        let hits = drawn(&state, 900.0, ENGLISH).scene.hits;
        assert_eq!(hits.len(), 6);
        assert_eq!(
            hits.last().map(|hit| hit.action.clone()),
            Some(Action::Start(StartCommand::CloseMenu))
        );
    }

    #[test]
    fn the_rows_of_a_menu_light_up_over_its_background() {
        let mut state = with_recent();
        state.run(&StartCommand::ShowMenu(StartMenu::Power));
        let scene = drawn(&state, 900.0, ENGLISH).scene;
        for row in scene.hits.iter().filter(|hit| hit.action.lights_up()) {
            let behind = scene.highlight(row.area).below;
            assert!(matches!(
                behind.last(),
                Some(Shape::Box { fill, .. }) if *fill == Palette::dark().menu
            ));
        }
    }

    fn place_of(scene: &Scene, name: &str) -> Point {
        let label = scene.labels.iter().find(|label| label.text == name);
        let area = label.expect("something with that name").area;
        Point {
            x: area.left + 60.0,
            y: area.top + area.height / 2.0,
        }
    }

    #[test]
    fn a_right_click_on_another_app_brings_its_menu_to_the_pointer() {
        let mut state = with_recent();
        state.run(&StartCommand::ShowAllApps);
        let closed = drawn(&state, 900.0, ENGLISH).scene;
        let (seven, camera) = (place_of(&closed, "7-Zip"), place_of(&closed, "Camera"));
        for (at, id) in [(seven, "id.7-Zip"), (camera, "id.Camera")] {
            let scene = drawn(&state, 900.0, ENGLISH).scene;
            let Some(Action::Start(command)) = scene.right_click(at) else {
                panic!("a menu opens");
            };
            state.run(&command);
            assert_eq!(state.menu, Some(StartMenu::App(id.to_owned())));
            let first_row = drawn(&state, 900.0, ENGLISH).scene.hits[0].area;
            assert!((first_row.left - MENU_PADDING - at.x).abs() < 1.0);
            state.run(&StartCommand::ShowMenuAt(id.to_owned(), (600, 20)));
        }
    }

    #[test]
    fn around_a_menu_the_wheel_and_empty_places_only_close_it() {
        let mut state = with_apps(&NAMES);
        state.run(&StartCommand::ShowAllApps);
        state.run(&StartCommand::ShowMenu(StartMenu::Power));
        let scene = drawn(&state, 480.0, ENGLISH).scene;
        let close = Some(Action::Start(StartCommand::CloseMenu));
        let empty = Point { x: 330.0, y: 5.0 };
        assert_eq!(scene.right_click(empty), close);
        assert_eq!(scene.scroll(empty, -120), close);
        let row = scene.hits[0].area;
        let on_menu = Point {
            x: row.left + 5.0,
            y: row.top + 5.0,
        };
        assert_eq!(scene.right_click(on_menu), None);
        assert_eq!(scene.list_with_bar_at(Point { x: 655.0, y: 200.0 }), None);
    }

    #[test]
    fn scrolling_changes_nothing_but_the_list() {
        let mut state = with_apps(&NAMES);
        state.run(&StartCommand::ShowAllApps);
        let before = drawn(&state, 480.0, ENGLISH);
        state.list = before.list;
        state.list.scroll(ScrollMove::By(84));
        let after = drawn(&state, 480.0, ENGLISH).scene;
        assert!(before.scene.scrolls_to(&after));
        assert!(!after.scrolls_to(&after));
        assert_ne!(after.list_rows(), &[]);
        state.run(&StartCommand::ShowMenu(StartMenu::Power));
        assert!(!after.scrolls_to(&drawn(&state, 480.0, ENGLISH).scene));
    }

    #[test]
    fn only_the_icons_in_sight_are_asked_for() {
        let mut state = with_apps(&NAMES);
        state.run(&StartCommand::ShowAllApps);
        let missing = drawn(&state, 480.0, ENGLISH).missing_icons;
        assert!(missing.contains(&IconKey::App("id.7-Zip".to_owned())));
        assert!(!missing.contains(&IconKey::App("id.Terminal".to_owned())));
        assert_eq!(
            names(&state)
                .iter()
                .filter(|name| *name == "Terminal")
                .count(),
            1
        );
    }

    #[test]
    fn a_long_text_keeps_the_caret_in_the_field() {
        let mut state = with_apps(&NAMES);
        state.typed(&TextEdit::Insert("m".repeat(200)));
        let scene = drawn(&state, 900.0, ENGLISH).scene;
        let field = scene.hits.first().expect("the field").area;
        let Some(Shape::Clipped { area, shapes }) = scene
            .shapes
            .iter()
            .find(|shape| matches!(shape, Shape::Clipped { .. }))
        else {
            panic!("the text of the field is clipped");
        };
        let Some(Shape::Box { area: caret, .. }) = shapes.last() else {
            panic!("the caret comes last");
        };
        assert!(caret.left >= area.left && caret.left + caret.width <= area.left + area.width);
        assert!(area.left > field.left && area.width < field.width);
    }
}
