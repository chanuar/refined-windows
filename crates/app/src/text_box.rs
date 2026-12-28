use refined_windows_core::accessibility::Label;
use refined_windows_core::scene::{Action, Area, HitArea, Point, Shape, TextStyle, Weight};
use refined_windows_core::text_field::TextField;

use crate::panel_scenes::Column;
use crate::theme::style;

const TEXT_SIZE: f32 = 14.0;
const CARET_WIDTH: f32 = 1.5;
const CARET_RISE: f32 = 1.0;
const HINT_GAP: f32 = 4.0;
const SELECTION_ALPHA: u8 = 90;

/// The line of a field, where its text, its caret and its hint go.
pub(crate) fn draw_text_line(column: &mut Column<'_>, field: &TextField, hint: &str, area: Area) {
    let palette = column.palette;
    let text_style = style(TEXT_SIZE, Weight::Regular, palette.text());
    let line_height = column.measure(hint, text_style).height;
    let top = area.top + (area.height - line_height) / 2.0;
    let caret = width_with_spaces(column, field.before_caret(), text_style);
    let text_left = area.left - (caret + CARET_WIDTH - area.width).max(0.0);
    let mut shapes = Vec::new();
    if field.all_selected() {
        let width = width_with_spaces(column, field.text(), text_style);
        shapes.push(Shape::Box {
            area: Area::new(text_left, top, width, line_height),
            radius: 3.0,
            fill: palette.mint.with_alpha(SELECTION_ALPHA),
        });
    }
    let (text, text_style, gap) = if field.text().is_empty() {
        let quiet = style(TEXT_SIZE, Weight::Regular, palette.secondary());
        (hint, quiet, HINT_GAP)
    } else {
        (field.text(), text_style, 0.0)
    };
    shapes.push(Shape::Text {
        origin: Point {
            x: text_left + gap,
            y: top,
        },
        text: text.to_owned(),
        style: text_style,
        max_width: None,
    });
    shapes.push(Shape::Box {
        area: Area::new(
            text_left + caret,
            top - CARET_RISE,
            CARET_WIDTH,
            line_height + CARET_RISE * 2.0,
        ),
        radius: 0.0,
        fill: palette.mint,
    });
    column.shapes.push(Shape::Clipped {
        area: Area::new(
            area.left - CARET_WIDTH,
            area.top,
            area.width + CARET_WIDTH * 2.0,
            area.height,
        ),
        shapes,
    });
}

/// Spaces at the end of a text do not count when it is measured.
fn width_with_spaces(column: &Column<'_>, text: &str, style: TextStyle) -> f32 {
    const END: &str = "|";
    if text.is_empty() {
        return 0.0;
    }
    column.measure(&format!("{text}{END}"), style).width - column.measure(END, style).width
}

pub(crate) fn named_hit(column: &mut Column<'_>, area: Area, name: String, action: Action) {
    column.labels.push(Label {
        area,
        text: name,
        checked: None,
    });
    column.hits.push(HitArea { area, action });
}
