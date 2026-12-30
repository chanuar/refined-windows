use refined_windows_core::clipboard::{ClipboardCommand, PANEL_HEIGHT, TextKind};
use refined_windows_core::corners;
use refined_windows_core::media::Artwork;
use refined_windows_core::scene::{Action, Area, Color, Scene, Shape, Size, TextMetrics, Weight};
use refined_windows_core::scroll::ListName;

use crate::clipboard_history::{CopiedContent, CopiedItem};
use crate::clipboard_panel::Preview;
use crate::clipboard_scenes::{
    ClipboardPanel, EDGE, TITLE_BUTTON, TITLE_HEIGHT, draw_button, draw_pin, draw_title_text,
    glyph_of, name_of_pin, paste, title_button,
};
use crate::kept_copy::Look;
use crate::panel_rows::GLYPH_SIZE;
use crate::panel_scenes::Column;
use crate::scrolled_list::{ListLayout, ListView, draw_list};
use crate::text_box::named_hit;
use crate::theme::{Palette, code_style, style};

const TEXT_WIDTH: f32 = 440.0;
const NARROWEST: f32 = 300.0;
const LARGEST_PICTURE: Size = Size {
    width: 632.0,
    height: 440.0,
};
const SMALLEST_PICTURE: f32 = 60.0;
const PADDING_X: f32 = 22.0;
const TITLE_LEFT: f32 = 12.0;
const TITLE_GAP: f32 = 6.0;
const CONTENT_GAP: f32 = 4.0;
const SAMPLE_HEIGHT: f32 = 120.0;

const BACK: char = '\u{E72B}';

/// It takes the place of the list while it is open.
pub(crate) fn clipboard_preview(
    panel: &ClipboardPanel<'_>,
    (item, preview): (&CopiedItem, &Preview),
    when: &str,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> (Scene, ListLayout) {
    let top = TITLE_HEIGHT + CONTENT_GAP;
    let room = (panel.room - top - EDGE).max(SMALLEST_PICTURE);
    let mut list = ListLayout::default();
    let (mut column, width, details) = match (&preview.look, kind_of(item)) {
        (
            Look::Picture {
                picture,
                width,
                height,
            },
            _,
        ) => {
            let shown = shown_size(*width, *height, room);
            let whole = (shown.width + EDGE * 2.0).max(NARROWEST).ceil();
            let mut column = Column::new(metrics, palette, whole, PADDING_X, 0.0);
            draw_picture(&mut column, picture, shown, whole);
            (column, whole, format!("{width} × {height}"))
        }
        (Look::Text(_), Some(TextKind::Color(color))) => {
            let mut column = Column::new(metrics, palette, NARROWEST, PADDING_X, 0.0);
            let area = Area::new(EDGE, top, NARROWEST - EDGE * 2.0, SAMPLE_HEIGHT);
            column.fill(area, corners::CARD, color);
            column.y = top + SAMPLE_HEIGHT;
            (column, NARROWEST, when.to_owned())
        }
        (Look::Text(text), kind) => {
            let mut column = Column::new(metrics, palette, TEXT_WIDTH, PADDING_X, top);
            let is_code = kind == Some(TextKind::Code);
            let tallest = room.min(PANEL_HEIGHT - top - EDGE);
            list = draw_text(&mut column, preview, text, is_code, tallest);
            (column, TEXT_WIDTH, when.to_owned())
        }
    };
    let bottom = column.y;
    let name = name_of(item, panel);
    let content = Area::new(0.0, top, width, bottom - top);
    named_hit(
        &mut column,
        content,
        format!("{}: {name}, {details}", panel.locale.pick("Pegar", "Paste")),
        paste(item, false),
    );
    draw_header(&mut column, panel, item, width, (&name, &details));
    column.y = bottom;
    let mut scene = column.into_scene(width, EDGE);
    scene.list = list.scroll;
    scene.lights_itself = true;
    (scene, list)
}

const fn kind_of(item: &CopiedItem) -> Option<TextKind> {
    match &item.content {
        CopiedContent::Text { kind, .. } => Some(*kind),
        CopiedContent::Picture(_) => None,
    }
}

fn name_of(item: &CopiedItem, panel: &ClipboardPanel<'_>) -> String {
    let locale = panel.locale;
    let name = match &item.content {
        CopiedContent::Picture(_) => locale.pick("Imagen", "Picture"),
        CopiedContent::Text { kind, preview, .. } => match kind {
            TextKind::Plain => locale.pick("Texto", "Text"),
            TextKind::Link => locale.pick("Enlace", "Link"),
            TextKind::Code => locale.pick("Código", "Code"),
            TextKind::Color(_) => preview,
        },
    };
    name.to_owned()
}

fn draw_header(
    column: &mut Column<'_>,
    panel: &ClipboardPanel<'_>,
    item: &CopiedItem,
    width: f32,
    (name, details): (&str, &str),
) {
    let locale = panel.locale;
    let back = title_button(TITLE_LEFT);
    draw_button(column, back, |column, color: Color| {
        glyph_of(column, BACK, GLYPH_SIZE, back, color);
    });
    named_hit(
        column,
        back,
        locale.pick("Volver", "Back").to_owned(),
        Action::Clipboard(ClipboardCommand::ClosePreview),
    );
    let is_pinned = panel.state.is_pinned(&item.id);
    let pin = title_button(width - EDGE - TITLE_BUTTON);
    draw_pin(column, pin, is_pinned, GLYPH_SIZE);
    named_hit(
        column,
        pin,
        name_of_pin(is_pinned, locale).to_owned(),
        Action::Clipboard(ClipboardCommand::TogglePin(item.id.clone())),
    );
    let quiet = style(12.0, Weight::Regular, column.palette.secondary());
    let size = column.measure(details, quiet);
    let details_left = pin.left - TITLE_GAP - size.width;
    column.y = (TITLE_HEIGHT - size.height) / 2.0;
    column.text_at(details, quiet, details_left, None);
    let left = back.left + back.width + TITLE_GAP;
    draw_title_text(column, name, left, details_left - TITLE_GAP - left);
}

/// As large as it is, or as it fits.
fn shown_size(width: u32, height: u32, room: f32) -> Size {
    let side = |pixels: u32| f32::from(u16::try_from(pixels).unwrap_or(u16::MAX)).max(1.0);
    let (width, height) = (side(width), side(height));
    let scale = (LARGEST_PICTURE.width / width)
        .min(LARGEST_PICTURE.height.min(room) / height)
        .min(1.0);
    Size {
        width: width * scale,
        height: height * scale,
    }
}

fn draw_picture(column: &mut Column<'_>, picture: &Artwork, shown: Size, width: f32) {
    let top = TITLE_HEIGHT + CONTENT_GAP;
    column.shapes.push(Shape::Image {
        area: Area::new((width - shown.width) / 2.0, top, shown.width, shown.height),
        radius: corners::CARD.min(shown.width.min(shown.height) / 2.0),
        artwork: picture.clone(),
    });
    column.y = top + shown.height;
}

fn draw_text(
    column: &mut Column<'_>,
    preview: &Preview,
    text: &str,
    is_code: bool,
    tallest: f32,
) -> ListLayout {
    let palette = column.palette;
    let text_style = if is_code {
        code_style(12.0, palette.text())
    } else {
        style(14.0, Weight::Regular, palette.text())
    };
    let room = column.width();
    let lines = preview
        .lines
        .get_or_init(|| folded(text, room, |text| column.measure(text, text_style).width));
    let line_height = column.measure("A", text_style).height.ceil() + 2.0;
    let view = ListView {
        name: ListName::ClipboardPreview,
        top: column.y,
        tallest,
        scrolled: preview.list.scrolled,
    };
    draw_list(column, view, |rows| {
        for line in lines {
            rows.unless_hidden(|rows| {
                rows.column
                    .text_at(line, text_style, rows.column.left, None);
                rows.column.gap(line_height);
            });
        }
    })
}

/// Every line of a text, folded between words where it does not fit and inside a word that is too
/// long. Lines keep the space they start with.
fn folded(text: &str, room: f32, width_of: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.replace('\t', "    ");
        let mut rest = line.trim_end();
        while !rest.is_empty() && width_of(rest) > room {
            let end = longest_start(rest, room, &width_of);
            let (start, next) = rest.split_at(end);
            lines.push(start.trim_end().to_owned());
            rest = next.trim_start();
        }
        lines.push(rest.to_owned());
    }
    lines
}

/// Where to cut a line that does not fit.
fn longest_start(line: &str, room: f32, width_of: impl Fn(&str) -> f32) -> usize {
    let ends: Vec<usize> = line.char_indices().map(|(at, _)| at).skip(1).collect();
    let fitting = ends.partition_point(|end| width_of(&line[..*end]) <= room);
    let most = ends[fitting.max(1) - 1];
    let indent = line.len() - line.trim_start().len();
    let after_space = line[..most].rfind(' ').map(|space| space + 1);
    after_space.filter(|end| *end > indent).unwrap_or(most)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use refined_windows_core::accessibility::elements;

    use super::*;
    use crate::clipboard_panel::ClipboardPanelState;
    use crate::clipboard_panel::tests::{copied, look_at};
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;

    fn drawn(state: &ClipboardPanelState, room: f32) -> Scene {
        let panel = ClipboardPanel {
            state,
            room,
            locale: SPANISH,
        };
        let shown = state.preview().expect("a preview");
        clipboard_preview(&panel, shown, "10:05", &Palette::dark(), &FixedWidthText).0
    }

    fn picture(width: u32, height: u32) -> Look {
        let pixels = Arc::from(vec![0; 4]);
        Look::Picture {
            picture: Artwork::from_premultiplied_bgra(1, 1, pixels).expect("a picture"),
            width,
            height,
        }
    }

    fn width_of(text: &str) -> f32 {
        f32::from(u8::try_from(text.chars().count()).unwrap_or(u8::MAX))
    }

    #[test]
    fn a_picture_is_never_enlarged_and_fits_in_the_room_there_is() {
        for (width, height, room) in [
            (1920, 1080, 900.0),
            (720, 1280, 900.0),
            (720, 1280, 300.0),
            (16, 16, 900.0),
        ] {
            let mut state = copied(3);
            look_at(&mut state, "item 2", picture(width, height));
            let scene = drawn(&state, room);
            let area = scene.shapes.iter().find_map(|shape| match shape {
                Shape::Image { area, .. } => Some(*area),
                _ => None,
            });
            let area = area.expect("the picture");
            assert!(scene.size.height <= room && scene.size.width <= 660.0);
            assert!(area.left >= EDGE - 0.01);
            assert!(area.width <= f32::from(u16::try_from(width).expect("small")));
        }
    }

    #[test]
    fn everything_in_the_preview_has_a_name() {
        let mut state = copied(3);
        look_at(&mut state, "item 2", picture(1920, 1080));
        let scene = drawn(&state, 900.0);
        assert!(scene.is_preview());
        let names: Vec<String> = elements(&scene)
            .into_iter()
            .filter(|element| element.action.is_some())
            .map(|element| element.name)
            .collect();
        assert_eq!(names, ["Volver", "Fijar", "Pegar: Imagen, 1920 × 1080"]);
    }

    #[test]
    fn a_long_text_scrolls() {
        let mut state = copied(3);
        look_at(&mut state, "item 0", Look::Text("one\n".repeat(200)));
        let scene = drawn(&state, 900.0);
        assert!(scene.list.is_some());
        assert!(scene.size.height <= PANEL_HEIGHT);
        look_at(&mut state, "item 0", Look::Text("one".to_owned()));
        assert!(drawn(&state, 900.0).list.is_none());
    }

    #[test]
    fn a_text_keeps_its_lines_and_folds_the_long_ones() {
        let lines = |text| folded(text, 10.0, width_of);
        assert_eq!(lines("one\n\ntwo"), ["one", "", "two"]);
        assert_eq!(lines("one two three four"), ["one two", "three four"]);
        assert_eq!(lines("    a bcdefghi"), ["    a", "bcdefghi"]);
        assert_eq!(lines("abcdefghijklm no"), ["abcdefghij", "klm no"]);
        assert_eq!(lines("       abcdefgh"), ["       abc", "defgh"]);
        assert_eq!(lines("ñññññññññññ"), ["ññññññññññ", "ñ"]);
    }
}
