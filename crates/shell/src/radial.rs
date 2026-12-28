use windows::Foundation::Numerics::Vector2;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionColorGradientStop, CompositionMappingMode, CompositionRadialGradientBrush,
    Compositor,
};
use windows::core::Result;

const STOPS: [(f32, u16); 5] = [(0.0, 100), (0.25, 82), (0.5, 42), (0.75, 12), (1.0, 0)];

pub(crate) struct RadialBrush {
    pub(crate) brush: CompositionRadialGradientBrush,
    stops: Vec<CompositionColorGradientStop>,
}

impl RadialBrush {
    pub(crate) fn new(compositor: &Compositor, center: Color) -> Result<Self> {
        let brush = compositor.CreateRadialGradientBrush()?;
        let collection = brush.ColorStops()?;
        let mut stops = Vec::with_capacity(STOPS.len());
        for (offset, percent) in STOPS {
            let stop = compositor
                .CreateColorGradientStopWithOffsetAndColor(offset, faded(center, percent))?;
            collection.Append(&stop)?;
            stops.push(stop);
        }
        Ok(Self { brush, stops })
    }

    pub(crate) fn set_color(&self, center: Color) -> Result<()> {
        for (stop, (_, percent)) in self.stops.iter().zip(STOPS) {
            stop.SetColor(faded(center, percent))?;
        }
        Ok(())
    }

    pub(crate) fn set_absolute_radius(&self, radius: f32) -> Result<()> {
        self.brush
            .SetMappingMode(CompositionMappingMode::Absolute)?;
        self.brush.SetEllipseRadius(Vector2::new(radius, radius))
    }
}

pub(crate) fn faded(color: Color, percent: u16) -> Color {
    Color {
        A: u8::try_from(u16::from(color.A) * percent / 100).unwrap_or(u8::MAX),
        ..color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_fades_evenly_to_nothing() {
        assert!(
            STOPS
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 > pair[1].1)
        );
        let center = Color {
            A: 180,
            R: 255,
            G: 255,
            B: 255,
        };
        assert_eq!(faded(center, 100), center);
        assert_eq!(faded(center, 0).A, 0);
        assert_eq!(faded(center, 0).R, 255);
    }
}
