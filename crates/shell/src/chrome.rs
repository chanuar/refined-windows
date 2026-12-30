use windows::UI::Color;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use refined_windows_core::scene::{self, ColorMode, ContrastColors};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub(crate) tint: Color,
    pub(crate) solid_fill: Color,
    pub(crate) border: Border,
    pub(crate) hover: D2D1_COLOR_F,
    pub(crate) focus: D2D1_COLOR_F,
    pub(crate) highlight: Color,
    pub(crate) glow: Color,
    pub(crate) rim: Color,
    pub(crate) edge: Color,
    /// The line over `edge`.
    pub(crate) edge_shadow: Color,
    pub(crate) divider: Color,
    pub(crate) shadow_opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Border {
    pub(crate) outside: D2D1_COLOR_F,
    pub(crate) inside: D2D1_COLOR_F,
    pub(crate) top: D2D1_COLOR_F,
}

const DARK: Chrome = Chrome {
    tint: Color {
        A: 204,
        R: 20,
        G: 20,
        B: 24,
    },
    solid_fill: Color {
        A: 255,
        R: 0x20,
        G: 0x20,
        B: 0x24,
    },
    border: Border {
        outside: D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.4,
        },
        inside: D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.07,
        },
        top: D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.2,
        },
    },
    hover: D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.08,
    },
    focus: D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.8,
    },
    highlight: Color {
        A: 26,
        R: 255,
        G: 255,
        B: 255,
    },
    glow: Color {
        A: 56,
        R: 255,
        G: 255,
        B: 255,
    },
    rim: Color {
        A: 180,
        R: 255,
        G: 255,
        B: 255,
    },
    edge: Color {
        A: 36,
        R: 255,
        G: 255,
        B: 255,
    },
    edge_shadow: Color {
        A: 102,
        R: 0,
        G: 0,
        B: 0,
    },
    divider: Color {
        A: 46,
        R: 255,
        G: 255,
        B: 255,
    },
    shadow_opacity: 0.45,
};

const LIGHT: Chrome = Chrome {
    tint: Color {
        A: 230,
        R: 0xF3,
        G: 0xF3,
        B: 0xF3,
    },
    solid_fill: Color {
        A: 255,
        R: 0xF0,
        G: 0xF0,
        B: 0xF2,
    },
    border: Border {
        outside: D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.12,
        },
        inside: D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.0,
        },
        top: D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.85,
        },
    },
    hover: D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.06,
    },
    focus: D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.8,
    },
    highlight: Color {
        A: 15,
        R: 0,
        G: 0,
        B: 0,
    },
    glow: Color {
        A: 28,
        R: 0,
        G: 0,
        B: 0,
    },
    rim: Color {
        A: 101,
        R: 0,
        G: 0,
        B: 0,
    },
    edge: Color {
        A: 217,
        R: 255,
        G: 255,
        B: 255,
    },
    edge_shadow: Color {
        A: 31,
        R: 0,
        G: 0,
        B: 0,
    },
    divider: Color {
        A: 36,
        R: 0,
        G: 0,
        B: 0,
    },
    shadow_opacity: 0.22,
};

const fn system(color: scene::Color, alpha: u8) -> Color {
    Color {
        A: alpha,
        R: color.red,
        G: color.green,
        B: color.blue,
    }
}

const fn painted(color: scene::Color, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.red as f32 / 255.0,
        g: color.green as f32 / 255.0,
        b: color.blue as f32 / 255.0,
        a: alpha,
    }
}

impl Chrome {
    pub(crate) const fn for_mode(mode: ColorMode) -> Self {
        match mode {
            ColorMode::Dark => DARK,
            ColorMode::Light => LIGHT,
            ColorMode::Contrast(colors) => Self::contrast(colors),
        }
    }

    const fn contrast(colors: ContrastColors) -> Self {
        let background = system(colors.background, u8::MAX);
        let line = system(colors.text, u8::MAX);
        Self {
            tint: background,
            solid_fill: background,
            border: Border {
                outside: painted(colors.text, 1.0),
                inside: painted(colors.background, 1.0),
                top: painted(colors.background, 1.0),
            },
            hover: painted(colors.accent, 0.35),
            focus: painted(colors.accent, 1.0),
            highlight: system(colors.accent, 90),
            glow: system(colors.accent, 90),
            rim: line,
            edge: line,
            edge_shadow: background,
            divider: line,
            shadow_opacity: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_mode_uses_a_light_tint_and_dark_lines() {
        let light = Chrome::for_mode(ColorMode::Light);
        let dark = Chrome::for_mode(ColorMode::Dark);
        assert!(light.tint.R > 200 && dark.tint.R < 50);
        assert!(light.solid_fill.R > 200 && dark.solid_fill.R < 50);
        for chrome in [light, dark] {
            assert!(chrome.border.outside.r < 0.5 && chrome.border.top.r > 0.5);
            assert!(chrome.border.top.a > chrome.border.inside.a);
        }
        assert_eq!((light.glow.R, light.rim.R), (0, 0));
        assert_eq!((dark.edge.R, dark.glow.R, dark.rim.R), (255, 255, 255));
    }

    #[test]
    fn high_contrast_uses_only_the_colors_of_the_theme_and_solid_lines() {
        let chrome = Chrome::for_mode(ColorMode::Contrast(ContrastColors {
            background: scene::Color::rgb(1, 2, 3),
            text: scene::Color::rgb(255, 254, 253),
            accent: scene::Color::rgb(0, 255, 0),
            on_accent: scene::Color::black(255),
            link: scene::Color::rgb(0, 0, 255),
        }));
        assert_eq!(chrome.solid_fill, system(scene::Color::rgb(1, 2, 3), 255));
        assert_eq!(chrome.edge, system(scene::Color::rgb(255, 254, 253), 255));
        assert!((chrome.border.outside.a - 1.0).abs() < f32::EPSILON);
        assert!((chrome.focus.g - 1.0).abs() < f32::EPSILON);
    }
}
