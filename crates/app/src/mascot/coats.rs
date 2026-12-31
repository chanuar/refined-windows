use refined_windows_core::scene::Color;

use super::canvas::hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pattern {
    Plain,
    Tabby,
    Tuxedo,
    Points,
    Calico,
}

/// The colors of the fur of an animal.
#[derive(Debug, Clone, Copy)]
pub(super) struct Coat {
    pub(super) pattern: Pattern,
    pub(super) light: Color,
    pub(super) base: Color,
    pub(super) dark: Color,
    pub(super) marks: Color,
    pub(super) other_marks: Color,
    pub(super) white: Option<Color>,
    pub(super) white_shade: Option<Color>,
    pub(super) inner_ear: Color,
    pub(super) tail: Option<Color>,
    /// Dark fur needs an edge to be seen over dark glass.
    pub(super) edge: Option<Color>,
    pub(super) ink: Color,
    pub(super) iris: Option<Color>,
    /// Closed eyes over dark fur.
    pub(super) line: Option<Color>,
    pub(super) brow: Option<Color>,
    pub(super) nose: Color,
    pub(super) mouth: Option<Color>,
    pub(super) whiskers: Option<Color>,
}

const NONE: Color = hex(0);

const PLAIN: Coat = Coat {
    pattern: Pattern::Plain,
    light: NONE,
    base: NONE,
    dark: NONE,
    marks: NONE,
    other_marks: NONE,
    white: None,
    white_shade: None,
    inner_ear: NONE,
    tail: None,
    edge: None,
    ink: NONE,
    iris: None,
    line: None,
    brow: None,
    nose: hex(0x00e2_757a),
    mouth: None,
    whiskers: None,
};

pub(super) const CATS: [Coat; 6] = [
    Coat {
        pattern: Pattern::Tabby,
        light: hex(0x00ff_c27a),
        base: hex(0x00f9_9a42),
        dark: hex(0x00d0_6a22),
        marks: hex(0x00d8_671f),
        white: Some(hex(0x00ff_f3df)),
        ink: hex(0x003a_170c),
        inner_ear: hex(0x00e0_7f45),
        ..PLAIN
    },
    Coat {
        pattern: Pattern::Tuxedo,
        light: hex(0x005d_5973),
        base: hex(0x0042_3e54),
        dark: hex(0x002b_2838),
        white_shade: Some(hex(0x00a9_a6bd)),
        white: Some(hex(0x00ff_ffff)),
        iris: Some(hex(0x00ff_e08a)),
        ink: hex(0x0015_121d),
        inner_ear: hex(0x008d_6b7c),
        edge: Some(hex(0x007d_7898)),
        line: Some(hex(0x00f3_effa)),
        whiskers: Some(hex(0x00ff_ffff).with_alpha(160)),
        ..PLAIN
    },
    Coat {
        pattern: Pattern::Points,
        light: hex(0x00ff_faf0),
        base: hex(0x00f6_e6cd),
        dark: hex(0x00cd_aa84),
        marks: hex(0x0066_473d),
        iris: Some(hex(0x00a5_dcff)),
        ink: hex(0x0023_150f),
        inner_ear: hex(0x008d_6658),
        tail: Some(hex(0x0066_473d)),
        nose: hex(0x002f_1d18),
        line: Some(hex(0x00ff_f0dc)),
        mouth: Some(hex(0x00ff_e7d2)),
        whiskers: Some(hex(0x00ff_ffff).with_alpha(160)),
        ..PLAIN
    },
    Coat {
        pattern: Pattern::Calico,
        light: hex(0x00ff_ffff),
        base: hex(0x00ff_f8ee),
        dark: hex(0x00d9_c6b4),
        marks: hex(0x00f5_9a45),
        other_marks: hex(0x004a_4152),
        white: Some(hex(0x00ff_ffff)),
        ink: hex(0x0024_1a1c),
        inner_ear: hex(0x00c9_8a78),
        iris: Some(hex(0x00ff_e2a0)),
        ..PLAIN
    },
    Coat {
        light: hex(0x00b9_c5db),
        base: hex(0x008f_9ebc),
        dark: hex(0x005f_6d8e),
        ink: hex(0x001b_2134),
        inner_ear: hex(0x006f_7ea0),
        nose: hex(0x00c4_697a),
        ..PLAIN
    },
    Coat {
        pattern: Pattern::Tabby,
        light: hex(0x00d0_bd9f),
        base: hex(0x00ab_9678),
        dark: hex(0x007a_6650),
        marks: hex(0x005c_4b3c),
        white: Some(hex(0x00ff_f6e6)),
        ink: hex(0x0023_1a14),
        inner_ear: hex(0x0080_6a55),
        ..PLAIN
    },
];

pub(super) const FOXES: [Coat; 4] = [
    Coat {
        light: hex(0x00ff_a45c),
        base: hex(0x00f9_742c),
        dark: hex(0x00cb_4a14),
        marks: hex(0x004a_2530),
        white: Some(hex(0x00ff_f6ea)),
        ink: hex(0x0033_121a),
        inner_ear: hex(0x00ff_d0b8),
        nose: hex(0x0033_121a),
        ..PLAIN
    },
    Coat {
        light: hex(0x00ff_ffff),
        base: hex(0x00e9_f1fd),
        dark: hex(0x00a9_bcdc),
        marks: hex(0x008f_a6cb),
        white: Some(hex(0x00ff_ffff)),
        ink: hex(0x0022_304f),
        inner_ear: hex(0x00ff_c9cf),
        nose: hex(0x0022_304f),
        ..PLAIN
    },
    Coat {
        light: hex(0x007a_82a6),
        base: hex(0x0056_5d7e),
        dark: hex(0x0038_3d57),
        marks: hex(0x002b_2e44),
        white: Some(hex(0x00e8_ecf8)),
        ink: hex(0x0017_1a2a),
        inner_ear: hex(0x00a7_a1c0),
        nose: hex(0x0017_1a2a),
        edge: Some(hex(0x008a_92b8)),
        iris: Some(hex(0x00ff_e79a)),
        line: Some(hex(0x00f0_f3fd)),
        ..PLAIN
    },
    Coat {
        light: hex(0x00ff_e08f),
        base: hex(0x00f7_bb4b),
        dark: hex(0x00c7_8322),
        marks: hex(0x007a_4a22),
        white: Some(hex(0x00ff_faec)),
        ink: hex(0x003a_230c),
        inner_ear: hex(0x00ff_e5c2),
        nose: hex(0x003a_230c),
        ..PLAIN
    },
];
