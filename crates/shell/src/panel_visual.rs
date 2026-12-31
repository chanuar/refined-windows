use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Graphics::SizeInt32;
use windows::UI::Colors;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionNineGridBrush, CompositionStretch,
    CompositionSurfaceBrush, Compositor, ContainerVisual, DropShadow, RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ROUNDED_RECT, ID2D1DeviceContext,
};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, Interface, Result};

use refined_windows_core::corners;
use refined_windows_core::grid_drag::{GridDrag, TileGrid};
use refined_windows_core::scene::{Area, Marks, Point, Scene, Shape, Size, Wave};
use refined_windows_core::scene_change::{CommonEnds, Turn};
use refined_windows_core::scroll::ScrollList;

use crate::appearance::Look;
use crate::border::{draw_border, outline};
use crate::glass::{Glass, STANDARD_DPI, draw_on, filling_sprite, new_surface, to_f32_dpi};
use crate::motion::{Glide, span};
use crate::paint::Painter;
use crate::panel_drag::PanelDrag;
use crate::panel_scroll::{PanelScroll, SCROLL};
use crate::panel_turn::{Ends, Picture, TURN, turn_between};
use crate::panel_wave::wave;
use crate::reels::{ReelLayer, Stage};

pub(crate) const MARGIN_DIPS: f32 = 56.0;
const FOCUS_STROKE_DIPS: f32 = 2.0;
const SHADOW_BLUR_DIPS: f32 = 40.0;
const SHADOW_OFFSET_DIPS: f32 = 14.0;
const OPENS_FROM: f32 = 0.92;
const CLOSES_TO: f32 = 0.96;
const BORDER_MIDDLE: f32 = 2.0;
const HEIGHT: &str = "Size.Y";
const OPEN: Duration = Duration::from_millis(280);
const OPAQUE_AT: f32 = 0.45;
const CLOSE: Duration = Duration::from_millis(130);

#[derive(Clone, Copy, Default)]
pub(crate) struct Marked {
    pub(crate) hovered: Option<Area>,
    pub(crate) focused: Option<Area>,
    /// The scroll bar is under the pointer or held.
    pub(crate) bar: bool,
}

impl Marked {
    const fn areas(self) -> Marks {
        Marks {
            focused: self.focused,
            hovered: self.hovered,
        }
    }
}

/// What stays where it is when the height of the panel changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hangs {
    OnItsBottom,
    FromItsTop,
}

struct Page {
    surface: CompositionDrawingSurface,
    brush: CompositionSurfaceBrush,
    size: Vector2,
}

impl Page {
    fn new(glass: &Glass) -> Result<Self> {
        let surface = new_surface(&glass.graphics)?;
        Ok(Self {
            brush: glass.compositor.CreateSurfaceBrushWithSurface(&surface)?,
            surface,
            size: Vector2::default(),
        })
    }

    fn resize(&mut self, size: Vector2) -> Result<()> {
        self.size = size;
        self.surface.Resize(pixels_of(size))
    }

    const fn picture(&self) -> Picture<'_> {
        Picture {
            brush: &self.brush,
            size: self.size,
        }
    }
}

fn fix_to_end(frame: &ContainerVisual, hangs: Hangs) -> Result<()> {
    let end = match hangs {
        Hangs::OnItsBottom => 1.0,
        Hangs::FromItsTop => 0.0,
    };
    frame.SetRelativeOffsetAdjustment(Vector3::new(0.0, end, 0.0))?;
    frame.SetAnchorPoint(Vector2::new(0.0, end))
}

pub(crate) struct PanelVisual {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    moving: ContainerVisual,
    /// Fixed to one end of the window, so only its height changes when the panel does.
    frame: ContainerVisual,
    hangs: Hangs,
    shadow: DropShadow,
    mask: CompositionDrawingSurface,
    clip: RectangleClip,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    pages: ContainerVisual,
    still: SpriteVisual,
    content: Page,
    previous: Page,
    turning: Option<ContainerVisual>,
    scrolling: Option<PanelScroll>,
    dragging: Option<PanelDrag>,
    wave: Option<ContainerVisual>,
    reels: ReelLayer,
    casts_shadow: bool,
    border: CompositionDrawingSurface,
    border_brush: CompositionNineGridBrush,
    corner_dips: f32,
}

impl PanelVisual {
    pub(crate) fn new(glass: &Glass, window: HWND, corner_dips: f32, hangs: Hangs) -> Result<Self> {
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: `window` is a live window owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(window, true) }?;
        let compositor = &glass.compositor;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        let moving = compositor.CreateContainerVisual()?;
        moving.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        target.SetRoot(&root)?;
        root.Children()?.InsertAtTop(&moving)?;
        let frame = compositor.CreateContainerVisual()?;
        fix_to_end(&frame, hangs)?;
        moving.Children()?.InsertAtTop(&frame)?;

        let mask = new_surface(&glass.graphics)?;
        let shadow = compositor.CreateDropShadow()?;
        shadow.SetColor(Colors::Black()?)?;
        shadow.SetOpacity(glass.chrome().shadow_opacity)?;
        shadow.SetMask(&stretched(compositor, &mask)?)?;
        let shadow_caster = filling_sprite(compositor)?;
        shadow_caster.SetShadow(&shadow)?;

        let panel = filling_container(compositor)?;
        let clip = compositor.CreateRectangleClip()?;
        follow_height(compositor, &frame, &clip)?;
        panel.SetClip(&clip)?;
        let backdrop = filling_sprite(compositor)?;
        let tint = filling_sprite(compositor)?;
        tint.SetBrush(&glass.tint)?;
        let content = Page::new(glass)?;
        let still = filling_sprite(compositor)?;
        still.SetBrush(&content.brush)?;
        let pages = filling_container(compositor)?;
        pages.Children()?.InsertAtTop(&still)?;
        let border = new_surface(&glass.graphics)?;
        let border_brush = compositor.CreateNineGridBrush()?;
        border_brush.SetSource(&stretched(compositor, &border)?)?;
        border_brush.SetIsCenterHollow(true)?;
        let edge = filling_sprite(compositor)?;
        edge.SetBrush(&border_brush)?;
        let layers = panel.Children()?;
        layers.InsertAtTop(&backdrop)?;
        layers.InsertAtTop(&tint)?;
        layers.InsertAtTop(&pages)?;
        layers.InsertAtTop(&edge)?;

        let children = frame.Children()?;
        children.InsertAtTop(&shadow_caster)?;
        children.InsertAtTop(&panel)?;
        let reels = ReelLayer::new(glass)?;
        children.InsertAtTop(reels.visual())?;
        Ok(Self {
            _target: target,
            root,
            moving,
            frame,
            hangs,
            shadow,
            mask,
            clip,
            backdrop,
            tint,
            pages,
            still,
            content,
            previous: Page::new(glass)?,
            turning: None,
            scrolling: None,
            dragging: None,
            wave: None,
            reels,
            casts_shadow: true,
            border,
            border_brush,
            corner_dips,
        })
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        match look {
            Look::Glass => self.backdrop.SetBrush(&glass.blurred_backdrop)?,
            Look::Solid => self.backdrop.SetBrush(&glass.solid_fill)?,
        }
        self.tint.SetIsVisible(look == Look::Glass)
    }

    pub(crate) fn fit(&mut self, size: Size, dpi: u32) -> Result<()> {
        self.settle()?;
        let size = pixel_size(size, scale_of(dpi));
        self.leave_margin(dpi)?;
        self.frame.StopAnimation(&HEIGHT.into())?;
        self.frame.SetSize(size)?;
        self.dress(size, dpi)
    }

    fn leave_margin(&self, dpi: u32) -> Result<()> {
        let margin = (MARGIN_DIPS * scale_of(dpi)).round();
        let inwards = match self.hangs {
            Hangs::OnItsBottom => -margin,
            Hangs::FromItsTop => margin,
        };
        self.frame.SetOffset(Vector3::new(margin, inwards, 0.0))
    }

    pub(crate) fn hang(&mut self, hangs: Hangs, dpi: u32) -> Result<()> {
        if self.hangs == hangs {
            return Ok(());
        }
        self.settle()?;
        self.hangs = hangs;
        fix_to_end(&self.frame, hangs)?;
        self.leave_margin(dpi)
    }

    fn dress(&self, size: Vector2, dpi: u32) -> Result<()> {
        let scale = scale_of(dpi);
        let corner = self.corner_dips * scale;
        let radius = Vector2::new(corner, corner);
        self.clip.SetRight(size.x)?;
        self.clip.SetTopLeftRadius(radius)?;
        self.clip.SetTopRightRadius(radius)?;
        self.clip.SetBottomRightRadius(radius)?;
        self.clip.SetBottomLeftRadius(radius)?;
        self.shadow.SetBlurRadius(SHADOW_BLUR_DIPS * scale)?;
        self.shadow
            .SetOffset(Vector3::new(0.0, SHADOW_OFFSET_DIPS * scale, 0.0))?;
        self.mask.Resize(pixels_of(size))?;
        draw_on(&self.mask, to_f32_dpi(dpi), |context| {
            fill_rounded(
                context,
                size.x / scale,
                size.y / scale,
                self.corner_dips,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            )
        })
    }

    fn draw_border(&self, glass: &Glass, dpi: u32) -> Result<()> {
        let scale = scale_of(dpi);
        let inset = (self.corner_dips * scale).ceil();
        let side = inset * 2.0 + BORDER_MIDDLE;
        self.border.Resize(pixels_of(Vector2::new(side, side)))?;
        self.border_brush.SetInsets(inset)?;
        draw_on(&self.border, to_f32_dpi(dpi), |context| {
            draw_border(
                context,
                Area::new(0.0, 0.0, side / scale, side / scale),
                self.corner_dips,
                scale.round().max(1.0) / scale,
                &glass.chrome().border,
            )
        })
    }

    /// The panel goes from what it shows now to `scene` instead of changing at once.
    pub(crate) fn turn_to(
        &mut self,
        glass: &Glass,
        scene: &Scene,
        marked: Marked,
        ends: CommonEnds,
        turn: Option<Turn>,
        dpi: u32,
    ) -> Result<()> {
        self.settle()?;
        self.move_reels_to(glass, scene, dpi, Some(TURN))?;
        std::mem::swap(&mut self.content, &mut self.previous);
        self.still.SetBrush(&self.content.brush)?;
        self.draw(glass, scene, marked, dpi)?;
        let scale = scale_of(dpi);
        self.dress(self.content.size, dpi)?;
        let turning = turn_between(
            &glass.compositor,
            &self.previous.picture(),
            &self.content.picture(),
            Ends {
                top: (ends.top * scale).floor(),
                bottom: (ends.bottom * scale).floor(),
            },
            turn,
            scale,
        )?;
        self.pages.Children()?.InsertAtTop(&turning)?;
        self.still.SetIsVisible(false)?;
        self.turning = Some(turning);
        Glide::over(&glass.compositor, TURN)?.number(
            &self.frame.cast()?,
            HEIGHT,
            self.content.size.y,
        )
    }

    pub(crate) const fn is_turning(&self) -> bool {
        self.turning.is_some()
    }

    pub(crate) fn settle(&mut self) -> Result<()> {
        let Some(turning) = self.turning.take() else {
            return Ok(());
        };
        self.still.SetIsVisible(true)?;
        self.pages.Children()?.Remove(&turning)?;
        self.previous.resize(Vector2::new(1.0, 1.0))
    }

    pub(crate) const fn is_scrolling(&self) -> bool {
        self.scrolling.is_some()
    }

    /// The list leaves the page and moves on its own until `stop_scroll`.
    pub(crate) fn scroll_to(
        &mut self,
        glass: &Glass,
        from: &ScrollList,
        scene: &Scene,
        marked: Marked,
        glides: bool,
        dpi: u32,
    ) -> Result<()> {
        let Some(list) = &scene.list else {
            return Ok(());
        };
        self.move_reels_to(glass, scene, dpi, glides.then_some(SCROLL))?;
        if self.scrolling.is_none() {
            self.settle()?;
            let scrolling = PanelScroll::new(glass, from, dpi)?;
            self.pages.Children()?.InsertAtTop(scrolling.layer())?;
            self.scrolling = Some(scrolling);
            self.draw(glass, scene, marked, dpi)?;
        }
        let Some(scrolling) = &mut self.scrolling else {
            return Ok(());
        };
        if !scrolling.covers(list) {
            draw_rows(scrolling, glass, scene, list, marked, dpi)?;
        }
        scrolling.go(&glass.compositor, list, marked.bar, glides, dpi)
    }

    pub(crate) const fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    /// The tiles leave the page and move on their own until `stop_drag`.
    pub(crate) fn start_drag(
        &mut self,
        glass: &Glass,
        scene: &Scene,
        grid: &TileGrid,
        held: usize,
        dpi: u32,
    ) -> Result<()> {
        let dragging = PanelDrag::new(glass, scene, grid, held, dpi)?;
        self.pages.Children()?.InsertAtTop(dragging.layer())?;
        self.dragging = Some(dragging);
        Ok(())
    }

    pub(crate) fn drag_to(&mut self, glass: &Glass, drag: &GridDrag, held_at: Point) -> Result<()> {
        self.dragging
            .as_mut()
            .map_or(Ok(()), |tiles| tiles.arrange(glass, drag, held_at))
    }

    pub(crate) fn land(&mut self, glass: &Glass, drag: &GridDrag) -> Result<()> {
        self.dragging
            .as_mut()
            .map_or(Ok(()), |tiles| tiles.land(glass, drag))
    }

    /// The page has to be drawn again after this, with the tiles in it.
    pub(crate) fn stop_drag(&mut self) -> Result<()> {
        self.dragging
            .take()
            .map_or(Ok(()), |tiles| self.pages.Children()?.Remove(tiles.layer()))
    }

    /// It runs behind the content and is out of sight when it ends.
    pub(crate) fn run_wave(&mut self, glass: &Glass, from: &Wave, dpi: u32) -> Result<()> {
        if !animations_enabled() {
            return Ok(());
        }
        let layers = self.pages.Parent()?.Children()?;
        if let Some(before) = self.wave.take() {
            layers.Remove(&before)?;
        }
        let rings = wave(&glass.compositor, from, self.content.size, scale_of(dpi))?;
        layers.InsertBelow(&rings, &self.pages)?;
        self.wave = Some(rings);
        Ok(())
    }

    /// The page has to be drawn again after this, with the list in it.
    pub(crate) fn stop_scroll(&mut self) -> Result<()> {
        if let Some(scrolling) = self.scrolling.take() {
            self.pages.Children()?.Remove(scrolling.layer())?;
        }
        Ok(())
    }

    pub(crate) fn draw(
        &mut self,
        glass: &Glass,
        scene: &Scene,
        marked: Marked,
        dpi: u32,
    ) -> Result<()> {
        let shadow = if self.casts_shadow {
            glass.chrome().shadow_opacity
        } else {
            0.0
        };
        self.shadow.SetOpacity(shadow)?;
        self.move_reels_to(glass, scene, dpi, None)?;
        self.draw_border(glass, dpi)?;
        self.content.resize(pixel_size(scene.size, scale_of(dpi)))?;
        let moving_list = scene.list.as_ref().filter(|_| self.is_scrolling());
        let hole = self.dragging.as_ref().and_then(PanelDrag::hole);
        draw_on(&self.content.surface, to_f32_dpi(dpi), |context| {
            let painter = Painter::new(context, glass.text())?.with_marks(marked.areas());
            let origin = Point { x: 0.0, y: 0.0 };
            let paint = |shapes| {
                if moving_list.is_some() {
                    painter.paint_shapes(scene.without_list(shapes), origin)
                } else {
                    painter.paint_shapes(shapes, origin)
                }
            };
            if let Some(area) = marked.hovered.filter(|_| !scene.lights_itself) {
                let lit = scene.highlight(area);
                paint(lit.below)?;
                let radius = lit.radius.unwrap_or(corners::ROW);
                fill_area(context, area, radius, glass.chrome().hover)?;
                paint(lit.above)?;
            } else {
                paint(&scene.shapes)?;
            }
            if let Some(list) = scene.list.as_ref().filter(|_| moving_list.is_none()) {
                painter.paint_shapes(&[bar_of(list, marked.bar)], origin)?;
            }
            if let Some(hole) = hole {
                clear_area(context, hole);
            }
            match marked.focused.filter(|_| hole.is_none()) {
                Some(area)
                    if !moving_list.is_some_and(|list| is_row(list, area))
                        && !scene.shows_focus(area) =>
                {
                    outline_focus(context, glass, area)
                }
                _ => Ok(()),
            }
        })?;
        match (&mut self.scrolling, moving_list) {
            (Some(scrolling), Some(list)) => draw_rows(scrolling, glass, scene, list, marked, dpi),
            _ => Ok(()),
        }
    }

    fn move_reels_to(
        &mut self,
        glass: &Glass,
        scene: &Scene,
        dpi: u32,
        glide: Option<Duration>,
    ) -> Result<()> {
        let stage = Stage {
            origin: Point { x: 0.0, y: 0.0 },
            dpi: to_f32_dpi(dpi),
        };
        self.reels.update(glass, &scene.reels, stage, glide)
    }

    pub(crate) const fn reels(&mut self) -> &mut ReelLayer {
        &mut self.reels
    }

    pub(crate) fn has_moving_reels(&self) -> bool {
        self.reels.moves()
    }

    pub(crate) const fn cast_no_shadow(&mut self) {
        self.casts_shadow = false;
    }

    /// The panel grows out of `source`, a point of its window.
    pub(crate) fn animate_open(&self, glass: &Glass, source: Vector2) -> Result<()> {
        if !animations_enabled() {
            return self.root.SetOpacity(1.0);
        }
        let compositor = &glass.compositor;
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.8), Vector2::new(0.2, 1.0))?;
        let fade = compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(0.0, 0.0)?;
        fade.InsertKeyFrame(OPAQUE_AT, 1.0)?;
        fade.InsertKeyFrame(1.0, 1.0)?;
        fade.SetDuration(span(OPEN))?;
        let grow = compositor.CreateVector3KeyFrameAnimation()?;
        grow.InsertKeyFrame(0.0, evenly(OPENS_FROM))?;
        grow.InsertKeyFrameWithEasingFunction(1.0, evenly(1.0), &easing)?;
        grow.SetDuration(span(OPEN))?;
        self.moving
            .SetCenterPoint(Vector3::new(source.x, source.y, 0.0))?;
        self.root.StartAnimation(&"Opacity".into(), &fade)?;
        self.moving.StartAnimation(&"Scale".into(), &grow)
    }

    /// It starts from what is on screen, so a panel can close before it has finished opening.
    pub(crate) fn animate_close(&self, glass: &Glass, source: Vector2) -> Result<()> {
        let compositor = &glass.compositor;
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.4, 0.0), Vector2::new(1.0, 1.0))?;
        let fade = compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrameWithEasingFunction(1.0, 0.0, &easing)?;
        fade.SetDuration(span(CLOSE))?;
        let shrink = compositor.CreateVector3KeyFrameAnimation()?;
        shrink.InsertKeyFrameWithEasingFunction(1.0, evenly(CLOSES_TO), &easing)?;
        shrink.SetDuration(span(CLOSE))?;
        self.moving
            .SetCenterPoint(Vector3::new(source.x, source.y, 0.0))?;
        self.root.StartAnimation(&"Opacity".into(), &fade)?;
        self.moving.StartAnimation(&"Scale".into(), &shrink)
    }
}

fn evenly(scale: f32) -> Vector3 {
    Vector3::new(scale, scale, 1.0)
}

fn draw_rows(
    scrolling: &mut PanelScroll,
    glass: &Glass,
    scene: &Scene,
    list: &ScrollList,
    marked: Marked,
    dpi: u32,
) -> Result<()> {
    scrolling.draw(list, dpi, |context, origin| {
        Painter::new(context, glass.text())?
            .with_marks(marked.areas())
            .paint_shapes(scene.list_rows(), origin)?;
        let outlined = |area: &Area| is_row(list, *area) && !scene.shows_focus(*area);
        match marked.focused.filter(outlined) {
            Some(area) => {
                let top = area.top + origin.y;
                outline_focus(context, glass, Area { top, ..area })
            }
            None => Ok(()),
        }
    })
}

fn is_row(list: &ScrollList, area: Area) -> bool {
    area.top >= list.view.top && area.top + area.height <= list.view.top + list.view.height
}

fn bar_of(list: &ScrollList, is_wide: bool) -> Shape {
    let area = list.thumb(is_wide);
    Shape::Box {
        area,
        radius: area.width / 2.0,
        fill: list.bar,
    }
}

fn outline_focus(context: &ID2D1DeviceContext, glass: &Glass, area: Area) -> Result<()> {
    let color = glass.chrome().focus;
    outline(context, area, corners::ROW, FOCUS_STROKE_DIPS, color)
}

pub(crate) fn scale_of(dpi: u32) -> f32 {
    to_f32_dpi(dpi) / STANDARD_DPI
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "panel sizes are a few thousand pixels at most"
)]
pub(crate) fn pixels_of(size: Vector2) -> SizeInt32 {
    let whole = |value: f32| value.ceil().clamp(1.0, 16_384.0) as i32;
    SizeInt32 {
        Width: whole(size.x),
        Height: whole(size.y),
    }
}

fn pixel_size(size: Size, scale: f32) -> Vector2 {
    Vector2::new((size.width * scale).ceil(), (size.height * scale).ceil())
}

/// Without this the brush keeps the proportions of the surface.
fn stretched(
    compositor: &Compositor,
    surface: &CompositionDrawingSurface,
) -> Result<CompositionSurfaceBrush> {
    let brush = compositor.CreateSurfaceBrushWithSurface(surface)?;
    brush.SetStretch(CompositionStretch::Fill)?;
    Ok(brush)
}

fn filling_container(compositor: &Compositor) -> Result<ContainerVisual> {
    let container = compositor.CreateContainerVisual()?;
    container.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
    Ok(container)
}

fn follow_height(
    compositor: &Compositor,
    frame: &ContainerVisual,
    clip: &RectangleClip,
) -> Result<()> {
    let follow = compositor.CreateExpressionAnimationWithExpression(&"frame.Size.Y".into())?;
    follow.SetReferenceParameter(&"frame".into(), frame)?;
    clip.StartAnimation(&"Bottom".into(), &follow)
}

fn fill_rounded(
    context: &ID2D1DeviceContext,
    width: f32,
    height: f32,
    radius: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    fill_area(context, Area::new(0.0, 0.0, width, height), radius, color)
}

fn clear_area(context: &ID2D1DeviceContext, area: Area) {
    let hole = D2D_RECT_F {
        left: area.left,
        top: area.top,
        right: area.left + area.width,
        bottom: area.top + area.height,
    };
    // SAFETY: `context` is drawing and `hole` outlives the call.
    unsafe { context.PushAxisAlignedClip(&raw const hole, D2D1_ANTIALIAS_MODE_ALIASED) };
    // SAFETY: `context` is drawing; clearing with no color leaves the clip transparent.
    unsafe { context.Clear(None) };
    // SAFETY: pairs with the clip pushed above.
    unsafe { context.PopAxisAlignedClip() };
}

fn fill_area(
    context: &ID2D1DeviceContext,
    area: Area,
    radius: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let rounded = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: area.left,
            top: area.top,
            right: area.left + area.width,
            bottom: area.top + area.height,
        },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: `context` is drawing and the color is a local that outlives the call.
    let brush = unsafe { context.CreateSolidColorBrush(&raw const color, None) }?;
    // SAFETY: `context` is drawing and `rounded` outlives the call.
    unsafe { context.FillRoundedRectangle(&raw const rounded, &brush) };
    Ok(())
}

pub(crate) fn animations_enabled() -> bool {
    let mut enabled = BOOL::from(true);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into `enabled`, which outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}
