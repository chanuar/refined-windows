use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Graphics::SizeInt32;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionDrawingSurface, ContainerVisual, RectangleClip, SpriteVisual,
};
use windows::core::{Interface, Result};

use refined_windows_core::scene::{Color as SceneColor, Point, Shape};
use refined_windows_core::tile::{Mark, Pose, Tile};

use crate::glass::{Glass, STANDARD_DPI, draw_on, new_surface, round_corners};
use crate::motion::Glide;
use crate::paint::Painter;
use crate::shell::dips_to_whole;

const ENTER: Duration = Duration::from_millis(160);
const RETURN: Duration = Duration::from_millis(220);
const OVERSAMPLING: f32 = 2.0;
const SAME_SCALE: f32 = 0.001;

pub(crate) struct TileLayer {
    visual: ContainerVisual,
    tiles: Vec<TileVisual>,
    hovered: Option<String>,
}

struct TileVisual {
    id: String,
    slot: ContainerVisual,
    icon: SpriteVisual,
    surface: CompositionDrawingSurface,
    mark: SpriteVisual,
    mark_clip: RectangleClip,
    mark_brush: CompositionColorBrush,
    icon_home: Vector2,
    scale: f32,
    drawn: Option<Vec<Shape>>,
    active: bool,
    pose: Option<Pose>,
    shown_mark: Option<Mark>,
}

impl TileLayer {
    pub(crate) fn new(glass: &Glass) -> Result<Self> {
        Ok(Self {
            visual: glass.compositor.CreateContainerVisual()?,
            tiles: Vec::new(),
            hovered: None,
        })
    }

    pub(crate) const fn visual(&self) -> &ContainerVisual {
        &self.visual
    }

    pub(crate) fn update(
        &mut self,
        glass: &Glass,
        tiles: &[Tile],
        origin: Point,
        scale: f32,
    ) -> Result<()> {
        self.remove_missing(tiles)?;
        for tile in tiles {
            let index = self.position_of(glass, tile)?;
            let hovered = self.hovered.as_ref() == Some(&tile.id);
            self.tiles[index].update(glass, tile, origin, scale, hovered)?;
        }
        Ok(())
    }

    pub(crate) fn hover(&mut self, glass: &Glass, id: Option<&str>) -> Result<()> {
        if id == self.hovered.as_deref() {
            return Ok(());
        }
        self.hovered = id.map(str::to_owned);
        for tile in &mut self.tiles {
            tile.pose(glass, id == Some(tile.id.as_str()))?;
        }
        Ok(())
    }

    pub(crate) fn rest(&mut self) -> Result<()> {
        let hovered = self.hovered.take();
        let Some(tile) = self
            .tiles
            .iter_mut()
            .find(|tile| Some(&tile.id) == hovered.as_ref())
        else {
            return Ok(());
        };
        tile.place(Pose::of(tile.active, false))
    }

    fn remove_missing(&mut self, tiles: &[Tile]) -> Result<()> {
        let children = self.visual.Children()?;
        let mut removed = Ok(());
        self.tiles.retain(|shown| {
            let kept = tiles.iter().any(|tile| tile.id == shown.id);
            if !kept && let Err(error) = children.Remove(&shown.slot) {
                removed = Err(error);
            }
            kept
        });
        removed
    }

    fn position_of(&mut self, glass: &Glass, tile: &Tile) -> Result<usize> {
        if let Some(index) = self.tiles.iter().position(|shown| shown.id == tile.id) {
            return Ok(index);
        }
        let created = TileVisual::new(glass, tile.id.clone())?;
        self.visual.Children()?.InsertAtTop(&created.slot)?;
        self.tiles.push(created);
        Ok(self.tiles.len() - 1)
    }
}

impl TileVisual {
    fn new(glass: &Glass, id: String) -> Result<Self> {
        let compositor = &glass.compositor;
        let slot = compositor.CreateContainerVisual()?;
        let surface = new_surface(&glass.graphics)?;
        let icon = compositor.CreateSpriteVisual()?;
        icon.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
        let mark = compositor.CreateSpriteVisual()?;
        let mark_brush = compositor.CreateColorBrush()?;
        mark.SetBrush(&mark_brush)?;
        mark.SetOpacity(0.0)?;
        let mark_clip = compositor.CreateRectangleClip()?;
        mark.SetClip(&mark_clip)?;
        let children = slot.Children()?;
        children.InsertAtTop(&mark)?;
        children.InsertAtTop(&icon)?;
        Ok(Self {
            id,
            slot,
            icon,
            surface,
            mark,
            mark_clip,
            mark_brush,
            icon_home: Vector2::new(0.0, 0.0),
            scale: 0.0,
            drawn: None,
            active: false,
            pose: None,
            shown_mark: None,
        })
    }

    fn update(
        &mut self,
        glass: &Glass,
        tile: &Tile,
        origin: Point,
        scale: f32,
        hovered: bool,
    ) -> Result<()> {
        self.slot.SetOffset(Vector3::new(
            ((origin.x + tile.area.left) * scale).round(),
            ((origin.y + tile.area.top) * scale).round(),
            0.0,
        ))?;
        self.active = tile.active;
        let resized = (self.scale - scale).abs() > SAME_SCALE;
        if resized {
            self.resize(tile, scale)?;
        }
        self.draw(glass, tile)?;
        self.pose(glass, hovered)?;
        self.show_mark(glass, tile, resized)
    }

    fn resize(&mut self, tile: &Tile, scale: f32) -> Result<()> {
        self.scale = scale;
        self.drawn = None;
        self.pose = None;
        self.icon_home = Vector2::new(
            ((tile.icon.left - tile.area.left) * scale).round(),
            ((tile.icon.top - tile.area.top) * scale).round(),
        );
        let size = Vector2::new(
            (tile.icon.width * scale).round(),
            (tile.icon.height * scale).round(),
        );
        self.icon.SetSize(size)?;
        self.icon
            .SetCenterPoint(Vector3::new(size.x / 2.0, size.y / 2.0, 0.0))?;
        self.surface.Resize(SizeInt32 {
            Width: surface_side(size.x),
            Height: surface_side(size.y),
        })
    }

    fn draw(&mut self, glass: &Glass, tile: &Tile) -> Result<()> {
        if self.drawn.as_ref() == Some(&tile.shapes) {
            return Ok(());
        }
        let origin = Point {
            x: -tile.icon.left,
            y: -tile.icon.top,
        };
        let dpi = STANDARD_DPI * self.scale * OVERSAMPLING;
        draw_on(&self.surface, dpi, |context| {
            Painter::new(context, glass.text())?.paint_shapes(&tile.shapes, origin)
        })?;
        self.drawn = Some(tile.shapes.clone());
        Ok(())
    }

    fn pose(&mut self, glass: &Glass, hovered: bool) -> Result<()> {
        let pose = Pose::of(self.active, hovered);
        if self.pose == Some(pose) {
            return Ok(());
        }
        if self.pose.is_none() {
            return self.place(pose);
        }
        let glide = Glide::over(&glass.compositor, if hovered { ENTER } else { RETURN })?;
        let icon = self.icon.cast()?;
        glide.vector(&icon, "Scale", Vector3::new(pose.scale, pose.scale, 1.0))?;
        glide.vector(&icon, "Offset", self.offset_for(pose))?;
        self.pose = Some(pose);
        Ok(())
    }

    fn place(&mut self, pose: Pose) -> Result<()> {
        self.icon.StopAnimation(&"Scale".into())?;
        self.icon.StopAnimation(&"Offset".into())?;
        self.icon
            .SetScale(Vector3::new(pose.scale, pose.scale, 1.0))?;
        self.icon.SetOffset(self.offset_for(pose))?;
        self.pose = Some(pose);
        Ok(())
    }

    fn offset_for(&self, pose: Pose) -> Vector3 {
        let raised = self.icon_home.y - pose.raise * self.scale;
        Vector3::new(self.icon_home.x, raised, 0.0)
    }

    fn show_mark(&mut self, glass: &Glass, tile: &Tile, resized: bool) -> Result<()> {
        if self.shown_mark == tile.mark && !resized {
            return Ok(());
        }
        let at_once = Glide::at_once(&glass.compositor)?;
        let gently = Glide::over(&glass.compositor, RETURN)?;
        let fade = if resized { &at_once } else { &gently };
        let reshape = if resized || self.shown_mark.is_none() {
            &at_once
        } else {
            &gently
        };
        self.shown_mark = tile.mark;
        let sprite = self.mark.cast()?;
        let Some(mark) = tile.mark else {
            return fade.number(&sprite, "Opacity", 0.0);
        };
        let scale = self.scale;
        let height = (mark.area.height * scale).round();
        let slot_width = (tile.area.width * scale).round();
        let left = (mark.area.left - tile.area.left) * scale;
        let right = left + mark.area.width * scale;
        self.mark.SetSize(Vector2::new(slot_width, height))?;
        self.mark.SetOffset(Vector3::new(
            0.0,
            ((mark.area.top - tile.area.top) * scale).round(),
            0.0,
        ))?;
        self.mark_clip.SetBottom(height)?;
        round_corners(&self.mark_clip, height / 2.0)?;
        let clip = self.mark_clip.cast()?;
        let brush = self.mark_brush.cast()?;
        reshape.number(&clip, "Left", left.round())?;
        reshape.number(&clip, "Right", right.round())?;
        reshape.color(&brush, "Color", mark_color(mark.fill))?;
        fade.number(&sprite, "Opacity", 1.0)
    }
}

fn surface_side(pixels: f32) -> i32 {
    i32::try_from(dips_to_whole(pixels * OVERSAMPLING)).unwrap_or(1)
}

const fn mark_color(color: SceneColor) -> Color {
    Color {
        A: color.alpha,
        R: color.red,
        G: color.green,
        B: color.blue,
    }
}
