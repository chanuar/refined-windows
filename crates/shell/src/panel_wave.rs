use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::UI::Composition::{Compositor, ContainerVisual, SpriteVisual};
use windows::core::Result;

use refined_windows_core::scene::Wave;

use crate::radial::faded;
use crate::tiles::mark_color;

const LASTS: Duration = Duration::from_millis(900);
const APART: Duration = Duration::from_millis(150);
const RINGS: u32 = 2;
/// How far from the middle each part of a ring is and how much of the color it has.
const RING: [(f32, u16); 5] = [(0.0, 0), (0.6, 4), (0.86, 34), (0.94, 20), (1.0, 0)];

/// Rings that grow from a point until they leave a panel of this size.
pub(crate) fn wave(
    compositor: &Compositor,
    wave: &Wave,
    size: Vector2,
    scale: f32,
) -> Result<ContainerVisual> {
    let center = Vector2::new(wave.center.x * scale, wave.center.y * scale);
    let far = |place: f32, whole: f32| place.max(whole - place);
    let reach = far(center.x, size.x).hypot(far(center.y, size.y));
    let rings = compositor.CreateContainerVisual()?;
    rings.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
    for place in 0..RINGS {
        let ring = ring(compositor, wave, reach)?;
        ring.SetOffset(Vector3::new(center.x - reach, center.y - reach, 0.0))?;
        grow(compositor, &ring, APART * place)?;
        rings.Children()?.InsertAtTop(&ring)?;
    }
    Ok(rings)
}

fn ring(compositor: &Compositor, wave: &Wave, reach: f32) -> Result<SpriteVisual> {
    let brush = compositor.CreateRadialGradientBrush()?;
    let stops = brush.ColorStops()?;
    for (offset, percent) in RING {
        let color = faded(mark_color(wave.color), percent);
        stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(offset, color)?)?;
    }
    let ring = compositor.CreateSpriteVisual()?;
    ring.SetBrush(&brush)?;
    ring.SetSize(Vector2::new(reach * 2.0, reach * 2.0))?;
    ring.SetCenterPoint(Vector3::new(reach, reach, 0.0))?;
    ring.SetScale(Vector3::new(0.0, 0.0, 1.0))?;
    Ok(ring)
}

fn grow(compositor: &Compositor, ring: &SpriteVisual, after: Duration) -> Result<()> {
    let easing = compositor
        .CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.6), Vector2::new(0.35, 1.0))?;
    let size = compositor.CreateVector3KeyFrameAnimation()?;
    size.InsertKeyFrameWithEasingFunction(1.0, Vector3::new(1.0, 1.0, 1.0), &easing)?;
    size.SetDuration(time_span(LASTS))?;
    size.SetDelayTime(time_span(after))?;
    let fade = compositor.CreateScalarKeyFrameAnimation()?;
    fade.InsertKeyFrame(0.4, 1.0)?;
    fade.InsertKeyFrame(1.0, 0.0)?;
    fade.SetDuration(time_span(LASTS))?;
    fade.SetDelayTime(time_span(after))?;
    ring.StartAnimation(&"Scale".into(), &size)?;
    ring.StartAnimation(&"Opacity".into(), &fade)
}

fn time_span(duration: Duration) -> TimeSpan {
    TimeSpan {
        duration: i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX),
    }
}
