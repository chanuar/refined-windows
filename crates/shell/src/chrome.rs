use windows::UI::Color;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use refined_windows_core::scene::ColorMode;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub(crate) tint: Color,
    pub(crate) solid_fill: Color,
    pub(crate) border: D2D1_COLOR_F,
    pub(crate) hover: D2D1_COLOR_F,
    pub(crate) focus: D2D1_COLOR_F,
    pub(crate) highlight: Color,
    pub(crate) glow: Color,
    pub(crate) rim: Color,
    pub(crate) edge: Color,
    pub(crate) divider: Color,
    pub(crate) shadow_opacity: f32,
}

const DARK: Chrome = Chrome {
    tint: Color {
        A: 166,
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
    border: D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.12,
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
        A: 26,
        R: 255,
        G: 255,
        B: 255,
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
        A: 204,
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
    border: D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.10,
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
        A: 20,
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

impl Chrome {
    pub(crate) const fn for_mode(mode: ColorMode) -> Self {
        match mode {
            ColorMode::Dark => DARK,
            ColorMode::Light => LIGHT,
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
        assert!(light.border.r < 0.5 && dark.border.r > 0.5);
        assert_eq!((light.edge.R, light.glow.R, light.rim.R), (0, 0, 0));
        assert_eq!((dark.edge.R, dark.glow.R, dark.rim.R), (255, 255, 255));
    }
}
