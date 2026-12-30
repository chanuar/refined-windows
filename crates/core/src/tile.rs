use crate::scene::{Area, Color, Shape};

#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub id: String,
    pub area: Area,
    pub icon: Area,
    pub shapes: Vec<Shape>,
    pub active: bool,
    pub mark: Option<Mark>,
    /// Next to the other one while the app has more than one window.
    pub second_mark: Option<Mark>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Away,
    Hovered,
    Pressed,
}

impl Pose {
    pub const fn of(active: bool, touch: Touch) -> Self {
        match (active, touch) {
            (false, Touch::Away) => Self {
                scale: 1.0,
                raise: 0.0,
            },
            (true, Touch::Away) => Self {
                scale: 1.06,
                raise: 1.5,
            },
            (false, Touch::Hovered) => Self {
                scale: 1.07,
                raise: 2.0,
            },
            (true, Touch::Hovered) => Self {
                scale: 1.09,
                raise: 2.0,
            },
            (_, Touch::Pressed) => Self {
                scale: 0.9,
                raise: 0.0,
            },
        }
    }
}

pub fn same_places(one: &[Tile], other: &[Tile]) -> bool {
    one.iter()
        .map(|tile| (&tile.id, tile.area))
        .eq(other.iter().map(|tile| (&tile.id, tile.area)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_tile_keeps_its_size_and_place() {
        assert_eq!(
            Pose::of(false, Touch::Away),
            Pose {
                scale: 1.0,
                raise: 0.0
            }
        );
    }

    #[test]
    fn only_a_change_of_order_or_width_moves_the_tiles() {
        let tile = |id: &str, left, active| Tile {
            id: id.to_owned(),
            area: Area::new(left, 0.0, 44.0, 36.0),
            icon: Area::new(left + 9.0, 4.0, 26.0, 26.0),
            shapes: Vec::new(),
            active,
            mark: None,
            second_mark: None,
            lane: Lane::Pinned,
        };
        let row = [tile("a", 6.0, false), tile("b", 50.0, false)];
        assert!(same_places(
            &row,
            &[tile("a", 6.0, true), tile("b", 50.0, false)]
        ));
        assert!(!same_places(
            &row,
            &[tile("b", 6.0, false), tile("a", 50.0, false)]
        ));
        assert!(!same_places(&row, &row[..1]));
    }

    #[test]
    fn hovering_the_active_tile_does_not_add_both_poses() {
        let active = Pose::of(true, Touch::Away);
        let hovered = Pose::of(false, Touch::Hovered);
        let both = Pose::of(true, Touch::Hovered);
        assert!(both.scale > active.scale && both.scale > hovered.scale);
        assert!(both.scale < active.scale * hovered.scale);
        assert!(both.raise < active.raise + hovered.raise);
    }

    #[test]
    fn a_pressed_tile_sinks_below_its_place() {
        for active in [false, true] {
            let pressed = Pose::of(active, Touch::Pressed);
            let away = Pose::of(active, Touch::Away);
            assert!(pressed.scale < away.scale.min(1.0));
            assert!(pressed.raise <= away.raise);
        }
    }
}
