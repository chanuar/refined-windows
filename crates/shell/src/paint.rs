use std::f32::consts::{FRAC_PI_2, TAU};

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_FLAT,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_CUSTOM, D2D1_DASH_STYLE_SOLID,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    ID2D1DeviceContext, ID2D1Factory, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::core::Result;

use refined_windows_core::scene::{Color, Point, Scene, Shape, TextStyle};

use crate::text::Text;

const DASH_PATTERN: [f32; 2] = [1.0, 1.0];

pub(crate) struct Painter<'a> {
    context: &'a ID2D1DeviceContext,
    factory: ID2D1Factory,
    round: ID2D1StrokeStyle,
    dashed: ID2D1StrokeStyle,
    text: &'a Text,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(context: &'a ID2D1DeviceContext, text: &'a Text) -> Result<Self> {
        // SAFETY: `context` is a live device context.
        let factory = unsafe { context.GetFactory() }?;
        Ok(Self {
            round: stroke_style(&factory, false)?,
            dashed: stroke_style(&factory, true)?,
            factory,
            context,
            text,
        })
    }

    pub(crate) fn paint(&self, scene: &Scene, origin: Point) -> Result<()> {
        for shape in &scene.shapes {
            self.paint_shape(shape, origin)?;
        }
        Ok(())
    }

    fn paint_shape(&self, shape: &Shape, origin: Point) -> Result<()> {
        match shape {
            Shape::Text {
                origin: at,
                text,
                style,
                max_width,
            } => self.text_at(shift(*at, origin), text, *style, *max_width),
            Shape::Ring {
                center,
                radius,
                stroke,
                fraction,
                color,
                track,
                dashed_track,
            } => {
                let center = shift(*center, origin);
                let style = if *dashed_track {
                    &self.dashed
                } else {
                    &self.round
                };
                self.outline(center, *radius, *stroke, *track, Some(style))?;
                self.arc(center, *radius, *stroke, *fraction, *color)
            }
            Shape::Circle {
                center,
                radius,
                fill,
            } => {
                let brush = self.brush(*fill)?;
                let ellipse = ellipse(shift(*center, origin), *radius);
                // SAFETY: the context is drawing, `ellipse` outlives the call and the brush is live.
                unsafe { self.context.FillEllipse(&raw const ellipse, &brush) };
                Ok(())
            }
            Shape::CircleOutline {
                center,
                radius,
                stroke,
                color,
            } => self.outline(shift(*center, origin), *radius, *stroke, *color, None),
            Shape::Line {
                from,
                to,
                stroke,
                color,
            } => {
                let brush = self.brush(*color)?;
                // SAFETY: the context is drawing and the brush and stroke style are live.
                unsafe {
                    self.context.DrawLine(
                        point(shift(*from, origin)),
                        point(shift(*to, origin)),
                        &brush,
                        *stroke,
                        &self.round,
                    );
                }
                Ok(())
            }
            Shape::Box { area, radius, fill } => {
                let brush = self.brush(*fill)?;
                let left = area.left + origin.x;
                let top = area.top + origin.y;
                let rounded = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left,
                        top,
                        right: left + area.width,
                        bottom: top + area.height,
                    },
                    radiusX: *radius,
                    radiusY: *radius,
                };
                // SAFETY: the context is drawing, `rounded` outlives the call and the brush is live.
                unsafe {
                    self.context
                        .FillRoundedRectangle(&raw const rounded, &brush);
                };
                Ok(())
            }
        }
    }

    fn text_at(
        &self,
        at: Point,
        text: &str,
        style: TextStyle,
        max_width: Option<f32>,
    ) -> Result<()> {
        let laid_out = self.text.lay_out(text, style, max_width)?;
        let brush = self.brush(style.color)?;
        // SAFETY: the context is drawing and the layout and brush are live COM objects.
        unsafe {
            self.context.DrawTextLayout(
                point(at),
                &laid_out.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }

    fn outline(
        &self,
        center: Point,
        radius: f32,
        stroke: f32,
        color: Color,
        style: Option<&ID2D1StrokeStyle>,
    ) -> Result<()> {
        let brush = self.brush(color)?;
        let ellipse = ellipse(center, radius);
        // SAFETY: the context is drawing, `ellipse` outlives the call and the brush is live.
        unsafe {
            self.context
                .DrawEllipse(&raw const ellipse, &brush, stroke, style);
        };
        Ok(())
    }

    fn arc(
        &self,
        center: Point,
        radius: f32,
        stroke: f32,
        fraction: f32,
        color: Color,
    ) -> Result<()> {
        let fraction = fraction.clamp(0.0, 1.0);
        if fraction <= 0.0 {
            return Ok(());
        }
        if fraction >= 1.0 {
            return self.outline(center, radius, stroke, color, Some(&self.round));
        }
        let start = on_circle(center, radius, -FRAC_PI_2);
        let end = on_circle(center, radius, -FRAC_PI_2 + TAU * fraction);
        // SAFETY: the factory is live; the geometry is used only within this call.
        let geometry = unsafe { self.factory.CreatePathGeometry() }?;
        // SAFETY: a new path geometry can be opened once.
        let sink = unsafe { geometry.Open() }?;
        let segment = D2D1_ARC_SEGMENT {
            point: point(end),
            size: D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if fraction > 0.5 {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        };
        // SAFETY: the sink is open and no figure is in progress.
        unsafe { sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_HOLLOW) };
        // SAFETY: a figure is in progress and `segment` outlives the call.
        unsafe { sink.AddArc(&raw const segment) };
        // SAFETY: the figure begun above is still in progress.
        unsafe { sink.EndFigure(D2D1_FIGURE_END_OPEN) };
        // SAFETY: the sink is open and every figure is ended.
        unsafe { sink.Close() }?;
        let brush = self.brush(color)?;
        // SAFETY: the context is drawing and the geometry, brush and stroke style are live.
        unsafe {
            self.context
                .DrawGeometry(&geometry, &brush, stroke, &self.round);
        };
        Ok(())
    }

    fn brush(&self, color: Color) -> Result<ID2D1SolidColorBrush> {
        let color = d2d_color(color);
        // SAFETY: the context is live and the color is a local that outlives the call.
        unsafe { self.context.CreateSolidColorBrush(&raw const color, None) }
    }
}

pub(crate) fn d2d_color(color: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(color.red) / 255.0,
        g: f32::from(color.green) / 255.0,
        b: f32::from(color.blue) / 255.0,
        a: f32::from(color.alpha) / 255.0,
    }
}

fn stroke_style(factory: &ID2D1Factory, dashed: bool) -> Result<ID2D1StrokeStyle> {
    let properties = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: if dashed {
            D2D1_CAP_STYLE_FLAT
        } else {
            D2D1_CAP_STYLE_ROUND
        },
        endCap: if dashed {
            D2D1_CAP_STYLE_FLAT
        } else {
            D2D1_CAP_STYLE_ROUND
        },
        dashCap: D2D1_CAP_STYLE_FLAT,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: if dashed {
            D2D1_DASH_STYLE_CUSTOM
        } else {
            D2D1_DASH_STYLE_SOLID
        },
        dashOffset: 0.0,
    };
    let pattern: Option<&[f32]> = dashed.then_some(&DASH_PATTERN);
    // SAFETY: `properties` and the dash slice outlive the call.
    unsafe { factory.CreateStrokeStyle(&raw const properties, pattern) }
}

const fn shift(at: Point, by: Point) -> Point {
    Point {
        x: at.x + by.x,
        y: at.y + by.y,
    }
}

const fn point(at: Point) -> Vector2 {
    Vector2 { x: at.x, y: at.y }
}

const fn ellipse(center: Point, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: point(center),
        radiusX: radius,
        radiusY: radius,
    }
}

fn on_circle(center: Point, radius: f32, angle: f32) -> Point {
    Point {
        x: center.x + radius * angle.cos(),
        y: center.y + radius * angle.sin(),
    }
}
