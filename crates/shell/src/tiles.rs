use std::time::{Duration, Instant};

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Graphics::SizeInt32;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionDrawingSurface, ContainerVisual, RectangleClip, SpriteVisual,
};
use windows::core::{Interface, Result};

use refined_windows_core::dock_drag::Arrangement;
use refined_windows_core::scene::{Area, Color as SceneColor, Point, Shape};
use refined_windows_core::tile::{Mark, Pose, Tile, Touch};

use crate::glass::{Glass, STANDARD_DPI, draw_on, new_surface, round_corners};
use crate::motion::{Glide, hops};
use crate::paint::Painter;
use crate::panel_visual::animations_enabled;
use crate::shell::dips_to_whole;

const SINK: Duration = Duration::from_millis(80);
const ENTER: Duration = Duration::from_millis(160);
const RETURN: Duration = Duration::from_millis(220);
pub(crate) const MAKE_ROOM: Duration = Duration::from_millis(200);
const APPEARING_SCALE: f32 = 0.6;
const OVERSAMPLING: f32 = 2.0;
const SAME_SCALE: f32 = 0.001;
/// Moving the anchor lifts the icon on top of its pose, so both can change at the same time.
const LIFT: &str = "AnchorPoint.Y";
const HOP_HEIGHT: f32 = 0.19;

/// Where the row stands, with its middle at zero.
#[derive(Clone, Copy)]
pub(crate) struct Ground {
    pub(crate) origin: Point,
    pub(crate) scale: f32,
}

pub(crate) struct TileLayer {
    visual: ContainerVisual,
    tiles: Vec<TileVisual>,
    leaving: Vec<Leaving>,
    hovered: Option<String>,
    pressed: Option<String>,
    held: Option<String>,
    ground: Ground,
}

struct Leaving {
    slot: ContainerVisual,
    gone_at: Instant,
}

struct TileVisual {
    id: String,
    slot: ContainerVisual,
    place: Option<Vector3>,
    detour: Option<f32>,
    icon: SpriteVisual,
    surface: CompositionDrawingSurface,
    mark: MarkVisual,
    second_mark: MarkVisual,
    icon_home: Vector2,
    scale: f32,
    drawn: Option<Vec<Shape>>,
    active: bool,
    pose: Option<Pose>,
    hopping: bool,
}

struct MarkVisual {
    sprite: SpriteVisual,
    clip: RectangleClip,
    brush: CompositionColorBrush,
    shown: Option<Mark>,
}

impl TileLayer {
    pub(crate) fn new(glass: &Glass) -> Result<Self> {
        Ok(Self {
            visual: glass.compositor.CreateContainerVisual()?,
            tiles: Vec::new(),
            leaving: Vec::new(),
            hovered: None,
            pressed: None,
            held: None,
            ground: Ground {
                origin: Point { x: 0.0, y: 0.0 },
                scale: 1.0,
            },
        })
    }

    pub(crate) const fn visual(&self) -> &ContainerVisual {
        &self.visual
    }

    pub(crate) fn update(
        &mut self,
        glass: &Glass,
        tiles: &[Tile],
        ground: Ground,
        moving: bool,
    ) -> Result<()> {
        self.ground = ground;
        self.forget_gone(Instant::now())?;
        self.remove_missing(glass, tiles, moving)?;
        for tile in tiles {
            let index = self.position_of(glass, tile)?;
            let touch = self.touch_of(&tile.id);
            self.tiles[index].update(glass, tile, ground, moving, touch)?;
        }
        Ok(())
    }

    pub(crate) fn hover(&mut self, glass: &Glass, id: Option<&str>) -> Result<()> {
        let held = self.held.clone();
        let id = held.as_deref().or(id);
        if id == self.hovered.as_deref() {
            return Ok(());
        }
        self.pressed.take_if(|pressed| Some(pressed.as_str()) != id);
        self.hovered = id.map(str::to_owned);
        self.pose_all(glass)
    }

    pub(crate) fn press(&mut self, glass: &Glass, id: Option<&str>) -> Result<()> {
        if id == self.pressed.as_deref() {
            return Ok(());
        }
        self.pressed = id.map(str::to_owned);
        self.pose_all(glass)
    }

    /// Until the app opens a window, for a few seconds at most.
    pub(crate) fn hop(&mut self, glass: &Glass, id: &str) -> Result<()> {
        self.shown(id).map_or(Ok(()), |tile| tile.hop(glass))
    }

    fn touch_of(&self, id: &str) -> Touch {
        if self.pressed.as_deref() == Some(id) {
            Touch::Pressed
        } else if self.hovered.as_deref() == Some(id) {
            Touch::Hovered
        } else {
            Touch::Away
        }
    }

    fn pose_all(&mut self, glass: &Glass) -> Result<()> {
        for index in 0..self.tiles.len() {
            let touch = self.touch_of(&self.tiles[index].id);
            self.tiles[index].pose(glass, touch)?;
        }
        Ok(())
    }

    pub(crate) fn arrange(
        &mut self,
        glass: &Glass,
        tiles: &[Tile],
        arrangement: &Arrangement,
    ) -> Result<()> {
        let Some(held) = tiles.get(arrangement.held) else {
            return Ok(());
        };
        if self.held.as_ref() != Some(&held.id) {
            self.held = Some(held.id.clone());
            self.bring_to_front(&held.id)?;
            self.press(glass, None)?;
            self.hover(glass, None)?;
        }
        let ground = self.ground;
        for (tile, &left) in tiles.iter().zip(&arrangement.lefts) {
            let place = slot_offset(left, tile.area.top, ground);
            let Some(shown) = self.shown(&tile.id) else {
                continue;
            };
            shown.detour = Some(left);
            if tile.id == held.id {
                shown.put(place)?;
            } else {
                shown.glide_to(glass, place)?;
            }
        }
        Ok(())
    }

    pub(crate) fn return_home(&mut self, glass: &Glass, tiles: &[Tile]) -> Result<()> {
        self.held = None;
        let ground = self.ground;
        for tile in tiles {
            if let Some(shown) = self.shown(&tile.id) {
                shown.detour = None;
                let home = slot_offset(tile.area.left, tile.area.top, ground);
                shown.glide_to(glass, home)?;
            }
        }
        Ok(())
    }

    fn shown(&mut self, id: &str) -> Option<&mut TileVisual> {
        self.tiles.iter_mut().find(|shown| shown.id == id)
    }

    fn bring_to_front(&self, id: &str) -> Result<()> {
        let Some(shown) = self.tiles.iter().find(|shown| shown.id == id) else {
            return Ok(());
        };
        let children = self.visual.Children()?;
        children.Remove(&shown.slot)?;
        children.InsertAtTop(&shown.slot)
    }

    pub(crate) fn rest(&mut self) -> Result<()> {
        self.forget_leaving()?;
        self.pressed = None;
        let hovered = self.hovered.take();
        let Some(tile) = self
            .tiles
            .iter_mut()
            .find(|tile| Some(&tile.id) == hovered.as_ref())
        else {
            return Ok(());
        };
        tile.place(Pose::of(tile.active, Touch::Away))
    }

    fn remove_missing(&mut self, glass: &Glass, tiles: &[Tile], moving: bool) -> Result<()> {
        let missing = self
            .tiles
            .extract_if(.., |shown| !tiles.iter().any(|tile| tile.id == shown.id));
        let gone_at = Instant::now() + MAKE_ROOM;
        for tile in missing {
            if moving {
                tile.vanish(glass)?;
                self.leaving.push(Leaving {
                    slot: tile.slot,
                    gone_at,
                });
            } else {
                self.visual.Children()?.Remove(&tile.slot)?;
            }
        }
        Ok(())
    }

    pub(crate) fn forget_gone(&mut self, now: Instant) -> Result<()> {
        let children = self.visual.Children()?;
        self.leaving
            .extract_if(.., |leaving| leaving.gone_at <= now)
            .try_for_each(|leaving| children.Remove(&leaving.slot))
    }

    fn forget_leaving(&mut self) -> Result<()> {
        let children = self.visual.Children()?;
        self.leaving
            .drain(..)
            .try_for_each(|leaving| children.Remove(&leaving.slot))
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
        let mark = MarkVisual::new(glass)?;
        let second_mark = MarkVisual::new(glass)?;
        let children = slot.Children()?;
        children.InsertAtTop(&mark.sprite)?;
        children.InsertAtTop(&second_mark.sprite)?;
        children.InsertAtTop(&icon)?;
        Ok(Self {
            id,
            slot,
            place: None,
            detour: None,
            icon,
            surface,
            mark,
            second_mark,
            icon_home: Vector2::new(0.0, 0.0),
            scale: 0.0,
            drawn: None,
            active: false,
            pose: None,
            hopping: false,
        })
    }

    fn update(
        &mut self,
        glass: &Glass,
        tile: &Tile,
        ground: Ground,
        moving: bool,
        touch: Touch,
    ) -> Result<()> {
        let left = self.detour.unwrap_or(tile.area.left);
        let place = slot_offset(left, tile.area.top, ground);
        let appears = moving && self.place.is_none();
        if moving && !appears {
            self.glide_to(glass, place)?;
        } else {
            self.put(place)?;
        }
        self.active = tile.active;
        let resized = (self.scale - ground.scale).abs() > SAME_SCALE;
        if resized {
            self.resize(tile, ground.scale)?;
        }
        self.center_icon(glass, tile, moving)?;
        if appears {
            self.appear(glass)?;
        }
        self.draw(glass, tile)?;
        self.pose(glass, touch)?;
        if tile.mark.is_some() {
            self.land(glass)?;
        }
        self.show_marks(glass, tile, resized)
    }

    fn put(&mut self, place: Vector3) -> Result<()> {
        if self.place == Some(place) {
            return Ok(());
        }
        self.slot.StopAnimation(&"Offset".into())?;
        self.slot.SetOffset(place)?;
        self.place = Some(place);
        Ok(())
    }

    fn glide_to(&mut self, glass: &Glass, place: Vector3) -> Result<()> {
        if self.place == Some(place) {
            return Ok(());
        }
        Glide::over(&glass.compositor, MAKE_ROOM)?.vector(&self.slot.cast()?, "Offset", place)?;
        self.place = Some(place);
        Ok(())
    }

    fn appear(&self, glass: &Glass) -> Result<()> {
        self.slot
            .SetScale(Vector3::new(APPEARING_SCALE, APPEARING_SCALE, 1.0))?;
        self.slot.SetOpacity(0.0)?;
        self.grow_or_shrink(glass, 1.0, 1.0)
    }

    fn vanish(&self, glass: &Glass) -> Result<()> {
        self.grow_or_shrink(glass, APPEARING_SCALE, 0.0)
    }

    fn grow_or_shrink(&self, glass: &Glass, scale: f32, opacity: f32) -> Result<()> {
        let glide = Glide::over(&glass.compositor, MAKE_ROOM)?;
        let slot = self.slot.cast()?;
        glide.vector(&slot, "Scale", Vector3::new(scale, scale, 1.0))?;
        glide.number(&slot, "Opacity", opacity)
    }

    fn resize(&mut self, tile: &Tile, scale: f32) -> Result<()> {
        self.scale = scale;
        self.drawn = None;
        self.pose = None;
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

    /// The slots get narrower as apps open, so the icon moves inside its slot.
    fn center_icon(&mut self, glass: &Glass, tile: &Tile, moving: bool) -> Result<()> {
        let home = Vector2::new(
            ((tile.icon.left - tile.area.left) * self.scale).round(),
            ((tile.icon.top - tile.area.top) * self.scale).round(),
        );
        if self.icon_home == home {
            return Ok(());
        }
        self.icon_home = home;
        self.slot.SetCenterPoint(Vector3::new(
            tile.area.width * self.scale / 2.0,
            tile.area.height * self.scale / 2.0,
            0.0,
        ))?;
        let Some(pose) = self.pose.filter(|_| moving) else {
            self.pose = None;
            return Ok(());
        };
        let glide = Glide::over(&glass.compositor, MAKE_ROOM)?;
        glide.vector(&self.icon.cast()?, "Offset", self.offset_for(pose))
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

    fn hop(&mut self, glass: &Glass) -> Result<()> {
        if self.mark.shown.is_some() || !animations_enabled() {
            return Ok(());
        }
        self.hopping = true;
        self.icon
            .StartAnimation(&LIFT.into(), &hops(&glass.compositor, HOP_HEIGHT)?)
    }

    fn land(&mut self, glass: &Glass) -> Result<()> {
        if !std::mem::take(&mut self.hopping) {
            return Ok(());
        }
        Glide::over(&glass.compositor, RETURN)?.number(&self.icon.cast()?, LIFT, 0.0)
    }

    fn pose(&mut self, glass: &Glass, touch: Touch) -> Result<()> {
        let pose = Pose::of(self.active, touch);
        if self.pose == Some(pose) {
            return Ok(());
        }
        if self.pose.is_none() {
            return self.place(pose);
        }
        let duration = match touch {
            Touch::Pressed => SINK,
            Touch::Hovered => ENTER,
            Touch::Away => RETURN,
        };
        let glide = Glide::over(&glass.compositor, duration)?;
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

    fn show_marks(&mut self, glass: &Glass, tile: &Tile, resized: bool) -> Result<()> {
        self.mark
            .show(glass, tile.area, tile.mark, self.scale, resized)?;
        self.second_mark
            .show(glass, tile.area, tile.second_mark, self.scale, resized)
    }
}

impl MarkVisual {
    fn new(glass: &Glass) -> Result<Self> {
        let compositor = &glass.compositor;
        let sprite = compositor.CreateSpriteVisual()?;
        let brush = compositor.CreateColorBrush()?;
        sprite.SetBrush(&brush)?;
        sprite.SetOpacity(0.0)?;
        let clip = compositor.CreateRectangleClip()?;
        sprite.SetClip(&clip)?;
        Ok(Self {
            sprite,
            clip,
            brush,
            shown: None,
        })
    }

    fn show(
        &mut self,
        glass: &Glass,
        slot: Area,
        mark: Option<Mark>,
        scale: f32,
        resized: bool,
    ) -> Result<()> {
        if self.shown == mark && !resized {
            return Ok(());
        }
        let at_once = Glide::at_once(&glass.compositor)?;
        let gently = Glide::over(&glass.compositor, RETURN)?;
        let fade = if resized { &at_once } else { &gently };
        let reshape = if resized || self.shown.is_none() {
            &at_once
        } else {
            &gently
        };
        self.shown = mark;
        let sprite = self.sprite.cast()?;
        let Some(mark) = mark else {
            return fade.number(&sprite, "Opacity", 0.0);
        };
        let height = (mark.area.height * scale).round();
        let left = (mark.area.left - slot.left) * scale;
        let right = left + mark.area.width * scale;
        self.sprite
            .SetSize(Vector2::new((slot.width * scale).round(), height))?;
        self.sprite.SetOffset(Vector3::new(
            0.0,
            ((mark.area.top - slot.top) * scale).round(),
            0.0,
        ))?;
        self.clip.SetBottom(height)?;
        round_corners(&self.clip, height / 2.0)?;
        let clip = self.clip.cast()?;
        reshape.number(&clip, "Left", left.round())?;
        reshape.number(&clip, "Right", right.round())?;
        reshape.color(&self.brush.cast()?, "Color", mark_color(mark.fill))?;
        fade.number(&sprite, "Opacity", 1.0)
    }
}

fn slot_offset(left: f32, top: f32, Ground { origin, scale }: Ground) -> Vector3 {
    Vector3::new(
        ((origin.x + left) * scale).round(),
        ((origin.y + top) * scale).round(),
        0.0,
    )
}

fn surface_side(pixels: f32) -> i32 {
    i32::try_from(dips_to_whole(pixels * OVERSAMPLING)).unwrap_or(1)
}

pub(crate) const fn mark_color(color: SceneColor) -> Color {
    Color {
        A: color.alpha,
        R: color.red,
        G: color.green,
        B: color.blue,
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_core::tile::Lane;

    use super::*;

    const fn ground(scale: f32) -> Ground {
        Ground {
            origin: Point { x: 0.0, y: 0.0 },
            scale,
        }
    }

    fn row(ids: &str) -> Vec<Tile> {
        let mut left = 6.0;
        ids.chars()
            .map(|id| {
                let area = Area::new(left, 0.0, 40.0, 36.0);
                left += 40.0;
                Tile {
                    id: id.to_string(),
                    area,
                    icon: Area::new(area.left + 7.0, 4.0, 26.0, 26.0),
                    shapes: Vec::new(),
                    active: false,
                    mark: None,
                    second_mark: None,
                    lane: Lane::Pinned,
                }
            })
            .collect()
    }

    fn lefts(layer: &TileLayer, ids: &str) -> Vec<i32> {
        ids.chars()
            .filter_map(|id| layer.tiles.iter().find(|tile| tile.id == id.to_string()))
            .filter_map(|tile| tile.place)
            .map(|place| i32::try_from(dips_to_whole(place.x)).unwrap())
            .collect()
    }

    #[test]
    #[ignore = "needs a desktop session with composition"]
    fn dropped_tiles_stay_put_when_the_dock_takes_the_new_order() {
        let glass = Glass::new().unwrap();
        let mut layer = TileLayer::new(&glass).unwrap();
        let before = row("abc");
        layer.update(&glass, &before, ground(1.5), false).unwrap();
        assert_eq!(lefts(&layer, "abc"), [9, 69, 129]);
        let held = Arrangement {
            held: 0,
            lefts: vec![50.0, 6.0, 86.0],
        };
        layer.arrange(&glass, &before, &held).unwrap();
        assert_eq!(lefts(&layer, "abc"), [75, 9, 129]);
        layer.hover(&glass, Some("c")).unwrap();
        assert_eq!(layer.hovered.as_deref(), Some("a"));
        let after = row("bac");
        layer.update(&glass, &after, ground(1.5), false).unwrap();
        assert_eq!(lefts(&layer, "abc"), [75, 9, 129]);
        layer.return_home(&glass, &after).unwrap();
        assert_eq!(lefts(&layer, "bac"), [9, 69, 129]);
        layer.hover(&glass, Some("c")).unwrap();
        assert_eq!(layer.hovered.as_deref(), Some("c"));
    }

    #[test]
    #[ignore = "needs a desktop session with composition"]
    fn a_pressed_tile_rises_when_let_go_and_when_the_pointer_leaves() {
        let glass = Glass::new().unwrap();
        let mut layer = TileLayer::new(&glass).unwrap();
        layer
            .update(&glass, &row("ab"), ground(1.0), false)
            .unwrap();
        layer.hover(&glass, Some("a")).unwrap();
        layer.press(&glass, Some("a")).unwrap();
        assert_eq!(layer.touch_of("a"), Touch::Pressed);
        assert_eq!(layer.touch_of("b"), Touch::Away);
        layer.press(&glass, None).unwrap();
        assert_eq!(layer.touch_of("a"), Touch::Hovered);
        layer.press(&glass, Some("a")).unwrap();
        layer.hover(&glass, None).unwrap();
        layer.hover(&glass, Some("a")).unwrap();
        assert_eq!(layer.touch_of("a"), Touch::Hovered);
    }

    #[test]
    #[ignore = "needs a desktop session with composition"]
    fn a_tile_hops_only_until_its_app_has_a_window() {
        let glass = Glass::new().unwrap();
        let mut layer = TileLayer::new(&glass).unwrap();
        let mut tiles = row("a");
        layer.update(&glass, &tiles, ground(1.0), false).unwrap();
        layer.hop(&glass, "a").unwrap();
        assert_eq!(layer.tiles[0].hopping, animations_enabled());
        tiles[0].mark = Some(Mark {
            area: Area::new(10.0, 33.0, 6.0, 3.0),
            fill: SceneColor::white(255),
        });
        layer.update(&glass, &tiles, ground(1.0), false).unwrap();
        assert!(!layer.tiles[0].hopping);
        layer.hop(&glass, "a").unwrap();
        assert!(!layer.tiles[0].hopping);
    }

    #[test]
    #[ignore = "needs a desktop session with composition"]
    fn a_tile_that_leaves_stays_until_it_has_faded() {
        let glass = Glass::new().unwrap();
        let mut layer = TileLayer::new(&glass).unwrap();
        let shown = |layer: &TileLayer| layer.visual.Children().unwrap().Count().unwrap();
        layer
            .update(&glass, &row("abc"), ground(1.0), false)
            .unwrap();
        layer.update(&glass, &row("ac"), ground(1.0), true).unwrap();
        assert_eq!(lefts(&layer, "ac"), [6, 46]);
        assert_eq!(shown(&layer), 3);
        layer.forget_gone(Instant::now() + MAKE_ROOM).unwrap();
        assert_eq!(shown(&layer), 2);
        layer.update(&glass, &row("a"), ground(1.0), false).unwrap();
        assert_eq!(shown(&layer), 1);
    }

    #[test]
    #[ignore = "needs a desktop session with composition"]
    fn cancelled_tiles_return_to_their_slots() {
        let glass = Glass::new().unwrap();
        let mut layer = TileLayer::new(&glass).unwrap();
        let tiles = row("abc");
        layer.update(&glass, &tiles, ground(1.0), false).unwrap();
        let held = Arrangement {
            held: 2,
            lefts: vec![46.0, 86.0, 6.0],
        };
        layer.arrange(&glass, &tiles, &held).unwrap();
        assert_eq!(lefts(&layer, "abc"), [46, 86, 6]);
        layer.return_home(&glass, &tiles).unwrap();
        assert_eq!(lefts(&layer, "abc"), [6, 46, 86]);
    }
}
