use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionEasingFunction, CompositionObject, Compositor, ScalarKeyFrameAnimation,
};
use windows::core::{Interface, Result};

use crate::panel_visual::animations_enabled;

const SHORTEST: Duration = Duration::from_millis(1);
/// An app that opens before this does not hop.
const BEFORE_HOPS: Duration = Duration::from_millis(250);
const HOP: Duration = Duration::from_millis(720);
const HOPS: i32 = 4;

pub(crate) struct Glide<'a> {
    compositor: &'a Compositor,
    easing: CompositionEasingFunction,
    duration: TimeSpan,
}

impl<'a> Glide<'a> {
    pub(crate) fn over(compositor: &'a Compositor, duration: Duration) -> Result<Self> {
        let duration = if animations_enabled() {
            duration.max(SHORTEST)
        } else {
            SHORTEST
        };
        Ok(Self {
            compositor,
            easing: compositor
                .CreateCubicBezierEasingFunction(Vector2::new(0.22, 0.9), Vector2::new(0.3, 1.0))?
                .cast()?,
            duration: span(duration),
        })
    }

    pub(crate) fn at_once(compositor: &'a Compositor) -> Result<Self> {
        Self::over(compositor, SHORTEST)
    }

    pub(crate) fn number(&self, on: &CompositionObject, property: &str, value: f32) -> Result<()> {
        let animation = self.compositor.CreateScalarKeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &self.easing)?;
        animation.SetDuration(self.duration)?;
        on.StartAnimation(&property.into(), &animation)
    }

    pub(crate) fn vector(
        &self,
        on: &CompositionObject,
        property: &str,
        value: Vector3,
    ) -> Result<()> {
        let animation = self.compositor.CreateVector3KeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &self.easing)?;
        animation.SetDuration(self.duration)?;
        on.StartAnimation(&property.into(), &animation)
    }

    pub(crate) fn vector2(
        &self,
        on: &CompositionObject,
        property: &str,
        value: Vector2,
    ) -> Result<()> {
        let animation = self.compositor.CreateVector2KeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &self.easing)?;
        animation.SetDuration(self.duration)?;
        on.StartAnimation(&property.into(), &animation)
    }

    pub(crate) fn color(&self, on: &CompositionObject, property: &str, value: Color) -> Result<()> {
        let animation = self.compositor.CreateColorKeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &self.easing)?;
        animation.SetDuration(self.duration)?;
        on.StartAnimation(&property.into(), &animation)
    }
}

/// Goes up to `height` and back a few times, with a rest after each one.
pub(crate) fn hops(compositor: &Compositor, height: f32) -> Result<ScalarKeyFrameAnimation> {
    let rising = compositor
        .CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.7), Vector2::new(0.4, 1.0))?;
    let falling = compositor
        .CreateCubicBezierEasingFunction(Vector2::new(0.6, 0.0), Vector2::new(0.8, 0.3))?;
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(0.0, 0.0)?;
    animation.InsertKeyFrameWithEasingFunction(0.28, height, &rising)?;
    animation.InsertKeyFrameWithEasingFunction(0.56, 0.0, &falling)?;
    animation.InsertKeyFrame(1.0, 0.0)?;
    animation.SetDelayTime(span(BEFORE_HOPS))?;
    animation.SetDuration(span(HOP))?;
    animation.SetIterationCount(HOPS)?;
    Ok(animation)
}

pub(crate) fn span(duration: Duration) -> TimeSpan {
    TimeSpan {
        duration: i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX),
    }
}
