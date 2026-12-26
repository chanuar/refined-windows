use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::UI::Composition::Visual;
use windows::core::Result;

use refined_windows_core::autohide::SLIDE_DURATION;

use crate::glass::Glass;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slide {
    In,
    Out,
}

pub(crate) fn slide(
    glass: &Glass,
    visual: &Visual,
    distance: f32,
    direction: Slide,
    animate: bool,
) -> Result<()> {
    let offset = "Offset".into();
    let target = match direction {
        Slide::In => Vector3::new(0.0, 0.0, 0.0),
        Slide::Out => Vector3::new(0.0, distance, 0.0),
    };
    visual.StopAnimation(&offset)?;
    if !animate {
        return visual.SetOffset(target);
    }
    let compositor = &glass.compositor;
    let easing = match direction {
        Slide::In => compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.1, 0.9), Vector2::new(0.2, 1.0))?,
        Slide::Out => compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.4, 0.0), Vector2::new(1.0, 1.0))?,
    };
    let animation = compositor.CreateVector3KeyFrameAnimation()?;
    animation.InsertKeyFrameWithEasingFunction(1.0, target, &easing)?;
    animation.SetDuration(slide_time_span())?;
    visual.StartAnimation(&offset, &animation)
}

fn slide_time_span() -> TimeSpan {
    TimeSpan {
        duration: i64::try_from(SLIDE_DURATION.as_nanos() / 100).unwrap_or(i64::MAX),
    }
}
