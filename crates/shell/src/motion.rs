use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::UI::Color;
use windows::UI::Composition::{CompositionEasingFunction, CompositionObject, Compositor};
use windows::core::{Interface, Result};

use crate::panel_visual::animations_enabled;

const SHORTEST: Duration = Duration::from_millis(1);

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
            duration: TimeSpan {
                duration: i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX),
            },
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

    pub(crate) fn color(&self, on: &CompositionObject, property: &str, value: Color) -> Result<()> {
        let animation = self.compositor.CreateColorKeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &self.easing)?;
        animation.SetDuration(self.duration)?;
        on.StartAnimation(&property.into(), &animation)
    }
}
