use refined_windows_core::accessibility::Label;
use refined_windows_core::clipboard::{
    ClipboardCommand, ClipboardView, PANEL_HEIGHT, TextKind, without_scheme,
};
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
use crate::item_menu::{Menu, MenuItem, MenuSpot, draw_menu};
use crate::language::Locale;
use crate::panel_rows::{draw_link, glyph_in};
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::start_scenes::draw_search_field;
use crate::text_box::named_hit;
use crate::theme::{Palette, code_style, icon_style, style};

const PANEL_WIDTH: f32 = 348.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 16.0;
pub(crate) const TITLE_HEIGHT: f32 = 52.0;
pub(crate) const TITLE_BUTTON: f32 = 30.0;
/// From the edge of the panel to its field and to the buttons of its title.
pub(crate) const EDGE: f32 = 14.0;
const TITLE_GLYPH: f32 = 18.0;
const ANSWER_INSET: f32 = 10.0;
const FIELD_GAP: f32 = 8.0;

const VIEW_HEIGHT: f32 = 28.0;
const VIEW_GAP: f32 = 22.0;
const VIEW_MARK: Size = Size {
    width: 16.0,
    height: 3.0,
};
const VIEWS_BOTTOM: f32 = 9.0;

const LIST_TOP: f32 = 6.0;
const LIST_BOTTOM: f32 = 10.0;
/// Rows of an empty panel, so its views do not hang from nothing.
const FEWEST_ROWS: u8 = 3;
/// It leaves the bar of the list out of the row.
const ROW_INSET: f32 = 12.0;
const ROW_HEIGHT: f32 = 46.0;
const ROW_GAP: f32 = 10.0;
const ROW_BUTTON: f32 = 25.0;
const ROW_BUTTON_GLYPH: f32 = 14.0;
const CROSS_GLYPH: f32 = 11.0;
const OUTLINE_INSET: f32 = 2.0;
const OUTLINE_ALPHA: u8 = 87;
const KIND_WIDTH: f32 = 22.0;
const SAMPLE_SIDE: f32 = 18.0;
const SAMPLE_BORDER_ALPHA: u8 = 46;
const PIN_MARK: f32 = 10.0;
const PIN_MARK_GAP: f32 = 5.0;
const PICTURE: Size = Size {
    width: 56.0,
    height: 32.0,
};
const PICTURE_RADIUS: f32 = 6.0;
const PICTURE_WAITING_ALPHA: u8 = 24;
const TEXT_LINES: usize = 2;
const NOTE_GAP: f32 = 10.0;

const CLIPBOARD: char = '\u{F0E3}';
const BIN: char = '\u{E74D}';
const TEXT: char = '\u{E8E4}';
const LINK: char = '\u{E71B}';
const CODE: char = '\u{E943}';
const LOOK: char = '\u{E890}';
const PIN: char = '\u{E718}';
const PINNED: char = '\u{E840}';
const CROSS: char = '\u{E711}';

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
        draw_title(&mut column, panel);
    }
    draw_field(&mut column, panel);
    draw_views(&mut column, panel);

    let body = Body {
        panel,
        when: &when,
        text: style(13.0, Weight::Regular, palette.text()),
        code: code_style(12.0, palette.text()),
        quiet: style(11.5, Weight::Regular, palette.secondary()),
    };
    let is_reading = panel.state.history.is_none();
    let top = column.y;
    let expected = panel.state.last_height.filter(|_| is_reading);
    let tallest = expected.unwrap_or(PANEL_HEIGHT).min(panel.room).floor();
    let most = (tallest - top).max(0.0);
    let view = ListView {
        name: ListName::Clipboard,
        top,
        tallest: if is_reading {
            most
        } else {
            most.min(height_for_every_view(panel.state))
        },
        scrolled: panel.state.list.scrolled,
    };
    let list = draw_list(&mut column, view, |rows| body.draw(rows));
    column.y = top + view.tallest;
    let covered = draw_item_menu(&mut column, panel);
    let mut scene = column.into_scene(PANEL_WIDTH, 0.0);
    scene.list = list.scroll;
    scene.lights_itself = covered.is_empty();
    scene.covered = covered;
    scene.typed = (!asks).then(|| panel.state.field.text().to_owned());
    (scene, list)
}

/// The panel keeps its size from view to view and while the user searches.
fn height_for_every_view(state: &ClipboardPanelState) -> f32 {
    let most = state.items().len().max(state.pin_count());
    let rows = u8::try_from(most).unwrap_or(u8::MAX).max(FEWEST_ROWS);
    f32::from(rows) * ROW_HEIGHT + LIST_TOP + LIST_BOTTOM
}

fn draw_title(column: &mut Column<'_>, panel: &ClipboardPanel<'_>) {
    let locale = panel.locale;
    let text = column.palette.text();
    let glyph = Area::new(column.left, 0.0, TITLE_GLYPH, TITLE_HEIGHT);
    glyph_of(column, CLIPBOARD, TITLE_GLYPH, glyph, text);
    let left = glyph.left + glyph.width + ROW_GAP;
    let bin = title_button(PANEL_WIDTH - EDGE - TITLE_BUTTON);
    draw_title_text(
        column,
        locale.pick("Portapapeles", "Clipboard"),
        left,
        bin.left - left,
    );
    if panel.state.can_delete_all() {
        draw_button(column, bin, |column, color| {
            glyph_in(column, BIN, bin, color);
        });
        named_hit(
            column,
            bin,
            locale.pick("Borrar todo", "Delete all").to_owned(),
            Action::Clipboard(ClipboardCommand::AskDeleteAll),
        );
    }
}

pub(crate) const fn title_button(left: f32) -> Area {
    Area::new(
        left,
        (TITLE_HEIGHT - TITLE_BUTTON) / 2.0,
        TITLE_BUTTON,
        TITLE_BUTTON,
    )
}

pub(crate) fn draw_title_text(column: &mut Column<'_>, text: &str, left: f32, room: f32) {
    let title = style(16.0, Weight::Semibold, column.palette.text());
    column.y = (TITLE_HEIGHT - column.measure(text, title).height) / 2.0;
    column.text_at(text, title, left, Some(room));
}

fn draw_question(column: &mut Column<'_>, locale: Locale) {
    let palette = column.palette;
    let mut right = PANEL_WIDTH - EDGE;
    let answers = [
        (
            locale.pick("Borrar", "Delete"),
            palette.link,
            ClipboardCommand::DeleteAll,
        ),
        (
            locale.pick("Cancelar", "Cancel"),
            palette.secondary(),
            ClipboardCommand::KeepAll,
        ),
    ];
    for (text, color, command) in answers {
        let text_style = style(13.0, Weight::Regular, color);
        let size = column.measure(text, text_style);
        let width = size.width + ANSWER_INSET * 2.0;
        let area = Area {
            width,
            ..title_button(right - width)
        };
        draw_between(column, area, [color, palette.text()], |column, color| {
            column.y = (TITLE_HEIGHT - size.height) / 2.0;
            let answer = TextStyle {
                color,
                ..text_style
            };
            column.text_at(text, answer, area.left + ANSWER_INSET, None);
        });
        named_hit(column, area, text.to_owned(), Action::Clipboard(command));
        right = area.left;
    }
    let question = locale.pick("¿Borrar todo?", "Delete all?");
    draw_title_text(column, question, column.left, right - column.left);
}

fn draw_field(column: &mut Column<'_>, panel: &ClipboardPanel<'_>) {
    let edges = (column.left, column.right);
    (column.left, column.right) = (EDGE, PANEL_WIDTH - EDGE);
    column.y = TITLE_HEIGHT;
    draw_search_field(
        column,
        &panel.state.field,
        panel.locale.pick("Buscar", "Search"),
        Action::Clipboard(ClipboardCommand::EditSearch),
    );
    (column.left, column.right) = edges;
    column.gap(FIELD_GAP);
}

const fn name_of(view: ClipboardView, locale: Locale) -> &'static str {
    match view {
        ClipboardView::All => locale.pick("Todo", "All"),
        ClipboardView::Pictures => locale.pick("Imágenes", "Pictures"),
        ClipboardView::Links => locale.pick("Enlaces", "Links"),
        ClipboardView::Pinned => locale.pick("Fijados", "Pinned"),
    }
}

fn draw_views(column: &mut Column<'_>, panel: &ClipboardPanel<'_>) {
    let palette = column.palette;
    let top = column.y;
    let mut left = column.left;
    for view in ClipboardView::EVERY {
        let name = name_of(view, panel.locale);
        let is_shown = view == panel.state.view();
        let text_style = style(13.0, Weight::Regular, palette.text());
        let size = column.measure(name, text_style);
        let area = Area::new(
            left - VIEW_GAP / 2.0,
            top,
            size.width + VIEW_GAP,
            VIEW_HEIGHT,
        );
        let quiet = if is_shown {
            palette.text()
        } else {
            palette.secondary()
        };
        draw_between(column, area, [quiet, palette.text()], |column, color| {
            column.y = top + (VIEW_HEIGHT - size.height) / 2.0;
            column.text_at(
                name,
                TextStyle {
                    color,
                    ..text_style
                },
                left,
                None,
            );
        });
        if is_shown {
            let mark = Area::new(
                left + (size.width - VIEW_MARK.width) / 2.0,
                top + VIEW_HEIGHT - VIEW_MARK.height + 1.0,
                VIEW_MARK.width,
                VIEW_MARK.height,
            );
            column.fill(mark, VIEW_MARK.height / 2.0, palette.mint);
        }
        column.labels.push(Label {
            area,
            text: name.to_owned(),
            checked: None,
        });
        column.hits.push(HitArea {
            area,
            action: Action::Clipboard(ClipboardCommand::ShowView(view)),
        });
        left += size.width + VIEW_GAP;
    }
    column.y = top + VIEW_HEIGHT + VIEWS_BOTTOM;
    let edges = (column.left, column.right);
    (column.left, column.right) = (0.0, PANEL_WIDTH);
    column.divider();
    (column.left, column.right) = edges;
}

/// Something that gets brighter when the user is on it.
pub(crate) fn draw_button(
    column: &mut Column<'_>,
    area: Area,
    draw: impl Fn(&mut Column<'_>, Color),
) {
    let palette = column.palette;
    draw_between(column, area, [palette.secondary(), palette.text()], draw);
}

fn draw_between(
    column: &mut Column<'_>,
    area: Area,
    [still, lit]: [Color; 2],
    draw: impl Fn(&mut Column<'_>, Color),
) {
    let still = column.aside(|column| draw(column, still));
    let lit = column.aside(|column| draw(column, lit));
    column.shapes.push(Shape::Reacting {
        row: area,
        focused: lit.clone(),
        hovered: lit,
        still,
    });
}

/// The pin of an item says whether it is pinned already.
pub(crate) fn draw_pin(column: &mut Column<'_>, area: Area, is_pinned: bool, size: f32) {
    if is_pinned {
        let color = column.palette.link;
        glyph_of(column, PINNED, size, area, color);
    } else {
        draw_button(column, area, |column, color| {
            glyph_of(column, PIN, size, area, color);
        });
    }
}

pub(crate) const fn name_of_pin(is_pinned: bool, locale: Locale) -> &'static str {
    if is_pinned {
        locale.pick("Quitar de Fijados", "Unpin")
    } else {
        locale.pick("Fijar", "Pin")
    }
}

pub(crate) fn glyph_of(column: &mut Column<'_>, glyph: char, size: f32, area: Area, color: Color) {
    let text = glyph.to_string();
    let icon = icon_style(size, color);
    let measured = column.measure(&text, icon);
    column.y = area.top + (area.height - measured.height) / 2.0;
    column.text_at(
        &text,
        icon,
        area.left + (area.width - measured.width) / 2.0,
        None,
    );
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
        let found = self.panel.state.found();
        rows.column.gap(LIST_TOP);
        for item in &found {
            self.draw_item(rows, item);
        }
        match self.note().filter(|_| found.is_empty()) {
            Some(note) => {
                rows.column.gap(NOTE_GAP);
                draw_note(&mut rows.column, note);
            }
            None => rows.column.gap(LIST_BOTTOM),
        }
    }

    /// Why there is nothing to show.
    fn note(&self) -> Option<&'static str> {
        let locale = self.panel.locale;
        let state = self.panel.state;
        let is_pinned = state.view() == ClipboardView::Pinned;
        if state.history.is_none() && !is_pinned {
            return None;
        }
        if state.history == Some(History::Unreadable) && !is_pinned {
            return Some(locale.pick(
                "No se ha podido leer el historial del portapapeles.",
                "The clipboard history could not be read.",
            ));
        }
        if !state.in_view().is_empty() {
            return Some(locale.pick("No hay nada con ese texto.", "Nothing with that text."));
        }
        Some(match state.view() {
            ClipboardView::All => locale.pick(
                "Aún no has copiado nada.",
                "You have not copied anything yet.",
            ),
            ClipboardView::Pictures => {
                locale.pick("No hay imágenes copiadas.", "No copied pictures.")
            }
            ClipboardView::Links => locale.pick("No hay enlaces copiados.", "No copied links."),
            ClipboardView::Pinned => {
                locale.pick("Lo que fijes saldrá aquí.", "What you pin shows here.")
            }
        })
    }

    fn row_of<'i>(&self, column: &Column<'_>, item: &'i CopiedItem, area: Area) -> Row<'i> {
        let when = (self.when)(item.at);
        let is_pinned = self.panel.state.is_pinned(&item.id);
        let mark = if is_pinned {
            PIN_MARK + PIN_MARK_GAP
        } else {
            0.0
        };
        let buttons = self.buttons_of(item, area);
        let taken: f32 = buttons.iter().map(|button| button.area.width).sum();
        let end = (column.measure(&when, self.quiet).width + mark).max(taken);
        let (lead, lead_width) = match &item.content {
            CopiedContent::Text { kind, .. } => (Lead::Kind(*kind), KIND_WIDTH),
            CopiedContent::Picture(picture) => (Lead::Picture(picture.as_ref()), PICTURE.width),
        };
        let text_left = column.left + lead_width + ROW_GAP;
        let room = (column.right - end - ROW_GAP - text_left).max(0.0);
        let (lines, text_style) = self.text_of(column, item, room);
        Row {
            lead,
            text_style,
            line_height: column.measure("A", text_style).height,
            lines,
            text_left,
            room,
            when,
            is_pinned,
            buttons,
        }
    }

    /// From the left to the right edge of the row.
    fn buttons_of(&self, item: &CopiedItem, row: Area) -> Vec<RowButton> {
        let is_picture = matches!(item.content, CopiedContent::Picture(_));
        let is_in_pins = self.panel.state.view() == ClipboardView::Pinned;
        let id = || item.id.clone();
        let commands: Vec<ClipboardCommand> = [
            is_picture.then(|| ClipboardCommand::Preview(id())),
            Some(ClipboardCommand::TogglePin(id())),
            (!is_in_pins).then(|| ClipboardCommand::Delete(id())),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut left = row.left + row.width - ROW_INSET + EDGE_OF_GLYPH;
        let mut buttons: Vec<RowButton> = commands
            .into_iter()
            .rev()
            .map(|command| {
                left -= ROW_BUTTON;
                let top = row.top + (row.height - ROW_BUTTON) / 2.0;
                RowButton {
                    area: Area::new(left, top, ROW_BUTTON, ROW_BUTTON),
                    command,
                }
            })
            .collect();
        buttons.reverse();
        buttons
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
        let area = Area::new(
            rows.column.left - ROW_INSET,
            top,
            rows.column.width() + ROW_INSET * 2.0,
            ROW_HEIGHT,
        );
        let row = self.row_of(&rows.column, item, area);
        let name = format!("{}, {}", row.lines.join(" "), row.when);
        if rows.sees(top, ROW_HEIGHT) {
            let column = &mut rows.column;
            draw_lead(column, &row.lead, area);
            let text_height = row.lines.iter().map(|_| row.line_height).sum::<f32>();
            column.y = top + (ROW_HEIGHT - text_height) / 2.0;
            for line in &row.lines {
                column.text_at(line, row.text_style, row.text_left, Some(row.room));
                column.gap(row.line_height);
            }
            let end = self.end_of(column, &row, area);
            column.shapes.push(end);
        }
        for button in row.buttons {
            let does = self.name_of_button(&button.command, row.is_pinned);
            rows.spots.push(Spot {
                area: button.area,
                name: format!("{does}: {name}"),
                action: Action::Clipboard(button.command),
            });
        }
        rows.spots.push(Spot {
            area,
            name,
            action: paste(item, false),
        });
        rows.column.y = top + ROW_HEIGHT;
    }

    const fn name_of_button(&self, command: &ClipboardCommand, is_pinned: bool) -> &'static str {
        let locale = self.panel.locale;
        match command {
            ClipboardCommand::Preview(_) => locale.pick("Vista previa", "Preview"),
            ClipboardCommand::TogglePin(_) => name_of_pin(is_pinned, locale),
            _ => locale.pick("Borrar", "Delete"),
        }
    }

    /// The time gives its place to the buttons in the row the user is on. The pointer chooses that
    /// row as the arrows do, so there is only one.
    fn end_of(&self, column: &mut Column<'_>, row: &Row<'_>, area: Area) -> Shape {
        let size = column.measure(&row.when, self.quiet);
        let left = column.right - size.width;
        let still = column.aside(|column| {
            column.y = area.top + (ROW_HEIGHT - size.height) / 2.0;
            column.text_at(&row.when, self.quiet, left, None);
            if row.is_pinned {
                let mark = Area::new(
                    left - PIN_MARK_GAP - PIN_MARK,
                    area.top,
                    PIN_MARK,
                    ROW_HEIGHT,
                );
                let color = column.palette.link;
                glyph_of(column, PINNED, PIN_MARK, mark, color);
            }
        });
        let focused = column.aside(|column| {
            column.shapes.push(Shape::Outline {
                area: area.inside(OUTLINE_INSET),
                radius: corners::CARD,
                stroke: 1.0,
                color: column.palette.ink(OUTLINE_ALPHA),
            });
            for button in &row.buttons {
                draw_row_button(column, button, row.is_pinned);
            }
        });
        Shape::Reacting {
            row: area,
            focused,
            hovered: still.clone(),
            still,
        }
    }
}

/// How far the glyph of a button is from its edge, so the last one ends where the times do.
const EDGE_OF_GLYPH: f32 = 6.0;

struct RowButton {
    area: Area,
    command: ClipboardCommand,
}

fn draw_row_button(column: &mut Column<'_>, button: &RowButton, is_pinned: bool) {
    let area = button.area;
    let (glyph, size) = match button.command {
        ClipboardCommand::TogglePin(_) => {
            return draw_pin(column, area, is_pinned, ROW_BUTTON_GLYPH);
        }
        ClipboardCommand::Preview(_) => (LOOK, ROW_BUTTON_GLYPH),
        _ => (CROSS, CROSS_GLYPH),
    };
    draw_button(column, area, |column, color| {
        glyph_of(column, glyph, size, area, color);
    });
}

struct Row<'a> {
    lead: Lead<'a>,
    lines: Vec<String>,
    text_style: TextStyle,
    line_height: f32,
    text_left: f32,
    room: f32,
    when: String,
    is_pinned: bool,
    buttons: Vec<RowButton>,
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
    let radius = area.height / 2.0;
    column.fill(area, radius, column.palette.ink(SAMPLE_BORDER_ALPHA));
    column.fill(area.inside(1.0), radius - 1.0, color);
}

pub(crate) fn paste(item: &CopiedItem, plain: bool) -> Action {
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
    let is_pinned = panel.state.is_pinned(&item.id);
    let is_in_pins = panel.state.view() == ClipboardView::Pinned;
    let about =
        |command: fn(String) -> ClipboardCommand| Action::Clipboard(command(item.id.clone()));
    let items = [
        Some((locale.pick("Pegar", "Paste"), opener)),
        is_text.then(|| {
            (
                locale.pick("Pegar sin formato", "Paste without format"),
                paste(item, true),
            )
        }),
        Some((
            locale.pick("Vista previa", "Preview"),
            about(ClipboardCommand::Preview),
        )),
        Some((
            name_of_pin(is_pinned, locale),
            about(ClipboardCommand::TogglePin),
        )),
        (!is_in_pins).then(|| {
            (
                locale.pick("Borrar", "Delete"),
                about(ClipboardCommand::Delete),
            )
        }),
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
    use crate::clipboard_panel::tests::{copied, keep, state_with};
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
            "Pin: Picture, 10:05",
            "Preview: Picture, 10:05",
            "Delete all",
            "Search",
            "All",
            "Pictures",
            "Links",
            "Pinned",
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
            let pictures = 1;
            assert_eq!(list.places.len(), 25 * 3 + pictures);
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
        assert!(texts(&scene.shapes).contains(&"No hay nada con ese texto."));
    }

    #[test]
    fn the_panel_keeps_its_height_from_view_to_view() {
        let mut state = copied(4);
        let height = drawn(&state, 900.0, SPANISH).0.size.height;
        for (view, note) in [
            (ClipboardView::Pictures, None),
            (ClipboardView::Links, None),
            (ClipboardView::Pinned, Some("Lo que fijes saldrá aquí.")),
        ] {
            state.run(&ClipboardCommand::ShowView(view));
            let scene = drawn(&state, 900.0, SPANISH).0;
            assert!((scene.size.height - height).abs() < f32::EPSILON);
            if let Some(note) = note {
                assert!(texts(&scene.shapes).contains(&note));
            }
        }
    }

    #[test]
    fn a_pinned_item_can_be_taken_out_but_not_deleted_among_the_pins() {
        let mut state = copied(3);
        keep(&mut state, "item 0");
        state.run(&ClipboardCommand::ShowView(ClipboardView::Pinned));
        let known = names(&state, SPANISH);
        assert!(
            known
                .iter()
                .any(|name| name.starts_with("Quitar de Fijados: "))
        );
        assert!(!known.iter().any(|name| name.starts_with("Borrar")));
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
    fn the_buttons_are_only_drawn_in_the_row_the_user_is_on() {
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
            assert!(matches!(focused.first(), Some(Shape::Outline { .. })));
            assert!(!texts(focused).contains(&"10:05"));
            assert_eq!(hovered, still);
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
            (
                1,
                "item 0",
                vec![
                    "Pegar",
                    "Pegar sin formato",
                    "Vista previa",
                    "Fijar",
                    "Borrar",
                ],
            ),
            (
                3,
                "item 2",
                vec!["Pegar", "Vista previa", "Fijar", "Borrar"],
            ),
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
        for shape in shapes {
            if let Shape::Text {
                origin,
                max_width: Some(room),
                ..
            } = shape
            {
                let buttons = ROW_BUTTON * 2.0 - EDGE_OF_GLYPH;
                assert!(origin.x + room <= PANEL_WIDTH - PADDING_X - buttons);
            }
        }
    }
}
