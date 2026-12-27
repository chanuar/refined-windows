use refined_windows_core::accessibility::Label;
use refined_windows_core::scene::{Action, Area, Color, HitArea, Point, Shape, TextStyle, Weight};
use refined_windows_core::slider::{Level, Slider};

use crate::panel_scenes::Column;
use crate::theme::{icon_style, style};

pub(crate) const ROW_HEIGHT: f32 = 34.0;
pub(crate) const ROW_INSET: f32 = 8.0;
pub(crate) const SECTION_GAP: f32 = 12.0;
pub(crate) const BUTTON_SIZE: f32 = 32.0;
pub(crate) const GLYPH_SIZE: f32 = 16.0;
pub(crate) const KNOB_RADIUS: f32 = 8.0;
pub(crate) const GAP: f32 = 12.0;
pub(crate) const SWITCH_WIDTH: f32 = 36.0;
pub(crate) const OPENS: char = '\u{E76C}';
const SWITCH_HEIGHT: f32 = 20.0;
const KNOB_INSET: f32 = 2.0;
const BAR_HEIGHT: f32 = 6.0;

pub(crate) fn start_section(column: &mut Column<'_>, title: &str) {
    let palette = column.palette;
    column.gap(SECTION_GAP);
    column.divider();
    column.gap(SECTION_GAP);
    column.line(title, style(12.0, Weight::Semibold, palette.secondary()));
    column.gap(4.0);
}

pub(crate) fn draw_slider(
    column: &mut Column<'_>,
    level: Level,
    percent: u8,
    fill: Color,
    area: Area,
    knob: f32,
    spoken_name: String,
) {
    let palette = column.palette;
    let track = Area::new(
        area.left + knob,
        area.top + (area.height - BAR_HEIGHT) / 2.0,
        area.width - knob * 2.0,
        BAR_HEIGHT,
    );
    let knob_x = track.left + track.width * f32::from(percent) / 100.0;
    let bar = Area::new(area.left, track.top, area.width, BAR_HEIGHT);
    let filled = if percent == 0 {
        0.0
    } else {
        (knob_x - area.left) / area.width
    };
    column.bar_at(bar, filled, fill);
    column.shapes.push(Shape::Circle {
        center: Point {
            x: knob_x,
            y: area.top + area.height / 2.0,
        },
        radius: knob,
        fill: palette.text().with_alpha(u8::MAX),
    });
    column.labels.push(Label {
        area,
        text: spoken_name,
        checked: None,
    });
    column.hits.push(HitArea {
        area,
        action: Action::Slide(level.clone()),
    });
    column.sliders.push(Slider {
        level,
        track,
        percent,
    });
}

pub(crate) fn draw_switch(column: &mut Column<'_>, on: bool, row_top: f32, row_height: f32) {
    let palette = column.palette;
    let track = Area::new(
        column.right - SWITCH_WIDTH,
        row_top + (row_height - SWITCH_HEIGHT) / 2.0,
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
}

pub(crate) fn draw_link(column: &mut Column<'_>, text: &str, action: Action) {
    let top = column.y;
    let color = column.palette.secondary();
    let arrow = icon_style(11.0, color);
    let arrow_text = OPENS.to_string();
    let width = column.measure(&arrow_text, arrow).width;
    text_in_row(column, &arrow_text, arrow, column.right - width, width, top);
    text_in_row(
        column,
        text,
        style(13.0, Weight::Regular, color),
        column.left,
        column.width() - width - GAP,
        top,
    );
    column.hits.push(HitArea {
        area: row_area(column, top, ROW_HEIGHT),
        action,
    });
    column.y = top + ROW_HEIGHT;
}

pub(crate) fn row_area(column: &Column<'_>, top: f32, height: f32) -> Area {
    Area::new(
        column.left - ROW_INSET,
        top,
        column.width() + ROW_INSET * 2.0,
        height,
    )
}

pub(crate) fn text_in_row(
    column: &mut Column<'_>,
    text: &str,
    style: TextStyle,
    left: f32,
    room: f32,
    top: f32,
) {
    column.y = top + (ROW_HEIGHT - column.measure(text, style).height) / 2.0;
    column.text_at(text, style, left, Some(room.ceil()));
}

pub(crate) fn glyph_in(column: &mut Column<'_>, glyph: char, area: Area, color: Color) {
    let style = icon_style(GLYPH_SIZE, color);
    let text = glyph.to_string();
    let size = column.measure(&text, style);
    column.shapes.push(Shape::Text {
        origin: Point {
            x: area.left + (area.width - size.width) / 2.0,
            y: area.top + (area.height - size.height) / 2.0,
        },
        text,
        style,
        max_width: None,
    });
}
