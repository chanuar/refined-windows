use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_FONT_WEIGHT_SEMI_LIGHT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use refined_windows_core::scene::{Font, Size, TextMetrics, TextStyle, Weight};

const PREFERRED_FAMILY: PCWSTR = w!("Segoe UI Variable Text");
const FALLBACK_FAMILY: PCWSTR = w!("Segoe UI");
const ICONS_FAMILY: PCWSTR = w!("Segoe Fluent Icons");
const ICONS_FALLBACK_FAMILY: PCWSTR = w!("Segoe MDL2 Assets");
const CODE_FAMILY: PCWSTR = w!("Cascadia Mono");
const CODE_FALLBACK_FAMILY: PCWSTR = w!("Consolas");
const UNBOUNDED: f32 = 100_000.0;

pub(crate) struct Text {
    factory: IDWriteFactory,
    family: PCWSTR,
    icons_family: PCWSTR,
    code_family: PCWSTR,
}

pub(crate) struct LaidOutText {
    pub(crate) layout: IDWriteTextLayout,
    pub(crate) size: Size,
}

impl Text {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: creating a shared DirectWrite factory has no preconditions.
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        let family = if has_family(&factory, PREFERRED_FAMILY)? {
            PREFERRED_FAMILY
        } else {
            FALLBACK_FAMILY
        };
        let icons_family = if has_family(&factory, ICONS_FAMILY)? {
            ICONS_FAMILY
        } else {
            ICONS_FALLBACK_FAMILY
        };
        let code_family = if has_family(&factory, CODE_FAMILY)? {
            CODE_FAMILY
        } else {
            CODE_FALLBACK_FAMILY
        };
        Ok(Self {
            factory,
            family,
            icons_family,
            code_family,
        })
    }

    pub(crate) fn lay_out(
        &self,
        text: &str,
        style: TextStyle,
        max_width: Option<f32>,
    ) -> Result<LaidOutText> {
        let format = self.format(style, max_width.is_some())?;
        let content = HSTRING::from(text);
        let width = max_width.unwrap_or(UNBOUNDED);
        // SAFETY: `content` and `format` are valid for the duration of the call.
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&content, &format, width, UNBOUNDED)
        }?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out pointer owned by this frame.
        unsafe { layout.GetMetrics(&raw mut metrics) }?;
        let measured = metrics.widthIncludingTrailingWhitespace;
        Ok(LaidOutText {
            layout,
            size: Size {
                width: max_width.map_or(measured, |limit| measured.min(limit)),
                height: metrics.height,
            },
        })
    }

    fn format(&self, style: TextStyle, trimmed: bool) -> Result<IDWriteTextFormat> {
        // SAFETY: the family and locale names are static strings and the system collection is used.
        let format = unsafe {
            self.factory.CreateTextFormat(
                match style.font {
                    Font::Interface => self.family,
                    Font::Icons => self.icons_family,
                    Font::Code => self.code_family,
                },
                None,
                font_weight(style),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                w!("es-es"),
            )
        }?;
        // SAFETY: `format` was just created and is not shared.
        unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) }?;
        if trimmed {
            // SAFETY: `format` is live; the factory creates a sign that matches it.
            let sign = unsafe { self.factory.CreateEllipsisTrimmingSign(&format) }?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            // SAFETY: `trimming` outlives the call and `sign` is a live COM object.
            unsafe { format.SetTrimming(&raw const trimming, &sign) }?;
        }
        Ok(format)
    }
}

impl TextMetrics for Text {
    fn measure(&self, text: &str, style: TextStyle) -> Size {
        self.lay_out(text, style, None).map_or(
            Size {
                width: 0.0,
                height: 0.0,
            },
            |laid_out| laid_out.size,
        )
    }
}

const fn font_weight(style: TextStyle) -> DWRITE_FONT_WEIGHT {
    match style.weight {
        // The strokes of Cascadia Mono are thicker than those of the interface.
        Weight::Regular if matches!(style.font, Font::Code) => DWRITE_FONT_WEIGHT_SEMI_LIGHT,
        Weight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
        Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
    }
}

fn has_family(factory: &IDWriteFactory, family: PCWSTR) -> Result<bool> {
    let mut collection: Option<IDWriteFontCollection> = None;
    // SAFETY: `collection` is a valid out pointer owned by this frame.
    unsafe { factory.GetSystemFontCollection(&raw mut collection, false) }?;
    let Some(collection) = collection else {
        return Ok(false);
    };
    let mut index = 0;
    let mut exists = BOOL::default();
    // SAFETY: `family` is a static string and both out pointers are owned by this frame.
    unsafe { collection.FindFamilyName(family, &raw mut index, &raw mut exists) }?;
    Ok(exists.as_bool())
}
