use std::f32::consts::{PI, TAU};

use refined_windows_core::figure::{Contour, Drawing, Mark, Paint, Placement, Segment, Stop};
use refined_windows_core::scene::{Color, Point};

/// How far the handles of a quarter of a circle are from its ends.
const QUARTER: f32 = 0.552_284_8;

pub(super) const fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub(super) const fn hex(color: u32) -> Color {
    let [_, red, green, blue] = color.to_be_bytes();
    Color::rgb(red, green, blue)
}

pub(super) const WHITE: Color = hex(0x00ff_ffff);

pub(super) fn mix(first: Color, second: Color, amount: f32) -> Color {
    let channel = |first: u8, second: u8| {
        whole(f32::from(first) + (f32::from(second) - f32::from(first)) * amount)
    };
    Color {
        red: channel(first.red, second.red),
        green: channel(first.green, second.green),
        blue: channel(first.blue, second.blue),
        alpha: channel(first.alpha, second.alpha),
    }
}

pub(super) fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(whole(f32::from(color.alpha) * opacity.clamp(0.0, 1.0)))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it is clamped to what fits"
)]
const fn whole(channel: f32) -> u8 {
    channel.round().clamp(0.0, 255.0) as u8
}

#[derive(Debug, Clone, Default)]
pub(super) struct Path {
    contours: Vec<Contour>,
}

impl Path {
    pub(super) fn from(start: Point) -> Self {
        let mut path = Self::default();
        path.move_to(start);
        path
    }

    pub(super) fn move_to(&mut self, start: Point) {
        self.contours.push(Contour {
            start,
            segments: Vec::new(),
            is_closed: false,
        });
    }

    fn push(&mut self, segment: Segment) {
        if let Some(contour) = self.contours.last_mut() {
            contour.segments.push(segment);
        }
    }

    fn end(&self) -> Point {
        let Some(contour) = self.contours.last() else {
            return at(0.0, 0.0);
        };
        match contour.segments.last() {
            Some(Segment::Line(end) | Segment::Curve(_, _, end)) => *end,
            None => contour.start,
        }
    }

    #[must_use]
    pub(super) fn line(mut self, to: Point) -> Self {
        self.push(Segment::Line(to));
        self
    }

    #[must_use]
    pub(super) fn curve(mut self, first: Point, second: Point, to: Point) -> Self {
        self.push(Segment::Curve(first, second, to));
        self
    }

    /// With a single handle.
    #[must_use]
    pub(super) fn bend(self, handle: Point, to: Point) -> Self {
        let from = self.end();
        let towards = |end: Point| {
            at(
                end.x + (handle.x - end.x) * 2.0 / 3.0,
                end.y + (handle.y - end.y) * 2.0 / 3.0,
            )
        };
        self.curve(towards(from), towards(to), to)
    }

    #[must_use]
    pub(super) fn close(mut self) -> Self {
        if let Some(contour) = self.contours.last_mut() {
            contour.is_closed = true;
        }
        self
    }

    pub(super) fn oval(center: Point, width: f32, height: f32) -> Self {
        let (wide, high) = (width * QUARTER, height * QUARTER);
        let on = |x: f32, y: f32| at(center.x + x, center.y + y);
        Self::from(on(width, 0.0))
            .curve(on(width, high), on(wide, height), on(0.0, height))
            .curve(on(-wide, height), on(-width, high), on(-width, 0.0))
            .curve(on(-width, -high), on(-wide, -height), on(0.0, -height))
            .curve(on(wide, -height), on(width, -high), on(width, 0.0))
            .close()
    }

    pub(super) fn rounded_box(left: f32, top: f32, width: f32, height: f32, radius: f32) -> Self {
        let radius = radius.min(width / 2.0).min(height / 2.0);
        let (right, bottom) = (left + width, top + height);
        let handle = radius * (1.0 - QUARTER);
        Self::from(at(left + radius, top))
            .line(at(right - radius, top))
            .curve(
                at(right - handle, top),
                at(right, top + handle),
                at(right, top + radius),
            )
            .line(at(right, bottom - radius))
            .curve(
                at(right, bottom - handle),
                at(right - handle, bottom),
                at(right - radius, bottom),
            )
            .line(at(left + radius, bottom))
            .curve(
                at(left + handle, bottom),
                at(left, bottom - handle),
                at(left, bottom - radius),
            )
            .line(at(left, top + radius))
            .curve(
                at(left, top + handle),
                at(left + handle, top),
                at(left + radius, top),
            )
            .close()
    }

    /// A soft line through all the points.
    pub(super) fn through(points: &[Point], tension: f32) -> Self {
        Self::smooth(points, tension, false)
    }

    /// A soft shape through all the points.
    pub(super) fn around(points: &[Point], tension: f32) -> Self {
        Self::smooth(points, tension, true).close()
    }

    fn smooth(points: &[Point], tension: f32, is_closed: bool) -> Self {
        let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
            return Self::default();
        };
        let (before, after) = if is_closed {
            (last, first)
        } else {
            (first, last)
        };
        let mut around = vec![before];
        around.extend_from_slice(points);
        around.push(after);
        if is_closed {
            around.push(points.get(1).copied().unwrap_or(first));
        }
        let pull = tension / 5.2;
        let mut path = Self::from(first);
        for window in around.windows(4) {
            let [before, from, to, after] = *window else {
                continue;
            };
            path = path.curve(
                at(
                    from.x + (to.x - before.x) * pull,
                    from.y + (to.y - before.y) * pull,
                ),
                at(
                    to.x - (after.x - from.x) * pull,
                    to.y - (after.y - from.y) * pull,
                ),
                to,
            );
        }
        path
    }

    /// Reads the `d` of an SVG path that only uses `M`, `L`, `C`, `Q` and `Z`.
    pub(super) fn drawn(data: &str) -> Self {
        let mut path = Self::default();
        let starts: Vec<usize> = data
            .char_indices()
            .filter(|(_, character)| character.is_ascii_alphabetic())
            .map(|(index, _)| index)
            .collect();
        for (order, &start) in starts.iter().enumerate() {
            let end = starts.get(order + 1).copied().unwrap_or(data.len());
            let Some((command, rest)) = data
                .get(start..end)
                .and_then(|step| step.split_at_checked(1))
            else {
                continue;
            };
            path = path.step(command, &points_in(rest));
        }
        path
    }

    fn step(mut self, command: &str, points: &[Point]) -> Self {
        match command {
            "M" => {
                if let [start, ..] = *points {
                    self.move_to(start);
                }
                self
            }
            "L" => points.iter().fold(self, |path, to| path.line(*to)),
            "C" => points.chunks_exact(3).fold(self, |path, step| match *step {
                [first, second, to] => path.curve(first, second, to),
                _ => path,
            }),
            "Q" => points.chunks_exact(2).fold(self, |path, step| match *step {
                [handle, to] => path.bend(handle, to),
                _ => path,
            }),
            _ => self.close(),
        }
    }

    fn placed(&self, by: Placement) -> Vec<Contour> {
        let place = |segment: &Segment| match *segment {
            Segment::Line(to) => Segment::Line(by.place(to)),
            Segment::Curve(first, second, to) => {
                Segment::Curve(by.place(first), by.place(second), by.place(to))
            }
        };
        self.contours
            .iter()
            .map(|contour| Contour {
                start: by.place(contour.start),
                segments: contour.segments.iter().map(place).collect(),
                is_closed: contour.is_closed,
            })
            .collect()
    }
}

fn points_in(numbers: &str) -> Vec<Point> {
    let numbers: Vec<f32> = numbers
        .replace('-', " -")
        .split([' ', ','])
        .filter_map(|number| number.parse().ok())
        .collect();
    numbers
        .chunks_exact(2)
        .filter_map(|pair| Some(at(*pair.first()?, *pair.get(1)?)))
        .collect()
}

#[derive(Debug, Clone)]
pub(super) enum Ink {
    Flat(Color),
    /// From one point to another.
    Across(Point, Point, Vec<(f32, Color)>),
    /// From a point to that far around it.
    Around(Point, f32, Vec<(f32, Color)>),
}

impl From<Color> for Ink {
    fn from(color: Color) -> Self {
        Self::Flat(color)
    }
}

pub(super) struct Canvas {
    placement: Placement,
    opacity: f32,
    marks: Vec<Mark>,
    eyes: Vec<Mark>,
}

impl Canvas {
    pub(super) const fn new(placement: Placement) -> Self {
        Self {
            placement,
            opacity: 1.0,
            marks: Vec::new(),
            eyes: Vec::new(),
        }
    }

    pub(super) fn finish(self) -> Drawing {
        Drawing {
            body: self.marks,
            eyes: self.eyes,
        }
    }

    /// What moves, turns, scales or fades inside goes back afterwards.
    pub(super) fn apart(&mut self, draw: impl FnOnce(&mut Self)) {
        let (placement, opacity) = (self.placement, self.opacity);
        draw(self);
        self.placement = placement;
        self.opacity = opacity;
    }

    pub(super) fn eyes(&mut self, draw: impl FnOnce(&mut Self)) {
        std::mem::swap(&mut self.marks, &mut self.eyes);
        self.apart(draw);
        std::mem::swap(&mut self.marks, &mut self.eyes);
    }

    pub(super) fn clipped(&mut self, path: &Path, draw: impl FnOnce(&mut Self)) {
        let contours = path.placed(self.placement);
        let around = std::mem::take(&mut self.marks);
        self.apart(draw);
        let marks = std::mem::replace(&mut self.marks, around);
        self.marks.push(Mark::Clipped { contours, marks });
    }

    /// Once as it is and once as in a mirror. It is told the side: -1 on the left, 1 on the right.
    pub(super) fn both_sides(&mut self, middle: f32, mut draw: impl FnMut(&mut Self, f32)) {
        self.apart(|canvas| draw(canvas, -1.0));
        self.apart(|canvas| {
            canvas.shift(middle * 2.0, 0.0);
            canvas.scale(-1.0, 1.0);
            draw(canvas, 1.0);
        });
    }

    pub(super) fn shift(&mut self, x: f32, y: f32) {
        self.placement = self.placement.moved(x, y);
    }

    pub(super) fn turn(&mut self, angle: f32) {
        self.placement = self.placement.turned(angle);
    }

    pub(super) fn turn_around(&mut self, center: Point, angle: f32) {
        self.shift(center.x, center.y);
        self.turn(angle);
        self.shift(-center.x, -center.y);
    }

    pub(super) fn scale(&mut self, x: f32, y: f32) {
        self.placement = self.placement.scaled(x, y);
    }

    pub(super) fn fade(&mut self, opacity: f32) {
        self.opacity *= opacity.clamp(0.0, 1.0);
    }

    pub(super) fn fill(&mut self, path: &Path, ink: impl Into<Ink>) {
        let paint = self.paint(ink.into());
        self.marks.push(Mark::Fill {
            contours: path.placed(self.placement),
            paint,
        });
    }

    pub(super) fn stroke(&mut self, path: &Path, width: f32, color: Color) {
        self.marks.push(Mark::Stroke {
            contours: path.placed(self.placement),
            width: width * self.placement.scale(),
            color: faded(color, self.opacity),
        });
    }

    fn paint(&self, ink: Ink) -> Paint {
        let stops = |stops: Vec<(f32, Color)>| {
            stops
                .into_iter()
                .map(|(at, color)| Stop {
                    at,
                    color: faded(color, self.opacity),
                })
                .collect()
        };
        match ink {
            Ink::Flat(color) => Paint::Solid(faded(color, self.opacity)),
            Ink::Across(from, to, colors) => Paint::Linear {
                from: self.placement.place(from),
                to: self.placement.place(to),
                stops: stops(colors),
            },
            Ink::Around(center, radius, colors) => Paint::Radial {
                circle: self
                    .placement
                    .moved(center.x, center.y)
                    .scaled(radius, radius),
                stops: stops(colors),
            },
        }
    }

    pub(super) fn oval(&mut self, center: Point, width: f32, height: f32, ink: impl Into<Ink>) {
        if width > 0.0 && height > 0.0 {
            self.fill(&Path::oval(center, width, height), ink);
        }
    }

    /// A stain without an edge.
    pub(super) fn glow(&mut self, center: Point, size: (f32, f32), tilt: f32, color: Color) {
        let (width, height) = size;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        self.apart(|canvas| {
            canvas.shift(center.x, center.y);
            canvas.turn(tilt);
            canvas.scale(width, height);
            let middle = at(0.0, 0.0);
            let colors = vec![
                (0.0, color),
                (0.55, faded(color, 0.45)),
                (1.0, faded(color, 0.0)),
            ];
            canvas.oval(middle, 1.0, 1.0, Ink::Around(middle, 1.0, colors));
        });
    }
}

/// A stripe that follows a line and gets thinner or wider along it.
pub(super) struct Ribbon {
    left: Vec<Point>,
    right: Vec<Point>,
}

const RIBBON_STEPS: u8 = 36;

impl Ribbon {
    pub(super) fn along(points: &[Point], width: impl Fn(f32) -> f32) -> Self {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for step in 0..=RIBBON_STEPS {
            let along = f32::from(step) / f32::from(RIBBON_STEPS);
            let middle = on_line(points, along);
            let ahead = on_line(points, (along + 0.01).min(1.0));
            let behind = on_line(points, (along - 0.01).max(0.0));
            let (x, y) = (ahead.x - behind.x, ahead.y - behind.y);
            let half = width(along) / 2.0 / x.hypot(y).max(f32::EPSILON);
            left.push(at(middle.x - y * half, middle.y + x * half));
            right.push(at(middle.x + y * half, middle.y - x * half));
        }
        Self { left, right }
    }

    pub(super) fn whole(&self) -> Path {
        self.part(0.0, 1.0)
    }

    pub(super) fn part(&self, from: f32, to: f32) -> Path {
        let last = f32::from(RIBBON_STEPS);
        let kept = |points: &[Point]| -> Vec<Point> {
            (0..=RIBBON_STEPS)
                .zip(points)
                .filter(|(step, _)| {
                    let step = f32::from(*step);
                    step >= (from * last).round() && step <= (to * last).round()
                })
                .map(|(_, point)| *point)
                .collect()
        };
        let mut edge = kept(&self.left);
        edge.extend(kept(&self.right).into_iter().rev());
        let Some((first, rest)) = edge.split_first() else {
            return Path::default();
        };
        let path = rest
            .iter()
            .fold(Path::from(*first), |path, to| path.line(*to));
        path.close()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "it goes along a few points"
)]
fn on_line(points: &[Point], along: f32) -> Point {
    let last = points.len().saturating_sub(1);
    let place = along * last as f32;
    let index = (place as usize).min(last.saturating_sub(1));
    let rest = place - index as f32;
    let point = |index: usize| points.get(index.min(last)).copied().unwrap_or(at(0.0, 0.0));
    let (before, from, to, after) = (
        point(index.saturating_sub(1)),
        point(index),
        point(index + 1),
        point(index + 2),
    );
    let soft = |before: f32, from: f32, to: f32, after: f32| {
        let bend = 2.0 * before - 5.0 * from + 4.0 * to - after;
        let twist = 3.0 * from - before - 3.0 * to + after;
        0.5 * (2.0 * from + rest * ((to - before) + rest * (bend + rest * twist)))
    };
    at(
        soft(before.x, from.x, to.x, after.x),
        soft(before.y, from.y, to.y, after.y),
    )
}

/// The part of a turn from one angle to another, around the origin.
pub(super) fn arch(center: Point, radius: f32) -> Path {
    let handle = radius * QUARTER;
    let on = |x: f32, y: f32| at(center.x + x, center.y + y);
    Path::from(on(-radius, 0.0))
        .curve(on(-radius, -handle), on(-handle, -radius), on(0.0, -radius))
        .curve(on(handle, -radius), on(radius, -handle), on(radius, 0.0))
}

pub(super) const fn lerp(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount
}

pub(super) const HALF_TURN: f32 = PI;
pub(super) const TURN: f32 = TAU;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_svg_path_is_read_with_its_tight_numbers() {
        let path = Path::drawn("M-4 -2.300Q0 -4 4 -2.300L10,20 -5-6Z");
        let [contour] = path.contours.as_slice() else {
            panic!("one contour was expected");
        };
        assert_eq!(contour.start, at(-4.0, -2.3));
        assert!(contour.is_closed);
        assert_eq!(contour.segments.len(), 3);
        assert_eq!(contour.segments[2], Segment::Line(at(-5.0, -6.0)));
    }

    #[test]
    fn a_mirror_leaves_everything_after_it_as_it_was() {
        let mut canvas = Canvas::new(Placement::STILL);
        let dot = Path::oval(at(10.0, 0.0), 1.0, 1.0);
        canvas.both_sides(64.0, |canvas, _| canvas.fill(&dot, WHITE));
        canvas.fill(&dot, WHITE);
        let starts: Vec<f32> = canvas
            .finish()
            .body
            .iter()
            .map(|mark| match mark {
                Mark::Fill { contours, .. } => contours[0].start.x,
                _ => panic!("a fill was expected"),
            })
            .collect();
        assert_eq!(starts, [11.0, 117.0, 11.0]);
    }

    #[test]
    fn a_soft_line_goes_through_its_points() {
        let points = [at(0.0, 0.0), at(5.0, 8.0), at(10.0, 0.0)];
        let ends = |path: &Path| -> Vec<Point> {
            path.contours[0]
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::Curve(_, _, to) | Segment::Line(to) => to,
                })
                .collect()
        };
        assert_eq!(ends(&Path::through(&points, 1.0)), points[1..]);
        let closed = ends(&Path::around(&points, 1.0));
        assert_eq!(closed, [points[1], points[2], points[0]]);
    }
}
