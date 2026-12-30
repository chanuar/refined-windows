use crate::corners;
use crate::scene::{Area, Point, Scene, Size};

const HIGHLIGHT_INSET: f32 = 3.0;
const GAP_BETWEEN_SECTIONS: f32 = 1.0;
const TALLEST_CAPSULE: f32 = 48.0;
const SAME: f32 = 0.5;
const JUST_INSIDE: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedArea {
    pub area: Area,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Glass {
    Capsule,
    Card { radius: f32 },
}

impl RoundedArea {
    pub fn contains(self, point: Point) -> bool {
        let Area {
            left,
            top,
            width,
            height,
        } = self.area;
        if !self.area.contains(point) {
            return false;
        }
        let from_core = |value: f32, start: f32, length: f32| {
            let low = start + self.radius;
            let high = start + length - self.radius;
            (low - value).max(value - high).max(0.0)
        };
        from_core(point.x, left, width).hypot(from_core(point.y, top, height)) <= self.radius
    }

    const fn capsule(area: Area) -> Self {
        Self {
            area,
            radius: area.height.min(area.width) / 2.0,
        }
    }
}

pub fn highlight_at(
    scene: &Scene,
    origin: Point,
    window: Size,
    glass: Glass,
    pointer: Point,
) -> Option<RoundedArea> {
    let whole = Area::new(0.0, 0.0, window.width, window.height);
    if !whole.contains(pointer) {
        return None;
    }
    let Some(hit) = scene.outermost_hit(point_in_scene(scene, origin, window, pointer)) else {
        return (glass == Glass::Capsule).then_some(RoundedArea::capsule(whole));
    };
    let area = hit.area;
    let full_width = area.left < SAME && area.left + area.width > scene.size.width - SAME;
    let full_height = area.top < SAME && area.top + area.height > scene.size.height - SAME;
    let on_screen = Area::new(
        area.left + origin.x,
        area.top + origin.y,
        area.width,
        area.height,
    );
    Some(match glass {
        Glass::Card { radius } if full_width && full_height => RoundedArea {
            area: whole,
            radius,
        },
        _ if full_width && full_height => RoundedArea::capsule(whole),
        _ if area.height > TALLEST_CAPSULE => RoundedArea {
            area: on_screen,
            radius: corners::ROW,
        },
        _ if full_height => RoundedArea::capsule(section(area, scene.size.width, origin, window)),
        _ => RoundedArea::capsule(Area::new(
            on_screen.left + HIGHLIGHT_INSET,
            on_screen.top + HIGHLIGHT_INSET,
            on_screen.width - HIGHLIGHT_INSET * 2.0,
            on_screen.height - HIGHLIGHT_INSET * 2.0,
        )),
    })
}

pub fn point_in_scene(scene: &Scene, origin: Point, window: Size, pointer: Point) -> Point {
    let point = Point {
        x: pointer.x - origin.x,
        y: pointer.y - origin.y,
    };
    if !Area::new(0.0, 0.0, window.width, window.height).contains(pointer) {
        return point;
    }
    let nearest = |value: f32, length: f32| value.min(length - JUST_INSIDE).max(0.0);
    Point {
        x: nearest(point.x, scene.size.width),
        y: nearest(point.y, scene.size.height),
    }
}

fn section(area: Area, scene_width: f32, origin: Point, window: Size) -> Area {
    let left = if area.left < SAME {
        HIGHLIGHT_INSET
    } else {
        origin.x + area.left + GAP_BETWEEN_SECTIONS
    };
    let right = if area.left + area.width > scene_width - SAME {
        window.width - HIGHLIGHT_INSET
    } else {
        origin.x + area.left + area.width - GAP_BETWEEN_SECTIONS
    };
    Area::new(
        left,
        HIGHLIGHT_INSET,
        right - left,
        window.height - HIGHLIGHT_INSET * 2.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Action, HitArea};

    const WINDOW: Size = Size {
        width: 170.0,
        height: 42.0,
    };
    const ORIGIN: Point = Point { x: 0.0, y: 3.0 };

    fn pill(hits: &[Area]) -> Scene {
        let mut scene = Scene::new(Size {
            width: 170.0,
            height: 36.0,
        });
        scene.hits = hits
            .iter()
            .map(|&area| HitArea {
                area,
                action: Action::OpenSettings,
            })
            .collect();
        scene
    }

    fn over(scene: &Scene, glass: Glass, x: f32, y: f32) -> Option<RoundedArea> {
        highlight_at(scene, ORIGIN, WINDOW, glass, Point { x, y })
    }

    const WHOLE_PILL: RoundedArea = RoundedArea {
        area: Area::new(0.0, 0.0, 170.0, 42.0),
        radius: 21.0,
    };

    #[test]
    fn a_pill_without_buttons_lights_up_whole_up_to_its_edges() {
        let scene = pill(&[]);
        for (x, y) in [(0.0, 0.0), (85.0, 21.0), (169.0, 41.0)] {
            assert_eq!(over(&scene, Glass::Capsule, x, y), Some(WHOLE_PILL));
        }
        assert_eq!(over(&scene, Glass::Capsule, 170.0, 21.0), None);
        assert_eq!(over(&scene, Glass::Capsule, 10.0, -1.0), None);
    }

    #[test]
    fn a_pill_with_buttons_lights_up_whole_beside_them_and_the_button_over_them() {
        let scene = pill(&[Area::new(100.0, 3.0, 30.0, 30.0)]);
        assert_eq!(over(&scene, Glass::Capsule, 20.0, 21.0), Some(WHOLE_PILL));
        assert_eq!(
            over(&scene, Glass::Capsule, 115.0, 21.0),
            Some(RoundedArea {
                area: Area::new(103.0, 9.0, 24.0, 24.0),
                radius: 12.0,
            })
        );
    }

    #[test]
    fn sections_keep_the_same_distance_to_every_edge_of_the_glass() {
        let scene = pill(&[
            Area::new(0.0, 0.0, 60.0, 36.0),
            Area::new(60.0, 0.0, 110.0, 36.0),
        ]);
        let first = over(&scene, Glass::Capsule, 10.0, 21.0).expect("the first section");
        let last = over(&scene, Glass::Capsule, 100.0, 21.0).expect("the last section");
        assert_eq!(first.area, Area::new(3.0, 3.0, 56.0, 36.0));
        assert_eq!(last.area, Area::new(61.0, 3.0, 106.0, 36.0));
        assert!((first.radius - 18.0).abs() < 0.01);
    }

    #[test]
    fn the_rim_of_the_glass_belongs_to_the_nearest_section() {
        let scene = pill(&[
            Area::new(0.0, 0.0, 60.0, 36.0),
            Area::new(60.0, 0.0, 110.0, 36.0),
        ]);
        for y in [0.0, 2.0, 40.0, 41.9] {
            assert_eq!(
                over(&scene, Glass::Capsule, 100.0, y),
                over(&scene, Glass::Capsule, 100.0, 21.0)
            );
        }
        let above = point_in_scene(&scene, ORIGIN, WINDOW, Point { x: 100.0, y: -5.0 });
        assert!(above.y < 0.0);
    }

    #[test]
    fn a_card_lights_up_only_what_can_be_pressed() {
        let glass = Glass::Card { radius: 12.0 };
        let window = Size {
            width: 232.0,
            height: 165.0,
        };
        let mut scene = pill(&[Area::new(6.0, 6.0, 220.0, 153.0)]);
        scene.size = window;
        let at = |scene: &Scene, x: f32| {
            highlight_at(
                scene,
                Point { x: 0.0, y: 0.0 },
                window,
                glass,
                Point { x, y: 80.0 },
            )
        };
        assert_eq!(at(&scene, 2.0), None);
        assert_eq!(
            at(&scene, 80.0),
            Some(RoundedArea {
                area: Area::new(6.0, 6.0, 220.0, 153.0),
                radius: corners::ROW,
            })
        );
        scene.hits[0].area = Area::new(0.0, 0.0, 232.0, 165.0);
        assert_eq!(
            at(&scene, 2.0),
            Some(RoundedArea {
                area: Area::new(0.0, 0.0, 232.0, 165.0),
                radius: 12.0,
            })
        );
    }

    #[test]
    fn the_corners_of_a_rounded_area_are_outside_it() {
        assert!(WHOLE_PILL.contains(Point { x: 0.5, y: 21.0 }));
        assert!(WHOLE_PILL.contains(Point { x: 85.0, y: 0.5 }));
        assert!(!WHOLE_PILL.contains(Point { x: 2.0, y: 2.0 }));
    }
}
