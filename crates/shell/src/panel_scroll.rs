use std::time::{Duration, Instant};

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionSurfaceBrush, Compositor, ContainerVisual, RectangleClip,
    SpriteVisual,
};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::core::{Interface, Result};

use refined_windows_core::scene::{Area, Point};
use refined_windows_core::scroll::{self, ScrollList};

use crate::glass::{Glass, draw_on, new_surface, round_corners, to_f32_dpi};
use crate::motion::Glide;
use crate::panel_visual::{pixels_of, scale_of};
use crate::tiles::mark_color;

pub(crate) const SCROLL: Duration = Duration::from_millis(200);

/// A list on the move. Its rows are drawn once, with one view more on each side, and the
/// compositor moves them.
pub(crate) struct PanelScroll {
    layer: ContainerVisual,
    strip: ContainerVisual,
    rows: SpriteVisual,
    surface: CompositionDrawingSurface,
    brush: CompositionSurfaceBrush,
    thumb: SpriteVisual,
    thumb_clip: RectangleClip,
    /// Where the list was when its rows were drawn.
    drawn_at: Option<f32>,
    way: scroll::Glide,
    started: Instant,
}

impl PanelScroll {
    pub(crate) fn new(glass: &Glass, list: &ScrollList, dpi: u32) -> Result<Self> {
        let compositor = &glass.compositor;
        let scale = scale_of(dpi);
        let layer = compositor.CreateContainerVisual()?;
        layer.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        let port = compositor.CreateContainerVisual()?;
        let (top, bottom) = edges(list.view, scale);
        port.SetOffset(Vector3::new(0.0, top, 0.0))?;
        port.SetSize(Vector2::new((list.view.width * scale).ceil(), bottom - top))?;
        port.SetClip(&compositor.CreateInsetClip()?)?;
        let strip = compositor.CreateContainerVisual()?;
        strip.SetOffset(strip_offset(list.scrolled, scale))?;
        let surface = new_surface(&glass.graphics)?;
        let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        let rows = compositor.CreateSpriteVisual()?;
        rows.SetBrush(&brush)?;
        strip.Children()?.InsertAtTop(&rows)?;
        port.Children()?.InsertAtTop(&strip)?;
        let thumb = compositor.CreateSpriteVisual()?;
        thumb.SetBrush(&compositor.CreateColorBrushWithColor(mark_color(list.bar))?)?;
        let thumb_clip = compositor.CreateRectangleClip()?;
        thumb.SetClip(&thumb_clip)?;
        layer.Children()?.InsertAtTop(&port)?;
        layer.Children()?.InsertAtTop(&thumb)?;
        let scrolling = Self {
            layer,
            strip,
            rows,
            surface,
            brush,
            thumb,
            thumb_clip,
            drawn_at: None,
            way: scroll::Glide {
                from: list.scrolled,
                to: list.scrolled,
            },
            started: Instant::now(),
        };
        let place = scrolling.fit_thumb(list, false, scale)?;
        scrolling.thumb.SetOffset(place)?;
        Ok(scrolling)
    }

    pub(crate) const fn layer(&self) -> &ContainerVisual {
        &self.layer
    }

    /// Whether the rows drawn are enough to go from where the list is to `list`.
    pub(crate) fn covers(&self, list: &ScrollList) -> bool {
        let reach = list.view.height;
        self.drawn_at.is_some_and(|drawn| {
            (list.scrolled - drawn).abs() <= reach && (self.now() - drawn).abs() <= reach
        })
    }

    pub(crate) fn draw(
        &mut self,
        list: &ScrollList,
        dpi: u32,
        paint: impl FnOnce(&ID2D1DeviceContext, Point) -> Result<()>,
    ) -> Result<()> {
        let scale = scale_of(dpi);
        let view = list.view;
        let first = ((view.top - view.height) * scale).floor();
        let size = Vector2::new(
            (view.width * scale).ceil(),
            (view.height * 3.0).mul_add(scale, 1.0).ceil(),
        );
        self.surface.Resize(pixels_of(size))?;
        draw_on(&self.surface, to_f32_dpi(dpi), |context| {
            paint(
                context,
                Point {
                    x: 0.0,
                    y: -first / scale,
                },
            )
        })?;
        let (top, _) = edges(view, scale);
        self.rows.SetSize(size)?;
        self.rows.SetOffset(Vector3::new(
            0.0,
            (list.scrolled * scale).round() + first - top,
            0.0,
        ))?;
        self.rows.SetBrush(&self.brush)?;
        self.drawn_at = Some(list.scrolled);
        Ok(())
    }

    /// The list glides to its new place, or goes there at once while its bar is dragged.
    pub(crate) fn go(
        &mut self,
        compositor: &Compositor,
        list: &ScrollList,
        bar_lit: bool,
        glides: bool,
        dpi: u32,
    ) -> Result<()> {
        let scale = scale_of(dpi);
        let reach = list.view.height;
        let now = self.now();
        let from = if glides {
            now.clamp(list.scrolled - reach, list.scrolled + reach)
        } else {
            list.scrolled
        };
        if (from - now).abs() > f32::EPSILON || !glides {
            self.strip.StopAnimation(&"Offset".into())?;
            self.strip.SetOffset(strip_offset(from, scale))?;
        }
        let thumb = self.fit_thumb(list, bar_lit, scale)?;
        if glides {
            let glide = Glide::over(compositor, SCROLL)?;
            glide.vector(
                &self.strip.cast()?,
                "Offset",
                strip_offset(list.scrolled, scale),
            )?;
            glide.vector(&self.thumb.cast()?, "Offset", thumb)?;
        } else {
            self.thumb.StopAnimation(&"Offset".into())?;
            self.thumb.SetOffset(thumb)?;
        }
        self.way = scroll::Glide {
            from,
            to: list.scrolled,
        };
        self.started = Instant::now();
        Ok(())
    }

    fn now(&self) -> f32 {
        let share = self.started.elapsed().as_secs_f32() / SCROLL.as_secs_f32();
        self.way.at(share)
    }

    fn fit_thumb(&self, list: &ScrollList, bar_lit: bool, scale: f32) -> Result<Vector3> {
        let area = list.thumb(bar_lit);
        let size = Vector2::new(area.width * scale, area.height * scale);
        self.thumb.SetSize(size)?;
        self.thumb_clip.SetRight(size.x)?;
        self.thumb_clip.SetBottom(size.y)?;
        round_corners(&self.thumb_clip, size.x / 2.0)?;
        Ok(Vector3::new(area.left * scale, area.top * scale, 0.0))
    }
}

fn strip_offset(scrolled: f32, scale: f32) -> Vector3 {
    Vector3::new(0.0, -(scrolled * scale).round(), 0.0)
}

fn edges(view: Area, scale: f32) -> (f32, f32) {
    (
        (view.top * scale).round(),
        ((view.top + view.height) * scale).round(),
    )
}
