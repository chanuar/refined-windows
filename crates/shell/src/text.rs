use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const PREFERRED_FAMILY: PCWSTR = w!("Segoe UI Variable Text");
const FALLBACK_FAMILY: PCWSTR = w!("Segoe UI");
const LABEL_SIZE_AT_STANDARD_DPI: f32 = 13.0;
const STANDARD_DPI: f32 = 96.0;

pub(crate) struct Text {
    factory: IDWriteFactory,
    family: PCWSTR,
}

pub(crate) struct LaidOutLabel {
    pub(crate) layout: IDWriteTextLayout,
    pub(crate) width: f32,
    pub(crate) height: f32,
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
        Ok(Self { factory, family })
    }

    pub(crate) fn label_width_in_dips(&self, label: &str) -> Result<f32> {
        Ok(self.lay_out(label, STANDARD_DPI)?.width)
    }

    pub(crate) fn lay_out(&self, label: &str, dpi: f32) -> Result<LaidOutLabel> {
        let format = self.label_format(dpi)?;
        let text = HSTRING::from(label);
        // SAFETY: `text` and `format` are valid for the duration of the call.
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&text, &format, f32::MAX, f32::MAX)
        }?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out pointer owned by this frame.
        unsafe { layout.GetMetrics(&raw mut metrics) }?;
        Ok(LaidOutLabel {
            layout,
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
        })
    }

    fn label_format(&self, dpi: f32) -> Result<IDWriteTextFormat> {
        let size = LABEL_SIZE_AT_STANDARD_DPI * dpi / STANDARD_DPI;
        // SAFETY: the family and locale names are static strings and the system collection is used.
        let format = unsafe {
            self.factory.CreateTextFormat(
                self.family,
                None,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
        }?;
        // SAFETY: `format` was just created and is not shared.
        unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) }?;
        Ok(format)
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
