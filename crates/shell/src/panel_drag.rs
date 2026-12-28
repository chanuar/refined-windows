use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionStretch, ContainerVisual, SpriteVisual,
};
use windows::core::{Interface, Result};

use refined_windows_core::grid_drag::{GridDrag, TileGrid};
use refined_windows_core::scene::{Area, Point, Scene};

use crate::glass::{Glass, draw_on, new_surface, to_f32_dpi};
use crate::motion::Glide;
use crate::paint::Painter;
use crate::panel_visual::{pixels_of, scale_of};

const MAKE_ROOM: Duration = Duration::from_millis(180);
const LIFT: Duration = Duration::from_millis(120);
const LIFTED: f32 = 1.08;

struct Pixels {
    left: f32,
    top: f32,
    size: Vector2,
}

impl Pixels {
    fn of(area: Area, scale: f32) -> Self {
        let edge = |dips: f32| (dips * scale).round();
        let (left, top) = (edge(area.left), edge(area.top));
        Self {
            left,
            top,
            size: Vector2::new(
                edge(area.left + area.width) - left,
                edge(area.top + area.height) - top,
            ),
        }
    }
}

struct LooseTile {
    index: usize,
    slot: usize,
    sprite: SpriteVisual,
}

/// The tiles of a grid while one of them is dragged. They are drawn once and the compositor moves
/// them.
pub(crate) struct PanelDrag {
    layer: ContainerVisual,
    grid: TileGrid,
    tiles: Vec<LooseTile>,
    held: usize,
    scale: f32,
}

impl PanelDrag {
    pub(crate) fn new(
        glass: &Glass,
        scene: &Scene,
        grid: &TileGrid,
        held: usize,
        dpi: u32,
    ) -> Result<Self> {
        let compositor = &glass.compositor;
        let scale = scale_of(dpi);
        let bounds = grid.bounds().unwrap_or(Area::new(0.0, 0.0, 0.0, 0.0));
        let drawn = Pixels::of(bounds, scale);
        let surface = new_surface(&glass.graphics)?;
        surface.Resize(pixels_of(drawn.size))?;
        draw_on(&surface, to_f32_dpi(dpi), |context| {
            let origin = Point {
                x: -drawn.left / scale,
                y: -drawn.top / scale,
            };
            Painter::new(context, glass.text())?.paint_shapes(scene.grid_tiles(), origin)
        })?;
        let view = Pixels::of(grid.view, scale);
        let layer = compositor.CreateContainerVisual()?;
        layer.SetOffset(Vector3::new(view.left, view.top, 0.0))?;
        layer.SetSize(view.size)?;
        layer.SetClip(&compositor.CreateInsetClip()?)?;
        let mut dragging = Self {
            layer,
            grid: grid.clone(),
            tiles: Vec::new(),
            held,
            scale,
        };
        for (index, cell) in grid.in_view() {
            let place = Pixels::of(cell.area, scale);
            let corner = Vector2::new(drawn.left - place.left, drawn.top - place.top);
            let sprite = cut_out(glass, &surface, corner)?;
            sprite.SetSize(place.size)?;
            sprite.SetCenterPoint(Vector3::new(place.size.x / 2.0, place.size.y / 2.0, 0.0))?;
            sprite.SetOffset(dragging.place_of(Point {
                x: cell.area.left,
                y: cell.area.top,
            }))?;
            dragging.tiles.push(LooseTile {
                index,
                slot: index,
                sprite,
            });
        }
        dragging.stack()?;
        dragging.lift(glass, LIFTED)?;
        Ok(dragging)
    }

    pub(crate) const fn layer(&self) -> &ContainerVisual {
        &self.layer
    }

    /// What the page leaves empty for the tiles.
    pub(crate) fn hole(&self) -> Option<Area> {
        let bounds = self.grid.bounds()?;
        let view = self.grid.view;
        let top = bounds.top.max(view.top);
        let bottom = (bounds.top + bounds.height).min(view.top + view.height);
        Some(Area::new(bounds.left, top, bounds.width, bottom - top))
    }

    pub(crate) fn arrange(&mut self, glass: &Glass, drag: &GridDrag, held_at: Point) -> Result<()> {
        self.make_room(glass, drag)?;
        let place = self.place_of(held_at);
        self.held_tile().map_or(Ok(()), |tile| {
            tile.sprite.StopAnimation(&"Offset".into())?;
            tile.sprite.SetOffset(place)
        })
    }

    pub(crate) fn land(&mut self, glass: &Glass, drag: &GridDrag) -> Result<()> {
        self.make_room(glass, drag)?;
        self.lift(glass, 1.0)?;
        let Some(place) = self.slot_place(drag.slot_of(self.held)) else {
            return Ok(());
        };
        self.held_tile().map_or(Ok(()), |tile| {
            Glide::over(&glass.compositor, MAKE_ROOM)?.vector(&tile.sprite.cast()?, "Offset", place)
        })
    }

    fn make_room(&mut self, glass: &Glass, drag: &GridDrag) -> Result<()> {
        for position in 0..self.tiles.len() {
            let LooseTile { index, slot, .. } = self.tiles[position];
            let wanted = drag.slot_of(index);
            if index == self.held || slot == wanted {
                continue;
            }
            if let Some(place) = self.slot_place(wanted) {
                let tile = &mut self.tiles[position];
                tile.slot = wanted;
                Glide::over(&glass.compositor, MAKE_ROOM)?.vector(
                    &tile.sprite.cast()?,
                    "Offset",
                    place,
                )?;
            }
        }
        Ok(())
    }

    fn lift(&self, glass: &Glass, scale: f32) -> Result<()> {
        self.held_tile().map_or(Ok(()), |tile| {
            let lifted = Vector3::new(scale, scale, 1.0);
            Glide::over(&glass.compositor, LIFT)?.vector(&tile.sprite.cast()?, "Scale", lifted)
        })
    }

    /// The held one goes above the rest.
    fn stack(&self) -> Result<()> {
        let children = self.layer.Children()?;
        for tile in &self.tiles {
            if tile.index == self.held {
                children.InsertAtTop(&tile.sprite)?;
            } else {
                children.InsertAtBottom(&tile.sprite)?;
            }
        }
        Ok(())
    }

    fn held_tile(&self) -> Option<&LooseTile> {
        self.tiles.iter().find(|tile| tile.index == self.held)
    }

    fn slot_place(&self, slot: usize) -> Option<Vector3> {
        let area = self.grid.cells.get(slot)?.area;
        Some(self.place_of(Point {
            x: area.left,
            y: area.top,
        }))
    }

    fn place_of(&self, corner: Point) -> Vector3 {
        let view = Pixels::of(self.grid.view, self.scale);
        Vector3::new(
            (corner.x * self.scale).round() - view.left,
            (corner.y * self.scale).round() - view.top,
            0.0,
        )
    }
}

/// Shows the part of the surface that starts at the opposite of `corner`.
fn cut_out(
    glass: &Glass,
    surface: &CompositionDrawingSurface,
    corner: Vector2,
) -> Result<SpriteVisual> {
    let brush = glass.compositor.CreateSurfaceBrushWithSurface(surface)?;
    brush.SetStretch(CompositionStretch::None)?;
    brush.SetHorizontalAlignmentRatio(0.0)?;
    brush.SetVerticalAlignmentRatio(0.0)?;
    brush.SetOffset(corner)?;
    let sprite = glass.compositor.CreateSpriteVisual()?;
    sprite.SetBrush(&brush)?;
    Ok(sprite)
}
