use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, ID2D1Brush, ID2D1DeviceContext, ID2D1RenderTarget,
};
use windows::core::{Interface, Result};

use refined_windows_core::scene::Area;

use crate::chrome::Border;

/// Of the radius of the corner. The light has to end before the straight sides, because the
/// middle of the border is stretched.
const LIGHT_REACHES: f32 = 0.8;

/// A line around the glass and, inside it, another one that is brighter at the top.
pub(crate) fn draw_border(
    context: &ID2D1DeviceContext,
    area: Area,
    radius: f32,
    line: f32,
    border: &Border,
) -> Result<()> {
    outline(context, area, radius, line, border.outside)?;
    let inside = Area::new(
        area.left + line,
        area.top + line,
        area.width - line * 2.0,
        area.height - line * 2.0,
    );
    let light = falling_light(context, inside.top, radius * LIGHT_REACHES, border)?;
    stroke(context, inside, radius - line, line, &light);
    Ok(())
}

pub(crate) fn outline(
    context: &ID2D1DeviceContext,
    area: Area,
    radius: f32,
    line: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    // SAFETY: `context` is drawing and the color is a local that outlives the call.
    let brush = unsafe { context.CreateSolidColorBrush(&raw const color, None) }?;
    stroke(context, area, radius, line, &brush.cast()?);
    Ok(())
}

fn falling_light(
    context: &ID2D1DeviceContext,
    top: f32,
    reach: f32,
    border: &Border,
) -> Result<ID2D1Brush> {
    let stops = [(0.0, border.top), (1.0, border.inside)]
        .map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
    let target: ID2D1RenderTarget = context.cast()?;
    // SAFETY: `context` is drawing and `stops` outlives the call.
    let stops = unsafe {
        target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    }?;
    let along = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { x: 0.0, y: top },
        endPoint: Vector2 {
            x: 0.0,
            y: top + reach.max(1.0),
        },
    };
    // SAFETY: `context` is drawing, `along` outlives the call and the stops are live.
    unsafe { context.CreateLinearGradientBrush(&raw const along, None, &stops) }?.cast()
}

fn stroke(context: &ID2D1DeviceContext, area: Area, radius: f32, line: f32, brush: &ID2D1Brush) {
    let inset = line / 2.0;
    let radius = (radius - inset).max(0.0);
    let rounded = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: area.left + inset,
            top: area.top + inset,
            right: area.left + area.width - inset,
            bottom: area.top + area.height - inset,
        },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: `context` is drawing and `rounded` outlives the call.
    unsafe { context.DrawRoundedRectangle(&raw const rounded, brush, line, None) };
}
