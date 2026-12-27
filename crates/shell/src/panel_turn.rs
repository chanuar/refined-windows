use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::{
    CompositionSurfaceBrush, Compositor, ContainerVisual, InsetClip, SpriteVisual,
};
use windows::core::{Interface, Result};

use refined_windows_core::scene_change::Turn;

use crate::motion::Glide;

pub(crate) const TURN: Duration = Duration::from_millis(220);
const LEAVE: Duration = Duration::from_millis(120);
const SLIDE_DIPS: f32 = 28.0;

pub(crate) struct Picture<'a> {
    pub(crate) brush: &'a CompositionSurfaceBrush,
    pub(crate) size: Vector2,
}

/// In pixels, what the old and the new picture share at each end.
#[derive(Clone, Copy)]
pub(crate) struct Ends {
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

/// The shared top follows the upper edge of the panel and the shared bottom the lower one, while
/// what changes between them fades from one picture to the other.
pub(crate) fn turn_between(
    compositor: &Compositor,
    before: &Picture<'_>,
    after: &Picture<'_>,
    ends: Ends,
    turn: Option<Turn>,
    scale: f32,
) -> Result<ContainerVisual> {
    let pages = compositor.CreateContainerVisual()?;
    fill_parent(&pages)?;
    let layers = pages.Children()?;

    let middle = compositor.CreateContainerVisual()?;
    fill_parent(&middle)?;
    middle.SetClip(&clip_of(compositor, ends)?)?;
    let leaving = sprite_of(compositor, before)?;
    let entering = sprite_of(compositor, after)?;
    for page in [&leaving, &entering] {
        page.SetClip(&clip_of(
            compositor,
            Ends {
                top: 0.0,
                bottom: ends.bottom,
            },
        )?)?;
    }
    middle.Children()?.InsertAtTop(&leaving)?;
    middle.Children()?.InsertAtTop(&entering)?;
    layers.InsertAtTop(&middle)?;

    let top = compositor.CreateContainerVisual()?;
    top.SetSize(Vector2::new(after.size.x, ends.top))?;
    top.SetClip(&compositor.CreateInsetClip()?)?;
    top.Children()?
        .InsertAtTop(&sprite_of(compositor, after)?)?;
    layers.InsertAtTop(&top)?;

    let bottom = compositor.CreateContainerVisual()?;
    bottom.SetSize(Vector2::new(after.size.x, ends.bottom))?;
    bottom.SetRelativeOffsetAdjustment(Vector3::new(0.0, 1.0, 0.0))?;
    bottom.SetAnchorPoint(Vector2::new(0.0, 1.0))?;
    bottom.SetClip(&compositor.CreateInsetClip()?)?;
    let end = sprite_of(compositor, after)?;
    end.SetOffset(Vector3::new(0.0, ends.bottom - after.size.y, 0.0))?;
    bottom.Children()?.InsertAtTop(&end)?;
    layers.InsertAtTop(&bottom)?;

    let slide = SLIDE_DIPS * scale;
    let from = match turn {
        Some(Turn::Forward) => slide,
        Some(Turn::Backward) => -slide,
        Some(Turn::Fade) | None => 0.0,
    };
    entering.SetOpacity(0.0)?;
    entering.SetOffset(Vector3::new(from, 0.0, 0.0))?;
    let enter = Glide::over(compositor, TURN)?;
    enter.number(&entering.cast()?, "Opacity", 1.0)?;
    enter.vector(&entering.cast()?, "Offset", Vector3::default())?;
    let leave = Glide::over(compositor, LEAVE)?;
    leave.number(&leaving.cast()?, "Opacity", 0.0)?;
    leave.vector(&leaving.cast()?, "Offset", Vector3::new(-from, 0.0, 0.0))?;
    Ok(pages)
}

fn fill_parent(visual: &ContainerVisual) -> Result<()> {
    visual.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))
}

fn clip_of(compositor: &Compositor, ends: Ends) -> Result<InsetClip> {
    let clip = compositor.CreateInsetClip()?;
    clip.SetTopInset(ends.top)?;
    clip.SetBottomInset(ends.bottom)?;
    Ok(clip)
}

fn sprite_of(compositor: &Compositor, picture: &Picture<'_>) -> Result<SpriteVisual> {
    let sprite = compositor.CreateSpriteVisual()?;
    sprite.SetSize(picture.size)?;
    sprite.SetBrush(picture.brush)?;
    Ok(sprite)
}
