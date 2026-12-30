use refined_windows_core::scene::{Color, ColorMode, ContrastColors, Font, TextStyle, Weight};
use refined_windows_core::usage::Level;

pub(crate) const MINT: Color = Color::rgb(0x6E, 0xE7, 0xB7);
pub(crate) const AMBER: Color = Color::rgb(0xFB, 0xBF, 0x24);
pub(crate) const RED: Color = Color::rgb(0xF8, 0x71, 0x71);
pub(crate) const AMBER_TEXT: Color = Color::rgb(0xFC, 0xD3, 0x4D);
pub(crate) const LINK: Color = Color::rgb(0x9B, 0xE7, 0xC8);

pub(crate) const MINT_ON_LIGHT: Color = Color::rgb(0x04, 0x78, 0x57);
pub(crate) const AMBER_ON_LIGHT: Color = Color::rgb(0xB4, 0x53, 0x09);
pub(crate) const RED_ON_LIGHT: Color = Color::rgb(0xDC, 0x26, 0x26);
pub(crate) const AMBER_TEXT_ON_LIGHT: Color = Color::rgb(0x92, 0x40, 0x0E);
pub(crate) const LINK_ON_LIGHT: Color = Color::rgb(0x06, 0x5F, 0x46);

pub(crate) const TRANSPARENT: Color = Color::white(0);

const TEXT_ALPHA: u8 = 255;
const SECONDARY_ALPHA: u8 = 179;
const LABEL_ALPHA: u8 = 219;
const TRACK_ALPHA: u8 = 41;
const EMPTY_CELL_ALPHA: u8 = 23;
const LIGHT_INK_PERCENT: u16 = 88;
const DIMMED_PERCENT: u16 = 55;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    ink: Color,
    ink_percent: u16,
    solid_ink: bool,
    pub(crate) mint: Color,
    pub(crate) amber: Color,
    pub(crate) red: Color,
    pub(crate) amber_text: Color,
    pub(crate) link: Color,
    pub(crate) on_accent: Color,
    /// Behind a menu that opens over other content.
    pub(crate) menu: Color,
    pub(crate) tag: Tag,
}

/// The small label that floats over the desktop with the name of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tag {
    pub(crate) fill: Color,
    pub(crate) hovered: Color,
    pub(crate) outline: Color,
    pub(crate) shine: Color,
}

impl Default for Palette {
    fn default() -> Self {
        Self::dark()
    }
}

impl Palette {
    pub(crate) const fn dark() -> Self {
        Self {
            ink: Color::white(255),
            ink_percent: 100,
            solid_ink: false,
            mint: MINT,
            amber: AMBER,
            red: RED,
            amber_text: AMBER_TEXT,
            link: LINK,
            on_accent: Color::black(255),
            menu: Color::rgb(0x24, 0x22, 0x2A),
            tag: Tag {
                fill: Color::rgb(0x1E, 0x1E, 0x23).with_alpha(250),
                hovered: Color::rgb(0x36, 0x36, 0x3D),
                outline: Color::black(102),
                shine: Color::white(31),
            },
        }
    }

    pub(crate) const fn light() -> Self {
        Self {
            ink: Color::black(255),
            ink_percent: LIGHT_INK_PERCENT,
            solid_ink: false,
            mint: MINT_ON_LIGHT,
            amber: AMBER_ON_LIGHT,
            red: RED_ON_LIGHT,
            amber_text: AMBER_TEXT_ON_LIGHT,
            link: LINK_ON_LIGHT,
            on_accent: Color::white(255),
            menu: Color::rgb(0xFF, 0xFF, 0xFF),
            tag: Tag {
                fill: Color::rgb(0xFA, 0xFA, 0xFB).with_alpha(250),
                hovered: Color::rgb(0xE9, 0xE9, 0xEC),
                outline: Color::black(31),
                shine: Color::white(0),
            },
        }
    }

    pub(crate) const fn for_mode(mode: ColorMode) -> Self {
        match mode {
            ColorMode::Dark => Self::dark(),
            ColorMode::Light => Self::light(),
            ColorMode::Contrast(colors) => Self::contrast(colors),
        }
    }

    const fn contrast(colors: ContrastColors) -> Self {
        Self {
            ink: colors.text,
            ink_percent: 100,
            solid_ink: true,
            mint: colors.accent,
            amber: colors.text,
            red: colors.text,
            amber_text: colors.text,
            link: colors.link,
            on_accent: colors.on_accent,
            menu: colors.background,
            tag: Tag {
                fill: colors.background,
                hovered: colors.background,
                outline: colors.text,
                shine: TRANSPARENT,
            },
        }
    }

    pub(crate) fn ink(&self, alpha: u8) -> Color {
        if self.solid_ink {
            return self.ink.with_alpha(alpha.saturating_mul(2));
        }
        let scaled = u16::from(alpha) * self.ink_percent / 100;
        self.ink.with_alpha(u8::try_from(scaled).unwrap_or(u8::MAX))
    }

    /// The contrast themes of Windows have no faint text.
    pub(crate) const fn has_faint_ink(&self) -> bool {
        !self.solid_ink
    }

    pub(crate) fn text(&self) -> Color {
        self.ink(TEXT_ALPHA)
    }

    pub(crate) fn secondary(&self) -> Color {
        self.ink(SECONDARY_ALPHA)
    }

    pub(crate) fn label(&self) -> Color {
        self.ink(LABEL_ALPHA)
    }

    pub(crate) const fn switch_knob(&self) -> Color {
        if self.solid_ink {
            self.on_accent
        } else {
            Color::white(u8::MAX)
        }
    }

    pub(crate) fn track(&self) -> Color {
        self.ink(TRACK_ALPHA)
    }

    pub(crate) fn empty_cell(&self) -> Color {
        self.ink(EMPTY_CELL_ALPHA)
    }

    pub(crate) const fn level(&self, level: Level) -> Color {
        match level {
            Level::Normal => self.mint,
            Level::Warning => self.amber,
            Level::Critical => self.red,
        }
    }

    pub(crate) fn contribution(&self, count: u32) -> Color {
        match count {
            0 => self.empty_cell(),
            1..5 => self.mint.with_alpha(82),
            5..15 => self.mint.with_alpha(140),
            15..30 => self.mint.with_alpha(199),
            _ => self.mint,
        }
    }
}

pub(crate) fn dimmed(color: Color, dim: bool) -> Color {
    if !dim {
        return color;
    }
    let alpha = u16::from(color.alpha) * DIMMED_PERCENT / 100;
    color.with_alpha(u8::try_from(alpha).unwrap_or(u8::MAX))
}

pub(crate) const fn style(size: f32, weight: Weight, color: Color) -> TextStyle {
    TextStyle {
        size,
        weight,
        color,
        font: Font::Interface,
    }
}

pub(crate) const fn code_style(size: f32, color: Color) -> TextStyle {
    TextStyle {
        font: Font::Code,
        ..style(size, Weight::Regular, color)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.red) + 0.7152 * channel(color.green) + 0.0722 * channel(color.blue)
    }

    fn contrast(first: Color, second: Color) -> f32 {
        let (high, low) = {
            let (a, b) = (luminance(first), luminance(second));
            if a > b { (a, b) } else { (b, a) }
        };
        (high + 0.05) / (low + 0.05)
    }

    const LIGHT_GLASS: Color = Color::rgb(0xF3, 0xF3, 0xF3);
    const DARK_GLASS: Color = Color::rgb(0x20, 0x20, 0x24);

    #[test]
    fn each_mode_picks_its_own_palette() {
        assert_eq!(Palette::for_mode(ColorMode::Dark), Palette::dark());
        assert_eq!(Palette::for_mode(ColorMode::Light), Palette::light());
        assert_eq!(Palette::default(), Palette::dark());
    }

    #[test]
    fn dark_mode_writes_white_and_light_mode_writes_black() {
        let dark = Palette::dark().text();
        let light = Palette::light().text();
        assert_eq!(
            (dark.red, dark.green, dark.blue, dark.alpha),
            (255, 255, 255, 255)
        );
        assert_eq!((light.red, light.green, light.blue), (0, 0, 0));
        assert!(light.alpha > Palette::light().secondary().alpha);
    }

    #[test]
    fn high_contrast_writes_every_text_in_the_solid_color_of_the_theme() {
        let text = Color::rgb(0xFF, 0xFE, 0x01);
        let palette = Palette::for_mode(ColorMode::Contrast(ContrastColors {
            background: Color::black(255),
            text,
            accent: Color::rgb(0, 0xFF, 0),
            on_accent: Color::rgb(1, 1, 1),
            link: Color::rgb(0, 0, 0xFF),
        }));
        assert_eq!(
            [palette.text(), palette.secondary(), palette.label()],
            [text; 3]
        );
        assert!(palette.track().alpha > Palette::dark().track().alpha);
        assert_eq!(palette.on_accent, Color::rgb(1, 1, 1));
    }

    #[test]
    fn text_on_an_accent_can_be_read_in_both_modes() {
        for palette in [Palette::dark(), Palette::light()] {
            assert!(contrast(palette.on_accent, palette.mint) >= 4.5);
        }
    }

    #[test]
    fn accents_keep_contrast_on_their_glass() {
        for accent in [MINT, AMBER, RED, AMBER_TEXT, LINK] {
            assert!(contrast(accent, DARK_GLASS) >= 3.0);
        }
        for accent in [MINT_ON_LIGHT, AMBER_ON_LIGHT, RED_ON_LIGHT] {
            assert!(contrast(accent, LIGHT_GLASS) >= 3.0);
        }
        for text in [AMBER_TEXT_ON_LIGHT, LINK_ON_LIGHT, MINT_ON_LIGHT] {
            assert!(contrast(text, LIGHT_GLASS) >= 4.5);
        }
    }
}
