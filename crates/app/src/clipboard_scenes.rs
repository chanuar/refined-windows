use refined_windows_core::clipboard::{ClipboardCommand, PANEL_HEIGHT, TextKind, without_scheme};
use refined_windows_core::corners;
use refined_windows_core::media::Artwork;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
};
use refined_windows_core::scroll::ListName;
use refined_windows_core::time::Timestamp;

use crate::card_scenes::wrapped;
use crate::clipboard_history::{CopiedContent, CopiedItem, History};
use crate::clipboard_panel::ClipboardPanelState;
use crate::clock_scenes::{CLOSE_AREA, draw_cross};
use crate::item_menu::{Menu, MenuItem, MenuSpot, draw_menu};
use crate::language::Locale;
use crate::panel_rows::{GLYPH_SIZE, draw_link, glyph_in};
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::text_box::{draw_text_line, named_hit};
use crate::theme::{Palette, code_style, style};

const PANEL_WIDTH: f32 = 340.0;
const PADDING_X: f32 = 13.0;
const PADDING_TOP: f32 = 16.0;
const TOP_ROW: f32 = 42.0;
const TOP_BUTTON: f32 = 28.0;
const TOP_GAP: f32 = 8.0;
const ANSWER_INSET: f32 = 10.0;
const LIST_PADDING: f32 = 6.0;

/// It leaves the bar of the list out of the row.
const ROW_INSET: f32 = 6.0;
const ROW_HEIGHT: f32 = 38.0;
const ROW_PADDING: f32 = 7.0;
const ROW_RADIUS: f32 = corners::ROW;
const ROW_GAP: f32 = 10.0;
const SELECTED_ALPHA: u8 = 34;
const KIND_WIDTH: f32 = 22.0;
const SAMPLE_SIDE: f32 = 18.0;
const SAMPLE_RADIUS: f32 = 5.0;
const SAMPLE_BORDER_ALPHA: u8 = 46;
const PICTURE: Size = Size {
    width: 84.0,
    height: 48.0,
};
const PICTURE_RADIUS: f32 = 7.0;
const PICTURE_WAITING_ALPHA: u8 = 24;
const TEXT_LINES: usize = 2;
const NOTE_GAP: f32 = 10.0;

const SEARCH: char = '\u{E721}';
const BIN: char = '\u{E74D}';
const TEXT: char = '\u{E8E4}';
const LINK: char = '\u{E71B}';
const CODE: char = '\u{E943}';

pub(crate) struct ClipboardPanel<'a> {
    pub(crate) state: &'a ClipboardPanelState,
    /// The height there is where it opens.
    pub(crate) room: f32,
    pub(crate) locale: Locale,
}

pub(crate) fn clipboard_panel(
    panel: &ClipboardPanel<'_>,
    when: impl Fn(Timestamp) -> String,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> (Scene, ListLayout) {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, 0.0);
    if panel.state.history == Some(History::Off) {
        column.gap(PADDING_TOP);
        draw_turned_off(&mut column, panel.locale);
        return (
            column.into_scene(PANEL_WIDTH, PADDING_TOP - NOTE_GAP),
            ListLayout::default(),
        );
    }
    let asks = panel.state.asks_to_delete_all();
    if asks {
        draw_question(&mut column, panel.locale);
    } else {
        draw_search(&mut column, panel);
    }
    column.y = TOP_ROW;
    let edges = (column.left, column.right);
    (column.left, column.right) = (0.0, PANEL_WIDTH);
    column.divider();
    (column.left, column.right) = edges;

    let body = Body {
        panel,
        when: &when,
        text: style(13.0, Weight::Regular, palette.text()),
        code: code_style(12.0, palette.text()),
        quiet: style(11.5, Weight::Regular, palette.secondary()),
    };
    let has_items = !panel.state.items().is_empty();
    let is_reading = panel.state.history.is_none();
    let top = column.y;
    let expected = panel.state.last_height.filter(|_| is_reading);
    let tallest = expected.unwrap_or(PANEL_HEIGHT).min(panel.room).floor();
    let most = (tallest - top).max(0.0);
    let view = ListView {
        name: ListName::Clipboard,
        top,
        tallest: if has_items {
            most.min(body.height_of_all(&column))
        } else {
            most
        },
        scrolled: panel.state.list.scrolled,
    };
    let list = draw_list(&mut column, view, |rows| body.draw(rows));
    if has_items || is_reading {
        column.y = top + view.tallest;
    }
    let covered = draw_item_menu(&mut column, panel);
    let mut scene = column.into_scene(PANEL_WIDTH, 0.0);
    scene.list = list.scroll;
    scene.covered = covered;
    scene.typed = (!asks).then(|| panel.state.field.text().to_owned());
    (scene, list)
}

fn draw_search(column: &mut Column<'_>, panel: &ClipboardPanel<'_>) {
    let locale = panel.locale;
    let quiet = column.palette.secondary();
    let glyph = Area::new(column.left, 0.0, GLYPH_SIZE, TOP_ROW);
    glyph_in(column, SEARCH, glyph, quiet);
    let bin = Area::new(
        PANEL_WIDTH - TOP_GAP - TOP_BUTTON,
        (TOP_ROW - TOP_BUTTON) / 2.0,
        TOP_BUTTON,
        TOP_BUTTON,
    );
    let left = glyph.left + glyph.width + ROW_GAP;
    let line = Area::new(left, 0.0, bin.left - TOP_GAP - left, TOP_ROW);
    draw_text_line(
        column,
        &panel.state.field,
        locale.pick("Buscar", "Search"),
        line,
    );
    named_hit(
        column,
        Area::new(0.0, 0.0, bin.left, TOP_ROW),
        locale
            .pick("Buscar en lo copiado", "Search what you copied")
            .to_owned(),
        Action::Clipboard(ClipboardCommand::EditSearch),
    );
    if !panel.state.items().is_empty() {
        glyph_in(column, BIN, bin, quiet);
        named_hit(
            column,
            bin,
            locale.pick("Borrar todo", "Delete all").to_owned(),
            Action::Clipboard(ClipboardCommand::AskDeleteAll),
        );
    }
}

fn draw_question(column: &mut Column<'_>, locale: Locale) {
    let palette = column.palette;
    let mut right = PANEL_WIDTH - TOP_GAP;
    let answers = [
        (
            locale.pick("Borrar", "Delete"),
            palette.link,
            ClipboardCommand::DeleteAll,
        ),
        (
            locale.pick("Cancelar", "Cancel"),
            palette.text(),
            ClipboardCommand::KeepAll,
        ),
    ];
    for (text, color, command) in answers {
        let text_style = style(13.0, Weight::Regular, color);
        let size = column.measure(text, text_style);
        let width = size.width + ANSWER_INSET * 2.0;
        let area = Area::new(
            right - width,
            (TOP_ROW - TOP_BUTTON) / 2.0,
            width,
            TOP_BUTTON,
        );
        column.y = (TOP_ROW - size.height) / 2.0;
        column.text_at(text, text_style, area.left + ANSWER_INSET, None);
        named_hit(column, area, text.to_owned(), Action::Clipboard(command));
        right = area.left;
    }
    let question = locale.pick("¿Borrar todo?", "Delete all?");
    let text_style = style(13.0, Weight::Regular, palette.text());
    column.y = (TOP_ROW - column.measure(question, text_style).height) / 2.0;
    let room = right - column.left;
    column.text_at(question, text_style, column.left, Some(room));
}

struct Body<'a> {
    panel: &'a ClipboardPanel<'a>,
    when: &'a dyn Fn(Timestamp) -> String,
    text: TextStyle,
    code: TextStyle,
    quiet: TextStyle,
}

impl Body<'_> {
    fn draw(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        let found = self.panel.state.found();
        rows.column.gap(LIST_PADDING);
        for item in &found {
            self.draw_item(rows, item);
        }
        let note = match &self.panel.state.history {
            Some(History::Unreadable) => locale.pick(
                "No se ha podido leer el historial del portapapeles.",
                "The clipboard history could not be read.",
            ),
            Some(History::Items(items)) if items.is_empty() => locale.pick(
                "Aún no has copiado nada.",
                "You have not copied anything yet.",
            ),
            Some(History::Items(_)) if found.is_empty() => locale.pick(
                "No hay nada copiado con ese texto.",
                "You have copied nothing with that text.",
            ),
            _ => {
                rows.column.gap(LIST_PADDING);
                return;
            }
        };
        rows.column.gap(NOTE_GAP - LIST_PADDING);
        draw_note(&mut rows.column, note);
        rows.column.gap(NOTE_GAP);
    }

    /// The panel keeps its size while the user searches.
    fn height_of_all(&self, column: &Column<'_>) -> f32 {
        let items = self.panel.state.items().iter();
        items
            .map(|item| self.row_of(column, item).height)
            .sum::<f32>()
            + LIST_PADDING * 2.0
    }

    fn row_of<'i>(&self, column: &Column<'_>, item: &'i CopiedItem) -> Row<'i> {
        let when = (self.when)(item.at);
        let end = column.measure(&when, self.quiet).width.max(CLOSE_AREA);
        let (lead, lead_width) = match &item.content {
            CopiedContent::Text { kind, .. } => (Lead::Kind(*kind), KIND_WIDTH),
            CopiedContent::Picture(picture) => (Lead::Picture(picture.as_ref()), PICTURE.width),
        };
        let text_left = column.left + lead_width + ROW_GAP;
        let room = (column.right - end - ROW_GAP - text_left).max(0.0);
        let (lines, text_style) = self.text_of(column, item, room);
        let line_height = column.measure("A", text_style).height;
        let text_height = lines.iter().map(|_| line_height).sum::<f32>();
        let content = match lead {
            Lead::Kind(_) => text_height,
            Lead::Picture(_) => PICTURE.height,
        };
        Row {
            lead,
            lines,
            text_style,
            line_height,
            text_left,
            room,
            when,
            height: (content + ROW_PADDING * 2.0).max(ROW_HEIGHT),
        }
    }

    fn text_of(
        &self,
        column: &Column<'_>,
        item: &CopiedItem,
        room: f32,
    ) -> (Vec<String>, TextStyle) {
        let folded = |text: &str, text_style| {
            let width_of = |text: &str| column.measure(text, text_style).width;
            (first_lines(text, room, width_of), text_style)
        };
        match &item.content {
            CopiedContent::Text { kind, preview, .. } => match kind {
                TextKind::Link => {
                    let address = without_scheme(preview).unwrap_or(preview);
                    (vec![address.to_owned()], self.text)
                }
                TextKind::Code => folded(preview, self.code),
                TextKind::Plain | TextKind::Color(_) => folded(preview, self.text),
            },
            CopiedContent::Picture(_) => {
                let name = self.panel.locale.pick("Imagen", "Picture");
                (vec![name.to_owned()], self.text)
            }
        }
    }

    fn draw_item(&self, rows: &mut Rows<'_>, item: &CopiedItem) {
        let top = rows.column.y;
        let row = self.row_of(&rows.column, item);
        let name = format!("{}, {}", row.lines.join(" "), row.when);
        let area = Area::new(
            rows.column.left - ROW_INSET,
            top,
            rows.column.width() + ROW_INSET * 2.0,
            row.height,
        );
        let cross = Area::new(
            rows.column.right - CLOSE_AREA,
            top + (row.height - CLOSE_AREA) / 2.0,
            CLOSE_AREA,
            CLOSE_AREA,
        );
        if rows.sees(top, row.height) {
            let column = &mut rows.column;
            let end = self.end_of(column, &row, area, cross);
            column.shapes.push(end);
            draw_lead(column, &row.lead, area);
            let text_height = row.lines.iter().map(|_| row.line_height).sum::<f32>();
            column.y = top + (row.height - text_height) / 2.0;
            for line in &row.lines {
                column.text_at(line, row.text_style, row.text_left, Some(row.room));
                column.gap(row.line_height);
            }
        }
        rows.spots.push(Spot {
            area: cross,
            name: format!("{}: {name}", self.panel.locale.pick("Borrar", "Delete")),
            action: Action::Clipboard(ClipboardCommand::Delete(item.id.clone())),
        });
        rows.spots.push(Spot {
            area,
            name,
            action: paste(item, false),
        });
        rows.column.y = top + row.height;
    }

    /// The time gives its place to the cross in the row the user is on.
    fn end_of(&self, column: &mut Column<'_>, row: &Row<'_>, area: Area, cross: Area) -> Shape {
        let hovered = column.aside(|column| draw_cross(column, cross));
        let size = column.measure(&row.when, self.quiet);
        let still = column.aside(|column| {
            column.y = area.top + (area.height - size.height) / 2.0;
            column.text_at(&row.when, self.quiet, column.right - size.width, None);
        });
        let palette = column.palette;
        let selected = column.aside(|column| {
            if palette.has_faint_ink() {
                column.fill(area, ROW_RADIUS, palette.ink(SELECTED_ALPHA));
            }
        });
        Shape::Reacting {
            row: area,
            focused: selected.into_iter().chain(hovered.clone()).collect(),
            hovered,
            still,
        }
    }
}

struct Row<'a> {
    lead: Lead<'a>,
    lines: Vec<String>,
    text_style: TextStyle,
    line_height: f32,
    text_left: f32,
    room: f32,
    when: String,
    height: f32,
}

/// What a row starts with.
enum Lead<'a> {
    Kind(TextKind),
    Picture(Option<&'a Artwork>),
}

fn draw_lead(column: &mut Column<'_>, lead: &Lead<'_>, row: Area) {
    let place = |size: Size| {
        Area::new(
            column.left,
            row.top + (row.height - size.height) / 2.0,
            size.width,
            size.height,
        )
    };
    let quiet = column.palette.secondary();
    let glyph = |column: &mut Column<'_>, glyph: char| {
        let area = Area::new(column.left, row.top, KIND_WIDTH, row.height);
        glyph_in(column, glyph, area, quiet);
    };
    match lead {
        Lead::Kind(TextKind::Plain) => glyph(column, TEXT),
        Lead::Kind(TextKind::Link) => glyph(column, LINK),
        Lead::Kind(TextKind::Code) => glyph(column, CODE),
        Lead::Kind(TextKind::Color(color)) => {
            let sample = place(Size {
                width: SAMPLE_SIDE,
                height: SAMPLE_SIDE,
            });
            let left = sample.left + (KIND_WIDTH - SAMPLE_SIDE) / 2.0;
            draw_sample(column, Area { left, ..sample }, *color);
        }
        Lead::Picture(picture) => {
            let area = place(PICTURE);
            draw_picture(column, *picture, area);
        }
    }
}

/// The border keeps a color like the one of the panel in sight.
fn draw_sample(column: &mut Column<'_>, area: Area, color: Color) {
    let inside = Area::new(
        area.left + 1.0,
        area.top + 1.0,
        area.width - 2.0,
        area.height - 2.0,
    );
    column.fill(area, SAMPLE_RADIUS, column.palette.ink(SAMPLE_BORDER_ALPHA));
    column.fill(inside, SAMPLE_RADIUS - 1.0, color);
}

fn paste(item: &CopiedItem, plain: bool) -> Action {
    Action::Clipboard(ClipboardCommand::Paste {
        item: item.id.clone(),
        plain,
    })
}

/// The lines of the text itself, folded where they do not fit. The last one keeps what is left, so
/// it ends in an ellipsis.
fn first_lines(text: &str, room: f32, width_of: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let mut starts_line = true;
        for word in line.split_whitespace() {
            let is_last = lines.len() == TEXT_LINES;
            match lines.last_mut() {
                Some(line)
                    if is_last || !starts_line && width_of(&format!("{line} {word}")) <= room =>
                {
                    line.push(' ');
                    line.push_str(word);
                    if is_last && width_of(line) > room {
                        return lines;
                    }
                }
                _ => lines.push(word.to_owned()),
            }
            starts_line = false;
        }
    }
    lines
}

/// In the middle of its place, as large as it fits.
fn draw_picture(column: &mut Column<'_>, picture: Option<&Artwork>, place: Area) {
    let Some(picture) = picture else {
        let waiting = column.palette.ink(PICTURE_WAITING_ALPHA);
        column.fill(place, PICTURE_RADIUS, waiting);
        return;
    };
    let size = size_of(picture);
    let scale = (place.height / size.height)
        .min(place.width / size.width)
        .min(1.0);
    let (width, height) = (size.width * scale, size.height * scale);
    column.shapes.push(Shape::Image {
        area: Area::new(
            place.left + (place.width - width) / 2.0,
            place.top + (place.height - height) / 2.0,
            width,
            height,
        ),
        radius: PICTURE_RADIUS.min(width.min(height) / 2.0),
        artwork: picture.clone(),
    });
}

fn size_of(picture: &Artwork) -> Size {
    let side = |pixels: u32| f32::from(u16::try_from(pixels).unwrap_or(u16::MAX));
    Size {
        width: side(picture.width()),
        height: side(picture.height()),
    }
}

/// The panel grows when it is too short for the menu. Gives back what the menu covers.
fn draw_item_menu(column: &mut Column<'_>, panel: &ClipboardPanel<'_>) -> Vec<HitArea> {
    let Some((item, at)) = panel.state.menu() else {
        return Vec::new();
    };
    let locale = panel.locale;
    let opener = paste(item, false);
    let row = column.hits.iter().find(|hit| hit.action == opener);
    let spot = match (at, row) {
        (Some(at), _) => MenuSpot::Pointer(at),
        (None, Some(row)) => MenuSpot::Over(row.area),
        (None, None) => return Vec::new(),
    };
    let is_text = matches!(item.content, CopiedContent::Text { .. });
    let items = [
        Some((locale.pick("Pegar", "Paste"), opener)),
        is_text.then(|| {
            (
                locale.pick("Pegar sin formato", "Paste without format"),
                paste(item, true),
            )
        }),
        Some((
            locale.pick("Borrar", "Delete"),
            Action::Clipboard(ClipboardCommand::Delete(item.id.clone())),
        )),
    ];
    let menu = Menu {
        items: items
            .into_iter()
            .flatten()
            .map(|(text, action)| MenuItem {
                text,
                glyph: None,
                action,
            })
            .collect(),
        spot,
        close: Action::Clipboard(ClipboardCommand::CloseMenu),
    };
    let size = Size {
        width: PANEL_WIDTH,
        height: column.y.max(menu.height_around()),
    };
    draw_menu(column, menu, size, locale)
}

fn draw_note(column: &mut Column<'_>, note: &str) {
    let quiet = style(13.0, Weight::Regular, column.palette.secondary());
    let lines = wrapped(note, column.width(), |text| {
        column.measure(text, quiet).width
    });
    for line in lines {
        column.line(&line, quiet);
    }
}

fn draw_turned_off(column: &mut Column<'_>, locale: Locale) {
    let title = style(16.0, Weight::Semibold, column.palette.text());
    column.line(locale.pick("Portapapeles", "Clipboard"), title);
    column.gap(NOTE_GAP);
    draw_note(
        column,
        locale.pick(
            "El historial del portapapeles está desactivado en Windows.",
            "The clipboard history is turned off in Windows.",
        ),
    );
    column.gap(NOTE_GAP);
    draw_link(
        column,
        locale.pick("Abrir su configuración", "Open its settings"),
        Action::Clipboard(ClipboardCommand::OpenWindowsSettings),
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use refined_windows_core::accessibility::elements;
    use refined_windows_core::scene::Point;
    use refined_windows_core::text_field::TextEdit;

    use super::*;
    use crate::clipboard_panel::tests::{copied, state_with};
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;

    fn drawn(state: &ClipboardPanelState, room: f32, locale: Locale) -> (Scene, ListLayout) {
        clipboard_panel(
            &ClipboardPanel {
                state,
                room,
                locale,
            },
            |_| "10:05".to_owned(),
            &Palette::dark(),
            &FixedWidthText,
        )
    }

    fn names(state: &ClipboardPanelState, locale: Locale) -> Vec<String> {
        elements(&drawn(state, 900.0, locale).0)
            .into_iter()
            .filter(|element| element.action.is_some())
            .map(|element| element.name)
            .collect()
    }

    fn texts(shapes: &[Shape]) -> Vec<&str> {
        shapes
            .iter()
            .flat_map(|shape| match shape {
                Shape::Text { text, .. } => vec![text.as_str()],
                Shape::Clipped { shapes, .. } => texts(shapes),
                Shape::Reacting { still, .. } => texts(still),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn every_item_can_be_pasted_and_deleted_and_says_what_it_is() {
        let names = names(&copied(3), ENGLISH);
        for name in [
            "example.com/recetas/pan-de-centeno, 10:05",
            "Delete: example.com/recetas/pan-de-centeno, 10:05",
            "Picture, 10:05",
            "Delete: Picture, 10:05",
            "Delete all",
            "Search what you copied",
        ] {
            assert!(names.iter().any(|known| known == name), "{name}: {names:?}");
        }
    }

    #[test]
    fn a_long_list_scrolls_and_fits_in_the_room_there_is() {
        for room in [300.0, 540.0, 900.0] {
            let (scene, list) = drawn(&copied(25), room, SPANISH);
            assert!(scene.size.height <= room.min(PANEL_HEIGHT));
            assert!(scene.list.is_some());
            assert_eq!(list.places.len(), 50);
        }
        assert_eq!(drawn(&copied(2), 900.0, SPANISH).0.list, None);
    }

    #[test]
    fn the_panel_keeps_its_height_while_the_user_searches() {
        let mut state = copied(4);
        let height = drawn(&state, 900.0, SPANISH).0.size.height;
        for text in ["git", " nothing like it"] {
            state.typed(&TextEdit::Insert(text.to_owned()));
            let scene = drawn(&state, 900.0, SPANISH).0;
            assert!((scene.size.height - height).abs() < f32::EPSILON);
        }
        let scene = drawn(&state, 900.0, SPANISH).0;
        assert!(texts(&scene.shapes).contains(&"No hay nada copiado con ese texto."));
    }

    #[test]
    fn it_opens_as_large_as_a_full_list() {
        let reading = drawn(&state_with(None), 900.0, SPANISH).0;
        let full = drawn(&copied(25), 900.0, SPANISH).0;
        assert_eq!(reading.size, full.size);
    }

    #[test]
    fn it_opens_as_it_was_the_last_time() {
        for history in [
            copied(1),
            copied(3),
            state_with(Some(History::Items(Vec::new()))),
        ] {
            let read = drawn(&history, 900.0, SPANISH).0;
            let mut reading = state_with(None);
            reading.last_height = Some(read.size.height);
            let height = drawn(&reading, 900.0, SPANISH).0.size.height;
            assert!((height - read.size.height).abs() < 2.0, "{height}");
        }
    }

    #[test]
    fn without_items_it_says_why() {
        for (history, text) in [
            (History::Items(Vec::new()), "Aún no has copiado nada."),
            (
                History::Unreadable,
                "No se ha podido leer el historial del portapapeles.",
            ),
            (
                History::Off,
                "El historial del portapapeles está desactivado en Windows.",
            ),
        ] {
            let scene = drawn(&state_with(Some(history)), 900.0, SPANISH).0;
            assert!(texts(&scene.shapes).join(" ").contains(text));
        }
        let off = names(&state_with(Some(History::Off)), SPANISH);
        assert_eq!(off, ["Abrir su configuración"]);
    }

    #[test]
    fn a_text_takes_two_lines_at_most_and_keeps_its_own() {
        let width = |text: &str| f32::from(u8::try_from(text.chars().count()).unwrap_or(u8::MAX));
        let lines = |text| first_lines(text, 10.0, width);
        assert_eq!(lines("one\n\n  two"), ["one", "two"]);
        assert_eq!(lines("one two three"), ["one two", "three"]);
        assert_eq!(lines("one\ntwo three four five"), ["one", "two three four"]);
        assert_eq!(lines("a-very-long-word"), ["a-very-long-word"]);
    }

    #[test]
    fn a_picture_keeps_its_shape_and_stays_in_its_place() {
        let place = Area::new(13.0, 50.0, PICTURE.width, PICTURE.height);
        for (width, height) in [(360, 200), (360, 10), (20, 360), (16, 16)] {
            let pixels = vec![0; width * height * 4];
            let side = |side| u32::try_from(side).expect("small");
            let picture =
                Artwork::from_premultiplied_bgra(side(width), side(height), Arc::from(pixels))
                    .expect("a picture");
            let mut column = Column::new(&FixedWidthText, &Palette::dark(), 340.0, 13.0, 0.0);
            draw_picture(&mut column, Some(&picture), place);
            let Some(Shape::Image { area, .. }) = column.shapes.first() else {
                panic!("an image");
            };
            let full = size_of(&picture);
            assert!((area.width / area.height - full.width / full.height).abs() < 0.01);
            let rounding = 0.001;
            assert!(area.height <= place.height + rounding && area.width <= place.width + rounding);
            assert!(area.left >= place.left - rounding && area.top >= place.top - rounding);
        }
    }

    fn rows_of(scene: &Scene) -> Vec<&Shape> {
        let Some(Shape::Clipped { shapes, .. }) = scene.shapes.last() else {
            panic!("the list comes last");
        };
        let is_row = |shape: &&Shape| matches!(shape, Shape::Reacting { .. });
        shapes.iter().filter(is_row).collect()
    }

    #[test]
    fn the_cross_is_only_drawn_in_the_row_the_user_is_on() {
        let scene = drawn(&copied(3), 900.0, SPANISH).0;
        let rows = rows_of(&scene);
        assert_eq!(rows.len(), 3);
        for row in rows {
            let Shape::Reacting {
                row,
                focused,
                hovered,
                still,
            } = row
            else {
                unreachable!("only rows were kept");
            };
            let crosses = |shapes: &[Shape]| {
                let is_line = |shape: &&Shape| matches!(shape, Shape::Line { .. });
                shapes.iter().filter(is_line).count()
            };
            assert_eq!((crosses(focused), crosses(hovered)), (2, 2));
            assert_eq!(texts(still), ["10:05"]);
            assert!(scene.shows_focus(*row));
        }
        let is_delete =
            |action: &Action| matches!(action, Action::Clipboard(ClipboardCommand::Delete(_)));
        let mut hits = scene.hits.iter();
        let cross = hits.find(|hit| is_delete(&hit.action)).expect("a cross");
        assert!(!scene.shows_focus(cross.area));
    }

    #[test]
    fn deleting_everything_is_asked_first() {
        let mut state = copied(3);
        state.run(&ClipboardCommand::AskDeleteAll);
        let scene = drawn(&state, 900.0, SPANISH).0;
        assert!(texts(&scene.shapes).contains(&"¿Borrar todo?"));
        assert_eq!(scene.typed, None);
        let known = names(&state, SPANISH);
        assert!(
            ["Cancelar", "Borrar"]
                .iter()
                .all(|answer| known.iter().any(|name| name == answer))
        );
        let before = scene.size;
        state.run(&ClipboardCommand::KeepAll);
        let scene = drawn(&state, 900.0, SPANISH).0;
        assert_eq!(scene.size, before);
        assert!(scene.typed.is_some());
        assert!(!names(&copied(0), SPANISH).contains(&"Borrar todo".to_owned()));
    }

    #[test]
    fn the_menu_of_an_item_fits_in_the_panel() {
        for (count, item, expected) in [
            (1, "item 0", vec!["Pegar", "Pegar sin formato", "Borrar"]),
            (3, "item 2", vec!["Pegar", "Borrar"]),
        ] {
            let mut state = copied(count);
            state.run(&ClipboardCommand::ShowMenu(item.to_owned()));
            let scene = drawn(&state, 900.0, SPANISH).0;
            let (close, rows) = scene.hits.split_last().expect("a menu");
            assert!(close.action.closes_a_menu());
            assert_eq!(rows.len(), expected.len());
            assert!(rows.iter().all(|row| close.area.holds(row.area)));
            let known = names(&state, SPANISH);
            assert!(
                expected
                    .iter()
                    .all(|text| known.iter().any(|name| name == text))
            );
        }
    }

    #[test]
    fn a_right_click_on_an_item_opens_its_menu_at_the_pointer() {
        let mut state = copied(4);
        let scene = drawn(&state, 900.0, SPANISH).0;
        let opener = paste(&state.items()[1], false);
        let row = scene.hits.iter().find(|hit| hit.action == opener);
        let row = row.expect("the row of the item").area;
        let at = Point {
            x: row.left + 40.0,
            y: row.top + 10.0,
        };
        let Some(Action::Clipboard(command)) = scene.right_click(at) else {
            panic!("a menu opens");
        };
        state.run(&command);
        assert_eq!(
            state.menu().map(|(item, _)| item.id.as_str()),
            Some("item 1")
        );
        assert!(state.menu().is_some_and(|(_, at)| at.is_some()));
    }

    #[test]
    fn a_text_too_long_leaves_room_for_the_time() {
        let scene = drawn(&copied(4), 900.0, SPANISH).0;
        let Some(Shape::Clipped { shapes, .. }) = scene.shapes.last() else {
            panic!("the list comes last");
        };
        let time = "10:05"
            .chars()
            .map(|_| 11.5 * 0.5)
            .sum::<f32>()
            .max(CLOSE_AREA);
        for shape in shapes {
            if let Shape::Text {
                origin,
                max_width: Some(room),
                ..
            } = shape
            {
                assert!(origin.x + room <= PANEL_WIDTH - PADDING_X - time);
            }
        }
    }
}
