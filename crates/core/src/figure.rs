use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;

use crate::scene::{Area, Color, Point};

/// Turns, stretches and moves what is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Where one step to the right goes.
    pub right: Point,
    /// Where one step down goes.
    pub down: Point,
    pub origin: Point,
}

impl Placement {
    pub const STILL: Self = Self {
        right: Point { x: 1.0, y: 0.0 },
        down: Point { x: 0.0, y: 1.0 },
        origin: Point { x: 0.0, y: 0.0 },
    };

    pub fn place(self, point: Point) -> Point {
        let turned = self.turn(point);
        Point {
            x: turned.x + self.origin.x,
            y: turned.y + self.origin.y,
        }
    }

    fn turn(self, point: Point) -> Point {
        Point {
            x: self.right.x * point.x + self.down.x * point.y,
            y: self.right.y * point.x + self.down.y * point.y,
        }
    }

    #[must_use]
    pub fn moved(self, x: f32, y: f32) -> Self {
        Self {
            origin: self.place(Point { x, y }),
            ..self
        }
    }

    #[must_use]
    pub fn turned(self, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self {
            right: self.turn(Point { x: cos, y: sin }),
            down: self.turn(Point { x: -sin, y: cos }),
            ..self
        }
    }

    #[must_use]
    pub fn scaled(self, x: f32, y: f32) -> Self {
        Self {
            right: self.turn(Point { x, y: 0.0 }),
            down: self.turn(Point { x: 0.0, y }),
            ..self
        }
    }

    /// How much wider a line gets.
    pub fn scale(self) -> f32 {
        (self.right.x * self.down.y - self.right.y * self.down.x)
            .abs()
            .sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Line(Point),
    /// With its two handles first.
    Curve(Point, Point, Point),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub is_closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub at: f32,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Linear {
        from: Point,
        to: Point,
        stops: Vec<Stop>,
    },
    /// From the center to the edge of a circle of radius one, once it is placed.
    Radial {
        circle: Placement,
        stops: Vec<Stop>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Fill {
        contours: Vec<Contour>,
        paint: Paint,
    },
    Stroke {
        contours: Vec<Contour>,
        width: f32,
        color: Color,
    },
    Clipped {
        contours: Vec<Contour>,
        marks: Vec<Mark>,
    },
}

/// One frame of a figure. The eyes are apart because they can follow the pointer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub body: Vec<Mark>,
    pub eyes: Vec<Mark>,
}

/// How the eyes follow the pointer. Both go from -1 to 1 to each side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gaze {
    /// The middle of the eyes, from the upper left corner of the figure.
    pub eyes: Point,
    /// Where they are drawn looking.
    pub rest: Point,
    /// How far they move when they look all the way to the side.
    pub reach: Point,
}

/// How far the pointer is when the eyes look all the way to its side.
const FAR_AWAY: f32 = 90.0;

impl Gaze {
    /// How far the eyes go from where they are drawn to look at the pointer.
    pub fn towards(self, pointer: Point) -> Point {
        let look = |from: f32, to: f32| ((to - from) / FAR_AWAY).clamp(-1.0, 1.0);
        Point {
            x: (look(self.eyes.x, pointer.x) - self.rest.x) * self.reach.x,
            y: (look(self.eyes.y, pointer.y) - self.rest.y) * self.reach.y,
        }
    }
}

/// A figure that moves in a loop. Each of its frames is drawn once and then only shown.
#[derive(Clone)]
pub struct Reel {
    pub area: Area,
    /// Two reels with the same one draw the same.
    pub id: u64,
    pub frames: usize,
    /// The frame it starts with, so that several together do not move as one.
    pub first: usize,
    pub gaze: Option<Gaze>,
    /// Where it can be seen, when it is a row of a list.
    pub view: Option<Area>,
    /// Draws a frame from the upper left corner of the area.
    pub draw: Arc<dyn Fn(usize) -> Drawing>,
}

impl PartialEq for Reel {
    fn eq(&self, other: &Self) -> bool {
        self.area == other.area
            && self.id == other.id
            && self.first == other.first
            && self.view == other.view
    }
}

impl Debug for Reel {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Reel")
            .field("area", &self.area)
            .field("id", &self.id)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    fn near(found: Point, x: f32, y: f32) -> bool {
        (found.x - x).abs() < 0.001 && (found.y - y).abs() < 0.001
    }

    #[test]
    fn what_was_placed_first_is_the_outermost() {
        let corner = Point { x: 1.0, y: 0.0 };
        let placement = Placement::STILL
            .moved(10.0, 20.0)
            .turned(FRAC_PI_2)
            .scaled(3.0, 1.0);
        assert!(near(placement.place(corner), 10.0, 23.0));
        assert!((placement.scale() - 3.0_f32.sqrt()).abs() < 0.001);
    }

    #[test]
    fn eyes_look_at_the_pointer_and_never_leave_the_face() {
        let gaze = Gaze {
            eyes: Point { x: 100.0, y: 100.0 },
            rest: Point { x: 0.5, y: 0.0 },
            reach: Point { x: 2.0, y: 1.0 },
        };
        let far = gaze.towards(Point { x: 900.0, y: 100.0 });
        assert!(near(far, 1.0, 0.0));
        let there = gaze.towards(Point { x: 145.0, y: 100.0 });
        assert!(near(there, 0.0, 0.0));
    }
}
