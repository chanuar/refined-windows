use refined_windows_core::scene::{Color, Font, TextStyle, Weight};
use refined_windows_core::usage::Level;

pub(crate) const MINT: Color = Color::rgb(0x6E, 0xE7, 0xB7);
pub(crate) const AMBER: Color = Color::rgb(0xFB, 0xBF, 0x24);
pub(crate) const RED: Color = Color::rgb(0xF8, 0x71, 0x71);
pub(crate) const AMBER_TEXT: Color = Color::rgb(0xFC, 0xD3, 0x4D);
pub(crate) const TEXT: Color = Color::white(255);
pub(crate) const SECONDARY: Color = Color::white(179);
pub(crate) const TRACK: Color = Color::white(41);
pub(crate) const EMPTY_CELL: Color = Color::white(23);
pub(crate) const TRANSPARENT: Color = Color::white(0);

const DIMMED_PERCENT: u16 = 55;

pub(crate) const fn level_color(level: Level) -> Color {
    match level {
        Level::Normal => MINT,
        Level::Warning => AMBER,
        Level::Critical => RED,
    }
}

pub(crate) fn dimmed(color: Color, dim: bool) -> Color {
    if !dim {
        return color;
    }
    let alpha = u16::from(color.alpha) * DIMMED_PERCENT / 100;
    color.with_alpha(u8::try_from(alpha).unwrap_or(u8::MAX))
}

pub(crate) fn contribution_color(count: u32) -> Color {
    match count {
        0 => EMPTY_CELL,
        1..5 => MINT.with_alpha(82),
        5..15 => MINT.with_alpha(140),
        15..30 => MINT.with_alpha(199),
        _ => MINT,
    }
}

pub(crate) const fn style(size: f32, weight: Weight, color: Color) -> TextStyle {
    TextStyle {
        size,
        weight,
        color,
        font: Font::Interface,
    }
}

pub(crate) const fn icon_style(size: f32, color: Color) -> TextStyle {
    TextStyle {
        size,
        weight: Weight::Regular,
        color,
        font: Font::Icons,
    }
}
