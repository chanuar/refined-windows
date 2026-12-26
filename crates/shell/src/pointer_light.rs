use std::time::{Duration, Instant};

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::{
    CompositionObject, CompositionRoundedRectangleGeometry, CompositionSpriteShape, Compositor,
    ContainerVisual, ShapeVisual, SpriteVisual,
};
use windows::core::{Interface, Result};

use crate::glass::Glass;
use crate::motion::Glide;
use crate::radial::RadialBrush;

const RADIUS_DIPS: f32 = 60.0;
const RIM_REACH_DIPS: f32 = 96.0;
const FOLLOW: Duration = Duration::from_millis(80);
const APPEAR: Duration = Duration::from_millis(150);
const FADE: Duration = Duration::from_millis(200);

pub(crate) struct PointerLight {
    visual: ContainerVisual,
    glow: SpriteVisual,
    rim: Rim,
    radius: f32,
    aimed_at: Option<Vector2>,
    left_at: Option<Instant>,
}

pub(crate) enum Rim {
    Edges { top: Edge, bottom: Edge },
    Outline(Outline),
}

pub(crate) struct Edge {
    line: ContainerVisual,
    shine: SpriteVisual,
}

pub(crate) struct Outline {
    visual: ShapeVisual,
    geometry: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    brush: RadialBrush,
}

impl PointerLight {
    pub(crate) fn along_edges(glass: &Glass) -> Result<Self> {
        let rim = Rim::Edges {
            top: Edge::new(glass)?,
            bottom: Edge::new(glass)?,
        };
        Self::with_rim(glass, rim)
    }

    pub(crate) fn along_outline(glass: &Glass) -> Result<Self> {
        Self::with_rim(glass, Rim::Outline(Outline::new(glass)?))
    }

    fn with_rim(glass: &Glass, rim: Rim) -> Result<Self> {
        let compositor = &glass.compositor;
        let visual = compositor.CreateContainerVisual()?;
        let glow = compositor.CreateSpriteVisual()?;
        glow.SetBrush(&glass.glow.brush)?;
        glow.SetOpacity(0.0)?;
        let children = visual.Children()?;
        children.InsertAtTop(&glow)?;
        match &rim {
            Rim::Edges { top, bottom } => {
                children.InsertAtTop(&top.line)?;
                children.InsertAtTop(&bottom.line)?;
            }
            Rim::Outline(outline) => children.InsertAtTop(&outline.visual)?,
        }
        Ok(Self {
            visual,
            glow,
            rim,
            radius: 0.0,
            aimed_at: None,
            left_at: None,
        })
    }

    pub(crate) const fn visual(&self) -> &ContainerVisual {
        &self.visual
    }

    pub(crate) fn resize(&mut self, glass: &Glass, size: Vector2, scale: f32) -> Result<()> {
        let compositor = &glass.compositor;
        self.radius = RADIUS_DIPS * scale;
        let reach = RIM_REACH_DIPS * scale;
        let thickness = scale.round().max(1.0);
        self.glow
            .SetSize(Vector2::new(self.radius * 2.0, self.radius * 2.0))?;
        match &self.rim {
            Rim::Edges { top, bottom } => {
                let line = Vector2::new(size.x, thickness);
                top.place(compositor, &self.glow, line, 0.0, reach)?;
                bottom.place(compositor, &self.glow, line, size.y - thickness, reach)
            }
            Rim::Outline(outline) => outline.resize(glass, &self.glow, size, thickness, reach),
        }
    }

    pub(crate) fn darken(&mut self) -> Result<()> {
        self.aimed_at = None;
        self.left_at = None;
        self.glow.StopAnimation(&"Opacity".into())?;
        self.glow.SetOpacity(0.0)
    }

    pub(crate) fn aim(&mut self, glass: &Glass, target: Option<Vector2>) -> Result<()> {
        if target == self.aimed_at {
            return Ok(());
        }
        let was_lit = self.aimed_at.is_some();
        self.aimed_at = target;
        let glow: CompositionObject = self.glow.cast()?;
        let compositor = &glass.compositor;
        let Some(target) = target else {
            self.left_at = Some(Instant::now());
            return Glide::over(compositor, FADE)?.number(&glow, "Opacity", 0.0);
        };
        let offset = Vector3::new(target.x - self.radius, target.y - self.radius, 0.0);
        let still_fading = self.left_at.is_some_and(|left| left.elapsed() < FADE);
        if was_lit || still_fading {
            Glide::over(compositor, FOLLOW)?.vector(&glow, "Offset", offset)?;
        } else {
            self.glow.StopAnimation(&"Offset".into())?;
            self.glow.SetOffset(offset)?;
        }
        if was_lit {
            return Ok(());
        }
        Glide::over(compositor, APPEAR)?.number(&glow, "Opacity", 1.0)
    }
}

impl Edge {
    fn new(glass: &Glass) -> Result<Self> {
        let compositor = &glass.compositor;
        let line = compositor.CreateContainerVisual()?;
        line.SetClip(&compositor.CreateInsetClip()?)?;
        let shine = compositor.CreateSpriteVisual()?;
        shine.SetBrush(&glass.rim.brush)?;
        line.Children()?.InsertAtTop(&shine)?;
        Ok(Self { line, shine })
    }

    fn place(
        &self,
        compositor: &Compositor,
        glow: &SpriteVisual,
        size: Vector2,
        top: f32,
        reach: f32,
    ) -> Result<()> {
        self.line.SetSize(size)?;
        self.line.SetOffset(Vector3::new(0.0, top, 0.0))?;
        self.shine.SetSize(Vector2::new(reach * 2.0, reach * 2.0))?;
        follow(
            compositor,
            glow,
            &self.shine.cast()?,
            "Offset",
            &format!(
                "Vector3(glow.Offset.X + glow.Size.X / 2 - {reach:.1}, \
                 glow.Offset.Y + glow.Size.Y / 2 - {:.1}, 0)",
                reach + top
            ),
        )?;
        follow_opacity(compositor, glow, &self.shine.cast()?)
    }
}

impl Outline {
    fn new(glass: &Glass) -> Result<Self> {
        let compositor = &glass.compositor;
        let visual = compositor.CreateShapeVisual()?;
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
        let brush = RadialBrush::new(compositor, glass.chrome().rim)?;
        shape.SetStrokeBrush(&brush.brush)?;
        visual.Shapes()?.Append(&shape)?;
        Ok(Self {
            visual,
            geometry,
            shape,
            brush,
        })
    }

    fn resize(
        &self,
        glass: &Glass,
        glow: &SpriteVisual,
        size: Vector2,
        thickness: f32,
        reach: f32,
    ) -> Result<()> {
        let inset = thickness / 2.0;
        let corner = (size.y / 2.0 - inset).max(0.0);
        self.visual.SetSize(size)?;
        self.geometry.SetOffset(Vector2::new(inset, inset))?;
        self.geometry
            .SetSize(Vector2::new(size.x - thickness, size.y - thickness))?;
        self.geometry
            .SetCornerRadius(Vector2::new(corner, corner))?;
        self.shape.SetStrokeThickness(thickness)?;
        self.brush.set_color(glass.chrome().rim)?;
        self.brush.set_absolute_radius(reach)?;
        follow(
            &glass.compositor,
            glow,
            &self.brush.brush.cast()?,
            "EllipseCenter",
            "Vector2(glow.Offset.X + glow.Size.X / 2, glow.Offset.Y + glow.Size.Y / 2)",
        )?;
        follow_opacity(&glass.compositor, glow, &self.visual.cast()?)
    }
}

fn follow_opacity(
    compositor: &Compositor,
    glow: &SpriteVisual,
    follower: &CompositionObject,
) -> Result<()> {
    follow(compositor, glow, follower, "Opacity", "glow.Opacity")
}

fn follow(
    compositor: &Compositor,
    glow: &SpriteVisual,
    follower: &CompositionObject,
    property: &str,
    expression: &str,
) -> Result<()> {
    let animation = compositor.CreateExpressionAnimationWithExpression(&expression.into())?;
    animation.SetReferenceParameter(&"glow".into(), glow)?;
    follower.StartAnimation(&property.into(), &animation)
}
