use crate::scene::{Area, Color, Shape};

#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub id: String,
    pub area: Area,
    pub icon: Area,
    pub shapes: Vec<Shape>,
    pub active: bool,
    pub mark: Option<Mark>,
    pub lane: Lane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Fixed,
    Pinned,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub area: Area,
    pub fill: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub scale: f32,
    pub raise: f32,
}

impl Pose {
    pub const fn of(active: bool, hovered: bool) -> Self {
        match (active, hovered) {
            (false, false) => Self {
                scale: 1.0,
                raise: 0.0,
            },
            (true, false) => Self {
                scale: 1.06,
                raise: 1.5,
            },
            (false, true) => Self {
                scale: 1.07,
                raise: 2.0,
            },
            (true, true) => Self {
                scale: 1.09,
                raise: 2.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_tile_keeps_its_size_and_place() {
        assert_eq!(
            Pose::of(false, false),
            Pose {
                scale: 1.0,
                raise: 0.0
            }
        );
    }

    #[test]
    fn hovering_the_active_tile_does_not_add_both_poses() {
        let active = Pose::of(true, false);
        let hovered = Pose::of(false, true);
        let both = Pose::of(true, true);
        assert!(both.scale > active.scale && both.scale > hovered.scale);
        assert!(both.scale < active.scale * hovered.scale);
        assert!(both.raise < active.raise + hovered.raise);
    }
}
