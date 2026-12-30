use std::ops::RangeInclusive;

use crate::scene::Point;
use crate::tile::{Lane, Tile};

#[derive(Debug, Clone, PartialEq)]
pub struct Arrangement {
    pub held: usize,
    pub lefts: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropSpot {
    pub moved: String,
    pub onto: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    NotDragging,
    Started(Arrangement),
    Moved(Arrangement),
    Lost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Release {
    Click,
    Swallowed,
    Dropped(Option<DropSpot>),
}

#[derive(Debug, Clone, PartialEq)]
struct Grip {
    id: String,
    offset: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum Phase {
    #[default]
    Idle,
    PressedElsewhere,
    Pressed {
        grip: Grip,
        screen_x: i32,
    },
    Dragging {
        grip: Grip,
        onto: String,
    },
    Cancelled,
}

#[derive(Debug, Default)]
pub struct DockDrag {
    phase: Phase,
}

impl DockDrag {
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, Phase::Dragging { .. })
    }

    pub fn press(&mut self, tiles: &[Tile], point: Point, screen_x: i32) -> bool {
        let pressed = tiles
            .iter()
            .find(|tile| tile.lane != Lane::Fixed && tile.area.contains(point));
        self.phase = pressed.map_or(Phase::PressedElsewhere, |tile| Phase::Pressed {
            grip: Grip {
                id: tile.id.clone(),
                offset: point.x - tile.area.left,
            },
            screen_x,
        });
        pressed.is_some()
    }

    pub fn press_elsewhere(&mut self) {
        self.phase = Phase::PressedElsewhere;
    }

    pub fn pointer_moved(
        &mut self,
        tiles: &[Tile],
        scene_x: f32,
        screen_x: i32,
        threshold: u32,
    ) -> Step {
        if let Phase::Pressed {
            grip,
            screen_x: pressed_at,
        } = &self.phase
        {
            if screen_x.abs_diff(*pressed_at) <= threshold {
                return Step::NotDragging;
            }
            self.phase = Phase::Dragging {
                onto: grip.id.clone(),
                grip: grip.clone(),
            };
            return match self.follow(tiles, scene_x) {
                Step::Moved(arrangement) => Step::Started(arrangement),
                other => other,
            };
        }
        self.follow(tiles, scene_x)
    }

    pub fn follow(&mut self, tiles: &[Tile], scene_x: f32) -> Step {
        let Phase::Dragging { grip, onto } = &mut self.phase else {
            return Step::NotDragging;
        };
        let held = tiles
            .iter()
            .position(|tile| tile.id == grip.id && tile.lane != Lane::Fixed);
        let Some(held) = held else {
            self.phase = Phase::Cancelled;
            return Step::Lost;
        };
        let lane = lane_around(tiles, held);
        let left = (scene_x - grip.offset)
            .min(tiles[*lane.end()].area.left)
            .max(tiles[*lane.start()].area.left);
        let drop = drop_index(tiles, held, left);
        onto.clone_from(&tiles[drop].id);
        Step::Moved(Arrangement {
            held,
            lefts: lefts_with(tiles, held, drop, left),
        })
    }

    pub fn release(&mut self) -> Release {
        match std::mem::take(&mut self.phase) {
            Phase::PressedElsewhere | Phase::Pressed { .. } => Release::Click,
            Phase::Idle | Phase::Cancelled => Release::Swallowed,
            Phase::Dragging { grip, onto } => {
                Release::Dropped((grip.id != onto).then_some(DropSpot {
                    moved: grip.id,
                    onto,
                }))
            }
        }
    }

    pub fn cancel(&mut self) {
        self.phase = match self.phase {
            Phase::Idle => Phase::Idle,
            Phase::PressedElsewhere | Phase::Pressed { .. } => Phase::PressedElsewhere,
            Phase::Dragging { .. } | Phase::Cancelled => Phase::Cancelled,
        };
    }
}

fn lane_around(tiles: &[Tile], index: usize) -> RangeInclusive<usize> {
    let same_lane = |tile: &&Tile| tile.lane == tiles[index].lane;
    let before = tiles[..index].iter().rev().take_while(same_lane).count();
    let after = tiles[index + 1..].iter().take_while(same_lane).count();
    index - before..=index + after
}

pub fn drop_index(tiles: &[Tile], held: usize, left: f32) -> usize {
    let center = left + tiles[held].area.width / 2.0;
    let lane = lane_around(tiles, held);
    let first = *lane.start();
    lane.rev()
        .find(|&index| center >= tiles[index].area.left)
        .unwrap_or(first)
}

fn lefts_with(tiles: &[Tile], held: usize, drop: usize, held_left: f32) -> Vec<f32> {
    (0..tiles.len())
        .map(|index| {
            if index == held {
                return held_left;
            }
            tiles[slot_with_room(index, held, drop)].area.left
        })
        .collect()
}

/// Where another one goes while the held one is over `drop`.
pub(crate) const fn slot_with_room(index: usize, held: usize, drop: usize) -> usize {
    if held < index && index <= drop {
        index - 1
    } else if drop <= index && index < held {
        index + 1
    } else {
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Area;

    const PADDING: f32 = 6.0;
    const THRESHOLD: u32 = 4;

    fn dock(slots: &str, width: f32) -> Vec<Tile> {
        let mut left = PADDING;
        slots
            .chars()
            .map(|name| {
                let area = Area::new(left, 0.0, width, 36.0);
                left += width;
                Tile {
                    id: name.to_string(),
                    area,
                    icon: area,
                    shapes: Vec::new(),
                    active: false,
                    mark: None,
                    second_mark: None,
                    lane: match name {
                        'S' => Lane::Fixed,
                        name if name.is_uppercase() => Lane::Pinned,
                        _ => Lane::Open,
                    },
                }
            })
            .collect()
    }

    fn point(x: f32) -> Point {
        Point { x, y: 10.0 }
    }

    fn center(tiles: &[Tile], index: usize) -> f32 {
        tiles[index].area.left + tiles[index].area.width / 2.0
    }

    fn pressed(tiles: &[Tile], index: usize) -> DockDrag {
        let mut drag = DockDrag::default();
        assert!(drag.press(tiles, point(center(tiles, index)), 0));
        drag
    }

    fn dragged(tiles: &[Tile], from: usize, to_x: f32) -> (DockDrag, Step) {
        let mut drag = pressed(tiles, from);
        let step = drag.pointer_moved(tiles, to_x, 100, THRESHOLD);
        (drag, step)
    }

    fn dropped(tiles: &[Tile], from: usize, to_x: f32) -> Release {
        dragged(tiles, from, to_x).0.release()
    }

    fn onto(moved: &str, onto: &str) -> Release {
        Release::Dropped(Some(DropSpot {
            moved: moved.to_owned(),
            onto: onto.to_owned(),
        }))
    }

    #[test]
    fn a_still_or_trembling_press_is_a_click() {
        let tiles = dock("SABC", 44.0);
        let mut drag = pressed(&tiles, 1);
        for screen_x in [0, 4, -4, 2] {
            let step = drag.pointer_moved(&tiles, 60.0, screen_x, THRESHOLD);
            assert_eq!(step, Step::NotDragging);
        }
        assert!(!drag.is_dragging());
        assert_eq!(drag.release(), Release::Click);
    }

    #[test]
    fn a_drag_starts_past_the_threshold_on_either_side() {
        let tiles = dock("SABC", 44.0);
        for screen_x in [5, -5] {
            let mut drag = pressed(&tiles, 2);
            let step = drag.pointer_moved(&tiles, center(&tiles, 2), screen_x, THRESHOLD);
            assert!(matches!(step, Step::Started(_)));
            assert!(drag.is_dragging());
        }
    }

    #[test]
    fn a_drag_goes_on_after_the_pointer_comes_back() {
        let tiles = dock("SABC", 44.0);
        let (mut drag, _) = dragged(&tiles, 1, center(&tiles, 2));
        let step = drag.pointer_moved(&tiles, center(&tiles, 1), 0, THRESHOLD);
        assert!(matches!(step, Step::Moved(_)));
        assert_eq!(drag.release(), Release::Dropped(None));
    }

    #[test]
    fn a_release_without_a_press_is_not_a_click() {
        let tiles = dock("SABC", 44.0);
        let mut drag = DockDrag::default();
        assert_eq!(drag.release(), Release::Swallowed);
        drag.cancel();
        assert_eq!(drag.release(), Release::Swallowed);
        assert!(drag.press(&tiles, point(center(&tiles, 1)), 0));
        assert_eq!(drag.release(), Release::Click);
        assert_eq!(drag.release(), Release::Swallowed);
    }

    #[test]
    fn start_cannot_be_picked_up() {
        let tiles = dock("SABC", 44.0);
        let mut drag = DockDrag::default();
        assert!(!drag.press(&tiles, point(center(&tiles, 0)), 0));
        let step = drag.pointer_moved(&tiles, center(&tiles, 2), 100, THRESHOLD);
        assert_eq!(step, Step::NotDragging);
        assert_eq!(drag.release(), Release::Click);
    }

    #[test]
    fn the_padding_picks_up_nothing() {
        let tiles = dock("SA", 44.0);
        let mut drag = DockDrag::default();
        assert!(!drag.press(&tiles, point(1.0), 0));
        assert!(!drag.press(&tiles, point(500.0), 0));
    }

    #[test]
    fn an_app_lands_on_the_slot_under_its_center() {
        for width in [44.0, 37.0, 32.0] {
            let tiles = dock("SABCD", width);
            for (from, moved) in [(1, "A"), (2, "B"), (3, "C"), (4, "D")] {
                for (to, target) in [(1, "A"), (2, "B"), (3, "C"), (4, "D")] {
                    let expected = if from == to {
                        Release::Dropped(None)
                    } else {
                        onto(moved, target)
                    };
                    assert_eq!(dropped(&tiles, from, center(&tiles, to)), expected);
                }
            }
        }
    }

    #[test]
    fn neighbours_swap_once_half_a_slot_is_covered() {
        let tiles = dock("SABC", 44.0);
        let start = center(&tiles, 1);
        assert_eq!(dropped(&tiles, 1, start + 21.0), Release::Dropped(None));
        assert_eq!(dropped(&tiles, 1, start + 23.0), onto("A", "B"));
        let start = center(&tiles, 2);
        assert_eq!(dropped(&tiles, 2, start - 21.0), Release::Dropped(None));
        assert_eq!(dropped(&tiles, 2, start - 23.0), onto("B", "A"));
    }

    #[test]
    fn nothing_goes_before_start_or_past_the_end() {
        let tiles = dock("SABC", 44.0);
        assert_eq!(dropped(&tiles, 2, -900.0), onto("B", "A"));
        assert_eq!(dropped(&tiles, 2, 900.0), onto("B", "C"));
        let (_, step) = dragged(&tiles, 2, -900.0);
        let Step::Started(arrangement) = step else {
            panic!("the drag started");
        };
        assert_eq!(arrangement.lefts, [6.0, 94.0, 50.0, 138.0]);
    }

    #[test]
    fn pinned_and_open_apps_stay_on_their_own_side() {
        let tiles = dock("SABcd", 44.0);
        assert_eq!(dropped(&tiles, 1, 900.0), onto("A", "B"));
        assert_eq!(dropped(&tiles, 4, 0.0), onto("d", "c"));
        assert_eq!(dropped(&tiles, 3, 0.0), Release::Dropped(None));
    }

    #[test]
    fn the_others_move_aside_and_the_held_one_follows_the_pointer() {
        let tiles = dock("SABCD", 40.0);
        let (mut drag, step) = dragged(&tiles, 1, center(&tiles, 3) + 5.0);
        assert_eq!(
            step,
            Step::Started(Arrangement {
                held: 1,
                lefts: vec![6.0, 131.0, 46.0, 86.0, 166.0],
            })
        );
        let step = drag.pointer_moved(&tiles, center(&tiles, 2), 100, THRESHOLD);
        assert_eq!(
            step,
            Step::Moved(Arrangement {
                held: 1,
                lefts: vec![6.0, 86.0, 46.0, 126.0, 166.0],
            })
        );
    }

    #[test]
    fn the_icon_keeps_the_point_it_was_taken_by() {
        let tiles = dock("SAB", 44.0);
        let mut drag = DockDrag::default();
        assert!(drag.press(&tiles, point(tiles[1].area.left + 3.0), 0));
        let Step::Started(arrangement) = drag.pointer_moved(&tiles, 63.0, 10, THRESHOLD) else {
            panic!("the drag started");
        };
        assert!((arrangement.lefts[1] - 60.0).abs() < 0.01);
    }

    #[test]
    fn a_cancelled_drag_swallows_its_release() {
        let tiles = dock("SAB", 44.0);
        let (mut drag, _) = dragged(&tiles, 1, 900.0);
        drag.cancel();
        drag.cancel();
        assert!(!drag.is_dragging());
        let step = drag.pointer_moved(&tiles, 10.0, 0, THRESHOLD);
        assert_eq!(step, Step::NotDragging);
        assert_eq!(drag.release(), Release::Swallowed);
    }

    #[test]
    fn a_new_press_forgets_a_release_that_never_came() {
        let tiles = dock("SAB", 44.0);
        for on_start in [true, false] {
            let (mut drag, _) = dragged(&tiles, 1, 900.0);
            drag.cancel();
            if on_start {
                assert!(!drag.press(&tiles, point(center(&tiles, 0)), 0));
            } else {
                drag.press_elsewhere();
            }
            assert_eq!(drag.release(), Release::Click);
        }
    }

    #[test]
    fn losing_a_press_that_never_became_a_drag_keeps_the_click() {
        let tiles = dock("SAB", 44.0);
        let mut drag = pressed(&tiles, 1);
        drag.cancel();
        assert_eq!(drag.release(), Release::Click);
    }

    #[test]
    fn the_drag_ends_when_its_app_leaves_the_dock() {
        let (mut drag, _) = dragged(&dock("SABc", 44.0), 3, 900.0);
        assert_eq!(drag.follow(&dock("SAB", 44.0), 100.0), Step::Lost);
        assert_eq!(drag.release(), Release::Swallowed);
    }

    #[test]
    fn an_app_that_closes_before_the_drag_starts_is_lost_too() {
        let mut drag = pressed(&dock("SABc", 44.0), 3);
        let step = drag.pointer_moved(&dock("SAB", 44.0), 0.0, 90, THRESHOLD);
        assert_eq!(step, Step::Lost);
        assert_eq!(drag.release(), Release::Swallowed);
    }

    #[test]
    fn the_drag_goes_on_when_another_app_opens_or_closes() {
        let before = dock("SABCd", 44.0);
        let (mut drag, _) = dragged(&before, 1, center(&before, 3));
        let after = dock("SACde", 36.0);
        let Step::Moved(arrangement) = drag.follow(&after, center(&after, 2)) else {
            panic!("the drag goes on");
        };
        assert_eq!(arrangement.held, 1);
        assert_eq!(drag.release(), onto("A", "C"));
    }

    #[test]
    fn following_does_not_turn_a_press_into_a_drag() {
        let tiles = dock("SAB", 44.0);
        let mut drag = pressed(&tiles, 1);
        assert_eq!(drag.follow(&tiles, 900.0), Step::NotDragging);
        assert_eq!(drag.release(), Release::Click);
    }
}
