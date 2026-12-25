#![expect(
    clippy::inline_always,
    reason = "the windows implement macro marks its generated conversions inline(always)"
)]

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::UI::Composition::{CompositionBrush, CompositionEffectSourceParameter, Compositor};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1ColorMatrix, D2D1_COLORMATRIX_PROP, D2D1_COLORMATRIX_PROP_ALPHA_MODE,
    D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT, D2D1_COLORMATRIX_PROP_COLOR_MATRIX,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{Error, GUID, HSTRING, Interface, PCWSTR, Result, implement};

const SOURCE_NAME: &str = "Backdrop";
const LUMINANCE_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
const PREMULTIPLIED_ALPHA: u32 = D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED.0.cast_unsigned();

pub(crate) fn saturated(
    compositor: &Compositor,
    source: &CompositionBrush,
    saturation: f32,
) -> Result<CompositionBrush> {
    let name = HSTRING::from(SOURCE_NAME);
    let effect: IGraphicsEffect = ColorMatrixEffect {
        matrix: saturation_matrix(saturation),
    }
    .into();
    let brush = compositor.CreateEffectFactory(&effect)?.CreateBrush()?;
    brush.SetSourceParameter(&name, source)?;
    brush.cast()
}

fn saturation_matrix(saturation: f32) -> [f32; 20] {
    let mut matrix = [0.0; 20];
    for (input, weight) in LUMINANCE_WEIGHTS.iter().enumerate() {
        for output in 0..3 {
            let identity = if input == output { saturation } else { 0.0 };
            matrix[input * 4 + output] = weight * (1.0 - saturation) + identity;
        }
    }
    matrix[3 * 4 + 3] = 1.0;
    matrix
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct ColorMatrixEffect {
    matrix: [f32; 20],
}

impl IGraphicsEffect_Impl for ColorMatrixEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for ColorMatrixEffect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for ColorMatrixEffect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1ColorMatrix)
    }

    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(Error::from(E_INVALIDARG))
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let value = match D2D1_COLORMATRIX_PROP(i32::try_from(index)?) {
            D2D1_COLORMATRIX_PROP_COLOR_MATRIX => PropertyValue::CreateSingleArray(&self.matrix)?,
            D2D1_COLORMATRIX_PROP_ALPHA_MODE => PropertyValue::CreateUInt32(PREMULTIPLIED_ALPHA)?,
            D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT => PropertyValue::CreateBoolean(false)?,
            _ => return Err(Error::from(E_INVALIDARG)),
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(Error::from(E_INVALIDARG));
        }
        CompositionEffectSourceParameter::Create(&HSTRING::from(SOURCE_NAME))?.cast()
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(matrix: &[f32; 20], rgb: [f32; 3]) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (output, value) in out.iter_mut().enumerate() {
            *value = (0..3)
                .map(|input| rgb[input] * matrix[input * 4 + output])
                .sum();
        }
        out
    }

    #[test]
    fn full_saturation_keeps_colors() {
        let out = apply(&saturation_matrix(1.0), [0.2, 0.5, 0.9]);
        for (got, want) in out.iter().zip([0.2, 0.5, 0.9]) {
            assert!((got - want).abs() < 1e-6);
        }
    }

    #[test]
    fn no_saturation_gives_gray() {
        let out = apply(&saturation_matrix(0.0), [1.0, 0.0, 0.0]);
        for got in out {
            assert!((got - LUMINANCE_WEIGHTS[0]).abs() < 1e-6);
        }
    }

    #[test]
    fn grays_stay_gray_at_any_saturation() {
        let out = apply(&saturation_matrix(1.6), [0.4, 0.4, 0.4]);
        for got in out {
            assert!((got - 0.4).abs() < 1e-5);
        }
    }
}
