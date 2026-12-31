use std::mem::ManuallyDrop;

use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_CAP_STYLE_ROUND,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_STROKE_STYLE_PROPERTIES, ID2D1Brush,
    ID2D1DeviceContext, ID2D1Factory, ID2D1GradientStopCollection, ID2D1PathGeometry,
    ID2D1RenderTarget, ID2D1StrokeStyle,
};
use windows::core::{Interface, Result};

use refined_windows_core::figure::{Contour, Mark, Paint, Placement, Segment, Stop};
use refined_windows_core::scene::{Point, Size};

use crate::paint::d2d_color;

const EVERYWHERE: D2D_RECT_F = D2D_RECT_F {
    left: f32::MIN,
    top: f32::MIN,
    right: f32::MAX,
    bottom: f32::MAX,
};

/// Paints the figures that are made of curves.
pub(crate) struct MarkPainter<'a> {
    context: &'a ID2D1DeviceContext,
    factory: ID2D1Factory,
    round: ID2D1StrokeStyle,
}

impl<'a> MarkPainter<'a> {
    pub(crate) fn new(context: &'a ID2D1DeviceContext) -> Result<Self> {
        // SAFETY: `context` is a live device context.
        let factory = unsafe { context.GetFactory() }?;
        let round = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..D2D1_STROKE_STYLE_PROPERTIES::default()
        };
        Ok(Self {
            // SAFETY: `round` outlives the call and has no dashes.
            round: unsafe { factory.CreateStrokeStyle(&raw const round, None) }?,
            factory,
            context,
        })
    }

    /// Paints from `corner`, and nothing beyond `size`.
    pub(crate) fn paint_at(&self, marks: &[Mark], corner: Point, size: Size) -> Result<()> {
        let mut before = Matrix3x2::default();
        // SAFETY: `before` is a valid out pointer.
        unsafe { self.context.GetTransform(&raw mut before) };
        let moved = Matrix3x2::translation(corner.x, corner.y) * before;
        // SAFETY: the context is drawing and `moved` outlives the call.
        unsafe { self.context.SetTransform(&raw const moved) };
        let edge = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size.width,
            bottom: size.height,
        };
        // SAFETY: the context is drawing and `edge` outlives the call.
        unsafe {
            self.context
                .PushAxisAlignedClip(&raw const edge, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let painted = self.paint(marks);
        // SAFETY: pairs with the clip pushed above, whatever happened in between.
        unsafe { self.context.PopAxisAlignedClip() };
        // SAFETY: the context is drawing and `before` outlives the call.
        unsafe { self.context.SetTransform(&raw const before) };
        painted
    }

    fn paint(&self, marks: &[Mark]) -> Result<()> {
        marks.iter().try_for_each(|mark| match mark {
            Mark::Fill { contours, paint } => {
                let shape = self.geometry(contours)?;
                let brush = self.brush(paint)?;
                // SAFETY: the context is drawing and the geometry and the brush are live.
                unsafe { self.context.FillGeometry(&shape, &brush, None) };
                Ok(())
            }
            Mark::Stroke {
                contours,
                width,
                color,
            } => {
                let shape = self.geometry(contours)?;
                let brush = self.brush(&Paint::Solid(*color))?;
                // SAFETY: the context is drawing, and the geometry, the brush and the style are
                // live.
                unsafe {
                    self.context
                        .DrawGeometry(&shape, &brush, *width, &self.round);
                };
                Ok(())
            }
            Mark::Clipped { contours, marks } => self.clipped(contours, marks),
        })
    }

    fn clipped(&self, contours: &[Contour], marks: &[Mark]) -> Result<()> {
        let mask = self.geometry(contours)?;
        let mut layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: EVERYWHERE,
            geometricMask: ManuallyDrop::new(Some(mask.cast()?)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        // SAFETY: the context is drawing and `layer`, with its mask, outlives the call.
        unsafe { self.context.PushLayer(&raw const layer, None) };
        let painted = self.paint(marks);
        // SAFETY: pairs with the layer pushed above, whatever happened in between.
        unsafe { self.context.PopLayer() };
        // SAFETY: the mask is dropped once, here, and `layer` is not used afterwards.
        unsafe { ManuallyDrop::drop(&mut layer.geometricMask) };
        painted
    }

    fn geometry(&self, contours: &[Contour]) -> Result<ID2D1PathGeometry> {
        // SAFETY: the factory is live.
        let geometry = unsafe { self.factory.CreatePathGeometry() }?;
        // SAFETY: a new path geometry can be opened once.
        let sink = unsafe { geometry.Open() }?;
        // SAFETY: the sink is open and has no figures yet.
        unsafe { sink.SetFillMode(D2D1_FILL_MODE_WINDING) };
        for contour in contours {
            // SAFETY: the sink is open and no figure is in progress.
            unsafe { sink.BeginFigure(vector(contour.start), D2D1_FIGURE_BEGIN_FILLED) };
            for segment in &contour.segments {
                match *segment {
                    // SAFETY: a figure is in progress.
                    Segment::Line(to) => unsafe { sink.AddLine(vector(to)) },
                    Segment::Curve(first, second, to) => {
                        let curve = D2D1_BEZIER_SEGMENT {
                            point1: vector(first),
                            point2: vector(second),
                            point3: vector(to),
                        };
                        // SAFETY: a figure is in progress and `curve` outlives the call.
                        unsafe { sink.AddBezier(&raw const curve) };
                    }
                }
            }
            let end = if contour.is_closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            };
            // SAFETY: the figure begun above is still in progress.
            unsafe { sink.EndFigure(end) };
        }
        // SAFETY: the sink is open and every figure is ended.
        unsafe { sink.Close() }?;
        Ok(geometry)
    }

    fn brush(&self, paint: &Paint) -> Result<ID2D1Brush> {
        match paint {
            Paint::Solid(color) => {
                let color = d2d_color(*color);
                // SAFETY: the context is live and the color outlives the call.
                unsafe { self.context.CreateSolidColorBrush(&raw const color, None) }?.cast()
            }
            Paint::Linear { from, to, stops } => {
                let along = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: vector(*from),
                    endPoint: vector(*to),
                };
                let stops = self.stops(stops)?;
                // SAFETY: the context and the stops are live and `along` outlives the call.
                unsafe {
                    self.context
                        .CreateLinearGradientBrush(&raw const along, None, &stops)
                }?
                .cast()
            }
            Paint::Radial { circle, stops } => {
                let around = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    radiusX: 1.0,
                    radiusY: 1.0,
                    ..D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES::default()
                };
                let stops = self.stops(stops)?;
                // SAFETY: the context and the stops are live and `around` outlives the call.
                let brush = unsafe {
                    self.context
                        .CreateRadialGradientBrush(&raw const around, None, &stops)
                }?;
                let placed = matrix(*circle);
                // SAFETY: the brush is live and `placed` outlives the call.
                unsafe { brush.SetTransform(&raw const placed) };
                brush.cast()
            }
        }
    }

    fn stops(&self, stops: &[Stop]) -> Result<ID2D1GradientStopCollection> {
        let stops: Vec<D2D1_GRADIENT_STOP> = stops
            .iter()
            .map(|stop| D2D1_GRADIENT_STOP {
                position: stop.at,
                color: d2d_color(stop.color),
            })
            .collect();
        let target: ID2D1RenderTarget = self.context.cast()?;
        // SAFETY: the context is live and `stops` outlives the call.
        unsafe {
            target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        }
    }
}

const fn vector(at: Point) -> Vector2 {
    Vector2 { x: at.x, y: at.y }
}

const fn matrix(placement: Placement) -> Matrix3x2 {
    Matrix3x2 {
        m11: placement.right.x,
        m12: placement.right.y,
        m21: placement.down.x,
        m22: placement.down.y,
        m31: placement.origin.x,
        m32: placement.origin.y,
    }
}
