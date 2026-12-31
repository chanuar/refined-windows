use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionStretch, CompositionSurfaceBrush, ContainerVisual,
    SpriteVisual,
};
use windows::Win32::Foundation::RECT;
use windows::core::{Interface, Result};

use refined_windows_core::figure::Reel;
use refined_windows_core::scene::{Point, Size};

use crate::glass::{Glass, STANDARD_DPI, draw_on, draw_part, new_surface};
use crate::marks::MarkPainter;
use crate::motion::Glide;
use crate::panel_visual::pixels_of;

/// The time between one frame and the next.
pub(crate) const BEAT_MS: u32 = 83;
/// Frames that nothing shows are kept while they take less than this, for a figure that comes back.
const KEPT_PIXELS: usize = 1024 * 1024;
const COLUMNS: usize = 8;

/// Every frame of a figure side by side. Each one is drawn the first time it is shown.
struct Strip {
    id: u64,
    dpi: f32,
    reel: Reel,
    surface: CompositionDrawingSurface,
    /// The size of a frame in pixels.
    frame: Vector2,
    /// The eyes go apart, to the right of their body, when they follow the pointer.
    has_loose_eyes: bool,
    drawn: RefCell<Vec<bool>>,
}

impl Strip {
    fn new(glass: &Glass, reel: &Reel, dpi: f32) -> Result<Self> {
        let scale = dpi / STANDARD_DPI;
        let frame = Vector2::new(
            (reel.area.width * scale).ceil(),
            (reel.area.height * scale).ceil(),
        );
        let surface = new_surface(&glass.graphics)?;
        let strip = Self {
            id: reel.id,
            dpi,
            reel: reel.clone(),
            surface,
            frame,
            has_loose_eyes: reel.gaze.is_some(),
            drawn: RefCell::new(vec![false; reel.frames]),
        };
        strip.surface.Resize(pixels_of(strip.size()))?;
        draw_on(&strip.surface, dpi, |_| Ok(()))?;
        Ok(strip)
    }

    const fn cell_width(&self) -> f32 {
        if self.has_loose_eyes {
            self.frame.x * 2.0
        } else {
            self.frame.x
        }
    }

    fn size(&self) -> Vector2 {
        let columns = self.reel.frames.min(COLUMNS);
        let rows = self.reel.frames.div_ceil(COLUMNS);
        Vector2::new(
            to_f32(columns) * self.cell_width(),
            to_f32(rows) * self.frame.y,
        )
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a strip has a few million pixels at most"
    )]
    fn pixels(&self) -> usize {
        let size = self.size();
        (size.x * size.y) as usize
    }

    fn corner_of(&self, frame: usize) -> Vector2 {
        Vector2::new(
            to_f32(frame % COLUMNS) * self.cell_width(),
            to_f32(frame / COLUMNS) * self.frame.y,
        )
    }

    /// Tells whether this was the last one that was missing.
    fn draw(&self, frame: usize) -> Result<bool> {
        let mut drawn = self.drawn.borrow_mut();
        match drawn.get_mut(frame) {
            Some(is_drawn) if !*is_drawn => *is_drawn = true,
            _ => return Ok(false),
        }
        let drawing = (self.reel.draw)(frame);
        let corner = self.corner_of(frame);
        let part = whole_rect(corner, Vector2::new(self.cell_width(), self.frame.y));
        let scale = self.dpi / STANDARD_DPI;
        let size = Size {
            width: self.frame.x / scale,
            height: self.frame.y / scale,
        };
        draw_part(&self.surface, Some(part), self.dpi, |context| {
            let painter = MarkPainter::new(context)?;
            painter.paint_at(&drawing.body, Point { x: 0.0, y: 0.0 }, size)?;
            let eyes_at = if self.has_loose_eyes { size.width } else { 0.0 };
            painter.paint_at(&drawing.eyes, Point { x: eyes_at, y: 0.0 }, size)
        })?;
        Ok(drawn.iter().all(|is_drawn| *is_drawn))
    }
}

/// The frames that are already drawn, shared by every window that shows them.
#[derive(Default)]
pub(crate) struct Strips {
    strips: RefCell<Vec<Rc<Strip>>>,
    beat: Cell<usize>,
}

impl Strips {
    fn of(&self, glass: &Glass, reel: &Reel, dpi: f32) -> Result<Rc<Strip>> {
        let mut strips = self.strips.borrow_mut();
        let known = strips
            .iter()
            .position(|strip| strip.id == reel.id && strip.dpi.to_bits() == dpi.to_bits());
        let strip = match known {
            Some(place) => strips.remove(place),
            None => Rc::new(Strip::new(glass, reel, dpi)?),
        };
        strips.push(Rc::clone(&strip));
        forget_oldest(&mut strips, KEPT_PIXELS);
        Ok(strip)
    }

    pub(crate) fn go_on(&self) {
        self.beat.set(self.beat.get().wrapping_add(1));
    }

    pub(crate) fn forget_unused(&self) {
        forget_oldest(&mut self.strips.borrow_mut(), 0);
    }
}

fn forget_oldest(strips: &mut Vec<Rc<Strip>>, kept: usize) {
    let is_unused = |strip: &Rc<Strip>| Rc::strong_count(strip) == 1;
    let mut unused: usize = strips
        .iter()
        .filter(|strip| is_unused(strip))
        .map(|strip| strip.pixels())
        .sum();
    strips.retain(|strip| {
        if unused <= kept || !is_unused(strip) {
            return true;
        }
        unused -= strip.pixels();
        false
    });
}

struct Sprite {
    visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
}

impl Sprite {
    fn new(glass: &Glass, strip: &Strip) -> Result<Self> {
        let brush = glass
            .compositor
            .CreateSurfaceBrushWithSurface(&strip.surface)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        let visual = glass.compositor.CreateSpriteVisual()?;
        visual.SetSize(strip.frame)?;
        visual.SetBrush(&brush)?;
        Ok(Self { visual, brush })
    }

    fn show(&self, corner: Vector2) -> Result<()> {
        self.brush.SetOffset(Vector2::new(-corner.x, -corner.y))
    }
}

struct Figure {
    reel: Reel,
    strip: Rc<Strip>,
    visual: ContainerVisual,
    body: Sprite,
    eyes: Option<Sprite>,
}

impl Figure {
    fn new(glass: &Glass, reel: Reel, dpi: f32) -> Result<Self> {
        let strip = glass.strips.of(glass, &reel, dpi)?;
        let visual = glass.compositor.CreateContainerVisual()?;
        let body = Sprite::new(glass, &strip)?;
        visual.Children()?.InsertAtTop(&body.visual)?;
        let eyes = if strip.has_loose_eyes {
            let eyes = Sprite::new(glass, &strip)?;
            visual.Children()?.InsertAtTop(&eyes.visual)?;
            Some(eyes)
        } else {
            None
        };
        let figure = Self {
            reel,
            strip,
            visual,
            body,
            eyes,
        };
        figure.show_frame(glass)?;
        Ok(figure)
    }

    const fn moves(&self) -> bool {
        self.reel.frames > 1
    }

    fn show_frame(&self, glass: &Glass) -> Result<()> {
        let frame = (glass.strips.beat.get() + self.reel.first) % self.reel.frames.max(1);
        if self.strip.draw(frame)? {
            glass.spare_memory.give_back();
        }
        let corner = self.strip.corner_of(frame);
        self.body.show(corner)?;
        match &self.eyes {
            Some(eyes) => eyes.show(Vector2::new(corner.x + self.strip.frame.x, corner.y)),
            None => Ok(()),
        }
    }

    fn look_at(&self, pointer: Option<Point>) -> Result<()> {
        let (Some(eyes), Some(gaze)) = (&self.eyes, self.reel.gaze) else {
            return Ok(());
        };
        let scale = self.strip.dpi / STANDARD_DPI;
        let away = pointer.map_or(Vector2::default(), |pointer| {
            let away = gaze.towards(Point {
                x: pointer.x - self.reel.area.left,
                y: pointer.y - self.reel.area.top,
            });
            Vector2::new(away.x * scale, away.y * scale)
        });
        eyes.visual.SetOffset(Vector3::new(away.x, away.y, 0.0))
    }
}

/// Where the scene is in its window.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Stage {
    pub(crate) origin: Point,
    pub(crate) dpi: f32,
}

/// The figures of a scene. Moving them draws nothing once each frame has been shown.
pub(crate) struct ReelLayer {
    layer: ContainerVisual,
    /// Cuts the figures of a list where the list ends.
    port: ContainerVisual,
    figures: Vec<Figure>,
    stage: Option<Stage>,
    pointer: Option<Point>,
}

impl ReelLayer {
    pub(crate) fn new(glass: &Glass) -> Result<Self> {
        let layer = glass.compositor.CreateContainerVisual()?;
        let port = glass.compositor.CreateContainerVisual()?;
        port.SetClip(&glass.compositor.CreateInsetClip()?)?;
        layer.Children()?.InsertAtTop(&port)?;
        Ok(Self {
            layer,
            port,
            figures: Vec::new(),
            stage: None,
            pointer: None,
        })
    }

    pub(crate) const fn visual(&self) -> &ContainerVisual {
        &self.layer
    }

    pub(crate) fn show(&self, is_shown: bool) {
        let _changed = self.layer.SetIsVisible(is_shown);
    }

    pub(crate) fn moves(&self) -> bool {
        self.figures.iter().any(Figure::moves)
    }

    /// The figures that stay go to their new place in that time, or at once.
    pub(crate) fn update(
        &mut self,
        glass: &Glass,
        reels: &[Reel],
        stage: Stage,
        glide: Option<Duration>,
    ) -> Result<()> {
        let is_same = self.stage == Some(stage)
            && self.figures.len() == reels.len()
            && self
                .figures
                .iter()
                .zip(reels)
                .all(|(figure, reel)| figure.reel == *reel);
        if is_same {
            return Ok(());
        }
        let scale = stage.dpi / STANDARD_DPI;
        if let Some(view) = reels.iter().find_map(|reel| reel.view) {
            self.port.SetOffset(Vector3::new(
                ((stage.origin.x + view.left) * scale).round(),
                ((stage.origin.y + view.top) * scale).round(),
                0.0,
            ))?;
            self.port
                .SetSize(Vector2::new(view.width * scale, view.height * scale))?;
        }
        let mut before = std::mem::take(&mut self.figures);
        if self
            .stage
            .is_some_and(|known| known.dpi.to_bits() != stage.dpi.to_bits())
        {
            self.forget(before.drain(..))?;
        }
        self.stage = Some(stage);
        for reel in reels {
            let known = before.iter().position(|figure| {
                figure.reel.id == reel.id && figure.reel.view.is_some() == reel.view.is_some()
            });
            let place = place_of(reel, stage);
            if let Some(known) = known {
                let mut figure = before.remove(known);
                figure.reel = reel.clone();
                self.figures.push(figure);
                self.go(glass, place, glide)?;
            } else {
                let figure = Figure::new(glass, reel.clone(), stage.dpi)?;
                self.parent_of(reel)
                    .Children()?
                    .InsertAtTop(&figure.visual)?;
                figure.visual.SetOffset(place)?;
                if let Some(time) = glide {
                    figure.visual.SetOpacity(0.0)?;
                    Glide::over(&glass.compositor, time)?.number(
                        &figure.visual.cast()?,
                        "Opacity",
                        1.0,
                    )?;
                }
                self.figures.push(figure);
            }
        }
        self.forget(before.into_iter())?;
        self.look()
    }

    /// Takes the last figure to its place.
    fn go(&self, glass: &Glass, place: Vector3, glide: Option<Duration>) -> Result<()> {
        let Some(figure) = self.figures.last() else {
            return Ok(());
        };
        if let Some(time) = glide {
            return Glide::over(&glass.compositor, time)?.vector(
                &figure.visual.cast()?,
                "Offset",
                place,
            );
        }
        figure.visual.StopAnimation(&"Offset".into())?;
        figure.visual.SetOffset(place)
    }

    const fn parent_of(&self, reel: &Reel) -> &ContainerVisual {
        if reel.view.is_some() {
            &self.port
        } else {
            &self.layer
        }
    }

    fn forget(&self, mut figures: impl Iterator<Item = Figure>) -> Result<()> {
        figures.try_for_each(|figure| {
            self.parent_of(&figure.reel)
                .Children()?
                .Remove(&figure.visual)
        })
    }

    pub(crate) fn go_on(&self, glass: &Glass) {
        for figure in self.figures.iter().filter(|figure| figure.moves()) {
            let _shown = figure.show_frame(glass);
        }
    }

    pub(crate) fn look_at(&mut self, pointer: Option<Point>) {
        if pointer != self.pointer {
            self.pointer = pointer;
            let _looking = self.look();
        }
    }

    fn look(&self) -> Result<()> {
        self.figures
            .iter()
            .try_for_each(|figure| figure.look_at(self.pointer))
    }
}

/// From the corner of the list for the figures in it.
fn place_of(reel: &Reel, stage: Stage) -> Vector3 {
    let scale = stage.dpi / STANDARD_DPI;
    let on_window = |origin: f32, at: f32| ((origin + at) * scale).round();
    let corner = |view: Option<f32>, origin: f32| view.map_or(0.0, |view| on_window(origin, view));
    let left = corner(reel.view.map(|view| view.left), stage.origin.x);
    let top = corner(reel.view.map(|view| view.top), stage.origin.y);
    Vector3::new(
        on_window(stage.origin.x, reel.area.left) - left,
        on_window(stage.origin.y, reel.area.top) - top,
        0.0,
    )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a strip is a few thousand pixels wide"
)]
const fn whole_rect(corner: Vector2, size: Vector2) -> RECT {
    RECT {
        left: corner.x as i32,
        top: corner.y as i32,
        right: (corner.x + size.x) as i32,
        bottom: (corner.y + size.y) as i32,
    }
}

#[expect(clippy::cast_precision_loss, reason = "a strip has a few dozen frames")]
const fn to_f32(count: usize) -> f32 {
    count as f32
}
