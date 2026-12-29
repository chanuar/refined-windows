use refined_windows_core::clipboard::ClipboardCommand;
use refined_windows_core::media::Artwork;
use refined_windows_core::scene::{Action, Area, Scene, Shape, TextMetrics, TextStyle, Weight};
use refined_windows_core::scroll::ListName;
use refined_windows_core::time::Timestamp;

use crate::clipboard_history::{CopiedContent, CopiedItem, History};
use crate::clipboard_panel::ClipboardPanelState;
use crate::clock_scenes::{CLOSE_AREA, draw_cross};
use crate::language::Locale;
use crate::panel_rows::{ROW_INSET, draw_link};
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::start_scenes::draw_search_field;
use crate::text_box::named_hit;
use crate::theme::{Palette, style};

const PANEL_WIDTH: f32 = 440.0;
const PANEL_HEIGHT: f32 = 540.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const FIELD_GAP: f32 = 8.0;
const LIST_BOTTOM: f32 = 8.0;
const FOOTER_HEIGHT: f32 = 44.0;

const ITEM_PADDING: f32 = 9.0;
const ITEM_INSET: f32 = 12.0;
const TEXT_LINES: usize = 2;
const TIME_GAP: f32 = 3.0;
const CROSS_TOP: f32 = 8.0;
const PICTURE_HEIGHT: f32 = 84.0;
const PICTURE_RADIUS: f32 = 8.0;
const PICTURE_WAITING_ALPHA: u8 = 24;
const PICTURE_WAITING_WIDTH: f32 = 150.0;
const NOTE_GAP: f32 = 10.0;
const LINK_HEIGHT: f32 = 28.0;

pub(crate) struct ClipboardPanel<'a> {
    pub(crate) state: &'a ClipboardPanelState,
    /// The height there is above the bar.
    pub(crate) room: f32,
    pub(crate) locale: Locale,
}

pub(crate) fn clipboard_panel(
    panel: &ClipboardPanel<'_>,
    when: impl Fn(Timestamp) -> String,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> (Scene, ListLayout) {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    if panel.state.history == Some(History::Off) {
        draw_turned_off(&mut column, panel.locale);
        return (
            column.into_scene(PANEL_WIDTH, PADDING_TOP),
            ListLayout::default(),
        );
    }
    let hint = panel
        .locale
        .pick("Buscar en lo copiado", "Search what you copied");
    draw_search_field(
        &mut column,
        &panel.state.field,
        hint,
        Action::Clipboard(ClipboardCommand::EditSearch),
    );
    column.gap(FIELD_GAP);
    let body = Body {
        panel,
        when: &when,
        text: style(13.0, Weight::Regular, palette.text()),
        quiet: style(12.0, Weight::Regular, palette.secondary()),
    };
    let has_items = !panel.state.items().is_empty();
    let is_reading = panel.state.history.is_none();
    let footer = if has_items || is_reading {
        FOOTER_HEIGHT
    } else {
        0.0
    };
    let top = column.y;
    let expected = panel.state.last_height.filter(|_| is_reading);
    let tallest = expected.unwrap_or(PANEL_HEIGHT).min(panel.room).floor();
    let most = (tallest - footer - top).max(0.0);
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
    if has_items {
        draw_footer(&mut column, panel.locale);
    } else {
        column.gap(footer);
    }
    let mut scene = column.into_scene(PANEL_WIDTH, 0.0);
    scene.list = list.scroll;
    scene.typed = Some(panel.state.field.text().to_owned());
    (scene, list)
}

struct Body<'a> {
    panel: &'a ClipboardPanel<'a>,
    when: &'a dyn Fn(Timestamp) -> String,
    text: TextStyle,
    quiet: TextStyle,
}

impl Body<'_> {
    fn draw(&self, rows: &mut Rows<'_>) {
        let locale = self.panel.locale;
        let found = self.panel.state.found();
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
                rows.column.gap(LIST_BOTTOM);
                return;
            }
        };
        let quiet = TextStyle {
            size: self.text.size,
            ..self.quiet
        };
        rows.column.gap(NOTE_GAP);
        rows.column.line(note, quiet);
        rows.column.gap(NOTE_GAP + LIST_BOTTOM);
    }

    /// The panel keeps its size while the user searches.
    fn height_of_all(&self, column: &Column<'_>) -> f32 {
        let items = self.panel.state.items().iter();
        items
            .map(|item| self.content_of(column, item).height)
            .sum::<f32>()
            + LIST_BOTTOM
    }

    fn content_of<'i>(&self, column: &Column<'_>, item: &'i CopiedItem) -> Content<'i> {
        let line_height = |style| column.measure("A", style).height;
        let around = ITEM_PADDING * 2.0 + TIME_GAP + line_height(self.quiet);
        match &item.content {
            CopiedContent::Text { preview, .. } => {
                let room = column.width() - CLOSE_AREA;
                let lines =
                    first_lines(preview, room, |text| column.measure(text, self.text).width);
                let height = lines.iter().map(|_| line_height(self.text)).sum::<f32>() + around;
                Content {
                    kind: Kind::Text(lines),
                    height,
                }
            }
            CopiedContent::Picture(picture) => Content {
                kind: Kind::Picture(picture.as_ref()),
                height: PICTURE_HEIGHT + around,
            },
        }
    }

    fn draw_item(&self, rows: &mut Rows<'_>, item: &CopiedItem) {
        let locale = self.panel.locale;
        let top = rows.column.y;
        let content = self.content_of(&rows.column, item);
        let mut when = (self.when)(item.at);
        let spoken = match &content.kind {
            Kind::Text(lines) => lines.join(" "),
            Kind::Picture(_) => locale.pick("Imagen", "Picture").to_owned(),
        };
        if matches!(content.kind, Kind::Picture(_)) {
            when = format!("{spoken}, {when}");
        }
        let name = match &content.kind {
            Kind::Text(_) => format!("{spoken}, {when}"),
            Kind::Picture(_) => when.clone(),
        };
        let area = Area::new(
            rows.column.left - ITEM_INSET,
            top,
            rows.column.width() + ITEM_INSET * 2.0,
            content.height,
        );
        let cross = Area::new(
            area.left + area.width - ROW_INSET - CLOSE_AREA,
            top + CROSS_TOP,
            CLOSE_AREA,
            CLOSE_AREA,
        );
        if rows.sees(top, content.height) {
            let column = &mut rows.column;
            column.gap(ITEM_PADDING);
            match &content.kind {
                Kind::Text(lines) => {
                    for line in lines {
                        let room = column.width() - CLOSE_AREA;
                        let size = column.text_at(line, self.text, column.left, Some(room));
                        column.gap(size.height);
                    }
                }
                Kind::Picture(picture) => {
                    draw_picture(column, *picture);
                    column.gap(PICTURE_HEIGHT);
                }
            }
            column.gap(TIME_GAP);
            column.line(&when, self.quiet);
            draw_cross(column, cross);
        }
        rows.spots.push(Spot {
            area: cross,
            name: format!("{}: {name}", locale.pick("Borrar", "Delete")),
            action: Action::Clipboard(ClipboardCommand::Delete(item.id.clone())),
        });
        rows.spots.push(Spot {
            area,
            name,
            action: Action::Clipboard(ClipboardCommand::Paste {
                item: item.id.clone(),
                plain: false,
            }),
        });
        rows.column.y = top + content.height;
    }
}

struct Content<'a> {
    kind: Kind<'a>,
    height: f32,
}

enum Kind<'a> {
    Text(Vec<String>),
    Picture(Option<&'a Artwork>),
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

fn draw_picture(column: &mut Column<'_>, picture: Option<&Artwork>) {
    let Some(picture) = picture else {
        let area = Area::new(column.left, column.y, PICTURE_WAITING_WIDTH, PICTURE_HEIGHT);
        column.fill(
            area,
            PICTURE_RADIUS,
            column.palette.ink(PICTURE_WAITING_ALPHA),
        );
        return;
    };
    let (width, height) = size_of(picture);
    let room = column.width() - CLOSE_AREA;
    let scale = (PICTURE_HEIGHT / height).min(room / width).min(1.0);
    column.shapes.push(Shape::Image {
        area: Area::new(column.left, column.y, width * scale, height * scale),
        radius: PICTURE_RADIUS.min(height * scale / 2.0),
        artwork: picture.clone(),
    });
}

fn size_of(picture: &Artwork) -> (f32, f32) {
    let side = |pixels: u32| f32::from(u16::try_from(pixels).unwrap_or(u16::MAX));
    (side(picture.width()), side(picture.height()))
}

fn draw_footer(column: &mut Column<'_>, locale: Locale) {
    let edges = (column.left, column.right);
    (column.left, column.right) = (0.0, PANEL_WIDTH);
    column.divider();
    (column.left, column.right) = edges;
    let top = column.y;
    let middle = |height: f32| top + (FOOTER_HEIGHT - 1.0 - height) / 2.0;
    let quiet = style(12.0, Weight::Regular, column.palette.secondary());
    let help = locale.pick(
        "Intro pega, Mayús + Intro sin formato",
        "Enter pastes, Shift + Enter without format",
    );
    column.y = middle(column.measure(help, quiet).height);
    column.text_at(help, quiet, column.left, None);
    let link = style(12.0, Weight::Regular, column.palette.link);
    let text = locale.pick("Borrar todo", "Delete all");
    let size = column.measure(text, link);
    column.y = middle(size.height);
    column.text_at(text, link, column.right - size.width, None);
    let area = Area::new(
        column.right - size.width - ROW_INSET,
        middle(LINK_HEIGHT),
        size.width + ROW_INSET * 2.0,
        LINK_HEIGHT,
    );
    named_hit(
        column,
        area,
        text.to_owned(),
        Action::Clipboard(ClipboardCommand::DeleteAll),
    );
    column.y = top + FOOTER_HEIGHT - 1.0;
}

fn draw_turned_off(column: &mut Column<'_>, locale: Locale) {
    let title = style(16.0, Weight::Semibold, column.palette.text());
    column.line(locale.pick("Portapapeles", "Clipboard"), title);
    column.gap(NOTE_GAP);
    let quiet = style(13.0, Weight::Regular, column.palette.secondary());
    column.line(
        locale.pick(
            "El historial del portapapeles está desactivado en Windows.",
            "The clipboard history is turned off in Windows.",
        ),
        quiet,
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
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn every_item_can_be_pasted_and_deleted_and_says_what_it_is() {
        let names = names(&copied(3), ENGLISH);
        for name in [
            "https://example.com/recetas/pan-de-centeno, 10:05",
            "Delete: https://example.com/recetas/pan-de-centeno, 10:05",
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
            assert!(texts(&scene.shapes).contains(&text));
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
    fn a_picture_keeps_its_shape() {
        for (width, height) in [(360, 200), (360, 10), (20, 360), (16, 16)] {
            let pixels = vec![0; width * height * 4];
            let side = |side| u32::try_from(side).expect("small");
            let picture =
                Artwork::from_premultiplied_bgra(side(width), side(height), Arc::from(pixels))
                    .expect("a picture");
            let mut column = Column::new(&FixedWidthText, &Palette::dark(), 440.0, 22.0, 0.0);
            draw_picture(&mut column, Some(&picture));
            let Some(Shape::Image { area, .. }) = column.shapes.first() else {
                panic!("an image");
            };
            let (full_width, full_height) = size_of(&picture);
            assert!((area.width / area.height - full_width / full_height).abs() < 0.01);
            assert!(area.height <= PICTURE_HEIGHT && area.width <= column.width());
        }
    }
}
