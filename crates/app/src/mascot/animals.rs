use refined_windows_core::claude::Mood;
use refined_windows_core::scene::{Color, Point};

use super::canvas::{Canvas, HALF_TURN, Ink, Path, Ribbon, WHITE, at, faded, hex, lerp, mix};
use super::coats::{Coat, Pattern};
use super::face::{EyeLook, animal_mouth, brow, eye, mouth};
use super::motion::{Eyes, Moment, Mouth};

/// The animals are drawn in a box of this width, with their feet at this height.
const MIDDLE: f32 = 64.0;
const GROUND: f32 = 113.0;
const EDGE: f32 = 1.8;
const PALE_LINE: Color = hex(0x00ff_f3e6);
const BLUSH: Color = hex(0x00ff_7f8e);

const CAT_BODY: &str = "M64 39C77 37.5 90 40 98 47C106 54 110 63 110 71L118 75L109.5 79.5L113 87L103 88.5C100.5 91 99 92.5 98 94C104 100 104 108 97 111C90 113.5 77 113 64 113C51 113 38 113.5 31 111C24 108 24 100 30 94C29 92.5 27.5 91 25 88.5L15 87L18.5 79.5L10 75L18 71C18 63 22 54 30 47C38 40 51 37.5 64 39Z";
const FOX_BODY: &str = "M64 42C78 40 90 44 96 54C101 63 108 69 121 73C117 79 112 82 107 83L113 90C110 92 107 92 105 92C108 100 107 106 101 109C94 113 80 113 64 113C48 113 34 113 27 109C21 106 20 100 23 92C21 92 18 92 15 90L21 83C16 82 11 79 7 73C20 69 27 63 32 54C38 44 50 40 64 42Z";

/// The outside of an ear and its inside.
type Ear = [&'static str; 2];
const CAT_EAR: Ear = [
    "M25 66C20 50 17 34 19 21C19.5 17 23 16 26 18.5C38 26 50 35 59 45Z",
    "M28 53C25 43 24 35 25 28C33 33 41 39 46 45Z",
];
const FOX_EAR: Ear = [
    "M31 64C22 44 20 20 25 8C27 3 32 3 36 7C47 17 57 32 61 47Z",
    "M34 52C29 38 28 26 30 19C38 25 46 35 51 45Z",
];
const FOX_TAIL: &str =
    "M84 112C108 119 137 110 142 86C145 68 138 51 126 40C125 53 118 58 113 67C106 80 102 90 84 94Z";
const PAW: Point = at(36.5, 93.0);
const NOSE: &str = "M-4 -2.3Q0 -4 4 -2.3Q4 .8 0 2Q-4 .8 -4 -2.3Z";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Species {
    Cat,
    Fox,
}

pub(super) struct Animal<'a> {
    pub(super) species: Species,
    pub(super) coat: &'a Coat,
}

fn fur(coat: &Coat, center: Point, radius: f32, base: f32) -> Ink {
    let colors = vec![(0.0, coat.light), (base, coat.base), (1.0, coat.dark)];
    Ink::Around(center, radius, colors)
}

fn filled(canvas: &mut Canvas, data: &str, ink: impl Into<Ink>) {
    canvas.fill(&Path::drawn(data), ink);
}

impl Animal<'_> {
    pub(super) fn draw(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let height = height_of(moment);
        canvas.scale(1.0 + 0.09 * moment.melt, 1.0);
        canvas.shift(-MIDDLE, 0.0);
        canvas.apart(|canvas| {
            canvas.scale(1.0, height);
            canvas.shift(0.0, -GROUND);
            self.tail(canvas, moment);
            self.feet(canvas);
            self.ears(canvas, moment);
            self.body(canvas);
            self.paws(canvas, moment);
        });
        canvas.shift(MIDDLE + moment.lag * 2.0, 0.0);
        self.face(canvas, moment, is_large);
    }

    fn outlined(&self, canvas: &mut Canvas, path: &Path) {
        if let Some(edge) = self.coat.edge {
            canvas.stroke(path, EDGE, edge);
        }
    }

    /// The white fur of the coats that have it in their legs.
    fn white_legs(&self) -> Option<Color> {
        match self.coat.pattern {
            Pattern::Plain | Pattern::Points => None,
            _ => self.coat.white,
        }
    }

    fn dark_legs(&self) -> Option<Color> {
        let is_dark = self.coat.pattern == Pattern::Points || self.species == Species::Fox;
        is_dark.then_some(self.coat.marks)
    }

    fn tail(&self, canvas: &mut Canvas, moment: &Moment) {
        let wag = moment.swing(1.3 + moment.energy * 1.7, 0.0);
        let fallen = if moment.melt > 0.4 {
            0.5 * moment.melt
        } else {
            0.0
        };
        let angle = wag * (0.05 + moment.energy * 0.05) - moment.lag * 0.3 + fallen;
        canvas.apart(|canvas| {
            canvas.turn_around(at(94.0, 106.0), angle);
            if self.species == Species::Fox {
                self.fox_tail(canvas);
            } else {
                self.cat_tail(canvas);
            }
        });
    }

    fn fox_tail(&self, canvas: &mut Canvas) {
        let tail = Path::drawn(FOX_TAIL);
        canvas.fill(&tail, fur(self.coat, at(122.0, 72.0), 52.0, 0.55));
        canvas.clipped(&tail, |canvas| {
            let tip = "M104 34L150 34L150 74L139 66L134 73L127 64L121 70L108 62Z";
            filled(canvas, tip, self.coat.white.unwrap_or(WHITE));
        });
        self.outlined(canvas, &tail);
    }

    fn cat_tail(&self, canvas: &mut Canvas) {
        let coat = self.coat;
        let line = [
            at(86.0, 104.0),
            at(110.0, 108.0),
            at(129.0, 99.0),
            at(131.0, 80.0),
            at(124.0, 64.0),
            at(131.0, 49.0),
        ];
        let width = |along: f32| {
            let tip = ((along - 0.88) / 0.12).max(0.0);
            lerp(15.0, 18.5, along) * (1.0 - tip * tip).max(0.0).sqrt() + 0.2
        };
        let ribbon = Ribbon::along(&line, width);
        let tail = ribbon.whole();
        let color = coat.tail.unwrap_or(coat.base);
        canvas.fill(&tail, color);
        canvas.clipped(&tail, |canvas| {
            canvas.shift(-3.0, -2.0);
            canvas.fill(&tail, mix(color, WHITE, 0.12));
        });
        match coat.pattern {
            Pattern::Tabby => {
                for start in [0.4, 0.56, 0.72] {
                    canvas.fill(&ribbon.part(start, start + 0.07), coat.marks);
                }
            }
            Pattern::Calico => canvas.fill(&ribbon.part(0.52, 1.0), coat.other_marks),
            _ => {}
        }
        self.outlined(canvas, &tail);
    }

    fn feet(&self, canvas: &mut Canvas) {
        let coat = self.coat;
        let color = self
            .dark_legs()
            .or_else(|| self.white_legs())
            .unwrap_or_else(|| mix(coat.base, coat.dark, 0.6));
        canvas.both_sides(MIDDLE, |canvas, _| {
            canvas.oval(at(42.0, 109.0), 11.5, 6.2, color);
        });
    }

    fn ears(&self, canvas: &mut Canvas, moment: &Moment) {
        let lowest = if moment.mood == Mood::OutOfLimit {
            0.62
        } else {
            0.4
        };
        let drop = (0.55 - moment.perk).max(0.0) * lowest;
        let twitch = (moment.swing(0.9, 0.0) * 9.0 - 8.2).max(0.0) * 0.18;
        let shape = if self.species == Species::Cat {
            CAT_EAR
        } else {
            FOX_EAR
        };
        canvas.both_sides(MIDDLE, |canvas, side| {
            let twitch = if side > 0.0 { twitch } else { 0.0 };
            canvas.turn_around(at(46.0, 54.0), -(drop * 0.7 + twitch));
            self.ear(canvas, shape, self.ear_color(side));
        });
    }

    fn ear_color(&self, side: f32) -> Option<Color> {
        match self.coat.pattern {
            Pattern::Calico if side < 0.0 => Some(self.coat.other_marks),
            Pattern::Calico | Pattern::Points => Some(self.coat.marks),
            _ => None,
        }
    }

    fn ear(&self, canvas: &mut Canvas, [outside, inside]: Ear, color: Option<Color>) {
        let ear = Path::drawn(outside);
        match color {
            Some(color) => canvas.fill(&ear, color),
            None => canvas.fill(&ear, fur(self.coat, at(44.0, 24.0), 62.0, 0.7)),
        }
        self.outlined(canvas, &ear);
        if self.species == Species::Fox {
            canvas.clipped(&ear, |canvas| {
                let tip = "M0 -4L60 -4L60 20L42 25L36 20L30 27L0 25Z";
                filled(canvas, tip, self.coat.marks);
            });
        }
        filled(canvas, inside, self.coat.inner_ear);
    }

    fn body(&self, canvas: &mut Canvas) {
        let coat = self.coat;
        let body = Path::drawn(match self.species {
            Species::Cat => CAT_BODY,
            Species::Fox => FOX_BODY,
        });
        let colors = vec![
            (0.0, coat.light),
            (0.6, coat.base),
            (0.95, coat.dark),
            (1.0, coat.dark),
        ];
        canvas.fill(&body, Ink::Around(at(58.0, 50.0), 74.0, colors));
        canvas.clipped(&body, |canvas| self.markings(canvas));
        self.outlined(canvas, &body);
    }

    fn markings(&self, canvas: &mut Canvas) {
        let coat = self.coat;
        let white = coat.white.unwrap_or(WHITE);
        if self.species == Species::Fox {
            let chest = "M0 70C24 66 42 69 53 79C57 83 60 84.5 64 84.5C68 84.5 71 83 75 79C86 69 104 66 128 70L128 94C104 90 96 98 90 116L38 116C32 98 24 90 0 94Z";
            filled(canvas, chest, white);
        }
        match coat.pattern {
            Pattern::Plain if coat.edge.is_none() && self.species != Species::Fox => {
                let belly = faded(WHITE, 0.3);
                canvas.glow(at(64.0, 101.0), (30.0, 14.0), 0.0, belly);
            }
            Pattern::Plain => {}
            Pattern::Tabby => self.stripes(canvas),
            Pattern::Calico => {
                let left = "M-4 34L60 34C62 52 56 64 42 68C34 70 26 70 -4 72Z";
                let right = "M132 34L74 34C72 50 80 62 92 64C100 66 106 64 132 66Z";
                let hip = "M132 92C108 88 94 98 94 118L132 118Z";
                filled(canvas, left, coat.other_marks);
                filled(canvas, right, coat.marks);
                filled(canvas, hip, coat.marks);
            }
            Pattern::Tuxedo => {
                let chest = "M64 48C66 62 70 70 77 76C90 84 96 98 92 118L36 118C32 98 38 84 51 76C58 70 62 62 64 48Z";
                filled(canvas, chest, white);
            }
            Pattern::Points => {
                let mask = vec![
                    (0.0, coat.marks),
                    (0.5, coat.marks),
                    (1.0, faded(coat.marks, 0.0)),
                ];
                let mask = Ink::Around(at(64.0, 78.0), 40.0, mask);
                canvas.oval(at(64.0, 78.0), 40.0, 40.0, mask);
            }
        }
    }

    fn stripes(&self, canvas: &mut Canvas) {
        let color = self.coat.marks;
        stripe(canvas, at(64.0, 38.0), at(64.0, 59.0), 8.0, color);
        stripe(canvas, at(51.0, 38.0), at(54.5, 55.0), 7.0, color);
        stripe(canvas, at(77.0, 38.0), at(73.5, 55.0), 7.0, color);
        canvas.both_sides(MIDDLE, |canvas, _| {
            stripe(canvas, at(12.0, 69.0), at(33.0, 74.0), 6.0, color);
            stripe(canvas, at(14.0, 82.0), at(31.0, 83.0), 5.5, color);
            stripe(canvas, at(17.0, 100.0), at(33.0, 96.0), 6.5, color);
        });
        let belly = self.coat.white.unwrap_or(WHITE);
        canvas.oval(at(64.0, 107.0), 25.0, 17.0, belly);
    }

    fn paws(&self, canvas: &mut Canvas, moment: &Moment) {
        let coat = self.coat;
        let (inwards, down) = match self.species {
            Species::Cat => (9.0, 8.0),
            Species::Fox => (3.0, 4.0),
        };
        let white = self.white_legs();
        canvas.both_sides(MIDDLE, |canvas, side| {
            let start = if side > 0.0 { HALF_TURN } else { 0.0 };
            let tap = moment.eating * moment.swing(9.0, start).max(0.0) * 3.5;
            canvas.shift(inwards, down - tap);
            let around = |radius: f32, colors| Ink::Around(at(34.0, 88.0), radius, colors);
            let ink = if let Some(white) = white {
                let shade = mix(white, coat.white_shade.unwrap_or(coat.dark), 0.55);
                around(17.0, vec![(0.0, WHITE), (0.5, white), (1.0, shade)])
            } else if coat.edge.is_some() {
                Ink::Flat(mix(coat.base, WHITE, 0.14))
            } else if coat.pattern == Pattern::Points {
                around(
                    15.0,
                    vec![(0.0, mix(coat.marks, WHITE, 0.16)), (1.0, coat.marks)],
                )
            } else {
                fur(coat, at(34.0, 88.0), 16.0, 0.5)
            };
            canvas.turn_around(PAW, 0.3);
            canvas.oval(PAW, 10.5, 7.8, ink);
        });
    }

    fn face(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let coat = self.coat;
        let level = |y: f32| level_of(self.species, moment, y);
        self.muzzle(canvas, moment);
        let is_line = match moment.face.eyes {
            Eyes::Tired => false,
            Eyes::Open => moment.face.open < 0.2,
            Eyes::Happy | Eyes::Shut => true,
        };
        let line = coat.line.unwrap_or(coat.ink);
        let radius = self.eye_radius(is_large);
        let apart = self.eyes_apart(is_large);
        let eyes_at = level(self.eye_line());
        for side in [-1.0, 1.0] {
            let over_dark = coat.pattern == Pattern::Calico && side < 0.0;
            let line = if over_dark { PALE_LINE } else { line };
            let look = EyeLook {
                radius,
                ink: if is_line { line } else { coat.ink },
                shine: None,
                iris: coat.iris,
                lid: line,
            };
            eye(canvas, at(side * apart, eyes_at), look, moment.face);
            if moment.face.mouth == Mouth::Surprised {
                let color = if over_dark {
                    PALE_LINE
                } else {
                    coat.brow.unwrap_or(line)
                };
                brow(canvas, side * apart, eyes_at - radius * 1.9, side, color);
            }
        }
        self.cheeks(canvas, moment);
        self.nose_and_mouth(canvas, moment, is_large);
        if is_large && self.species == Species::Cat {
            self.whiskers(canvas, moment);
        }
    }

    pub(super) const fn eye_line(&self) -> f32 {
        match self.species {
            Species::Fox => 70.0,
            Species::Cat => 73.0,
        }
    }

    pub(super) fn eye_radius(&self, is_large: bool) -> f32 {
        let size = if is_large { 7.6 } else { 9.2 };
        match self.species {
            Species::Cat => size * 1.08,
            _ if self.coat.iris.is_some() => size * 1.06,
            Species::Fox => size,
        }
    }

    const fn eyes_apart(&self, is_large: bool) -> f32 {
        match self.species {
            Species::Cat => 20.0,
            _ if is_large => 18.0,
            Species::Fox => 18.5,
        }
    }

    fn muzzle(&self, canvas: &mut Canvas, moment: &Moment) {
        let coat = self.coat;
        let color = coat.white.unwrap_or_else(|| mix(coat.base, WHITE, 0.42));
        let flat = lerp(1.0, 0.85, moment.melt);
        match self.species {
            Species::Cat if coat.pattern != Pattern::Points => {
                let height = level_of(self.species, moment, 87.0);
                for side in [-1.0, 1.0] {
                    canvas.oval(at(side * 8.0, height), 11.5, 8.8 * flat, color);
                }
            }
            _ => {}
        }
    }

    fn cheeks(&self, canvas: &mut Canvas, moment: &Moment) {
        let coat = self.coat;
        let (apart, line) = match self.species {
            Species::Cat => (34.0, 86.0),
            Species::Fox => (29.0, 85.0),
        };
        let is_soft = coat.edge.is_some() || coat.pattern == Pattern::Points;
        let color = faded(BLUSH, if is_soft { 0.35 } else { 0.5 });
        let height = level_of(self.species, moment, line);
        for side in [-1.0, 1.0] {
            canvas.glow(at(side * apart, height), (7.5, 5.0), 0.0, color);
        }
    }

    fn nose_and_mouth(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let coat = self.coat;
        let is_fox = self.species == Species::Fox;
        let height = level_of(self.species, moment, if is_fox { 82.5 } else { 81.0 });
        let size = if is_large { 1.0 } else { 1.25 };
        canvas.apart(|canvas| {
            canvas.shift(0.0, height);
            if is_fox {
                canvas.scale(size * 1.35, size * 1.25);
            } else {
                canvas.scale(size, size);
            }
            filled(canvas, NOSE, coat.nose);
        });
        let ink = coat.mouth.unwrap_or(coat.ink);
        let below = at(0.0, height + if is_fox { 8.5 } else { 7.5 });
        match moment.face.mouth {
            Mouth::Smile | Mouth::Flat => {
                let width = if is_large { 6.4 } else { 7.6 };
                animal_mouth(canvas, at(0.0, height + 2.4), width, ink);
            }
            Mouth::Joyful => mouth(canvas, below, 10.5, moment.face, ink),
            Mouth::Surprised => mouth(canvas, below, 9.0, moment.face, ink),
            Mouth::Eating | Mouth::Wavy => mouth(canvas, below, 9.5, moment.face, ink),
        }
    }

    fn whiskers(&self, canvas: &mut Canvas, moment: &Moment) {
        let coat = self.coat;
        let color = coat.whiskers.unwrap_or_else(|| faded(coat.ink, 0.5));
        let trembling = moment.swing(2.0, 0.0) * 0.6;
        for side in [-1.0, 1.0] {
            for (line, rise) in [(83.0, -2.0), (88.0, 2.0)] {
                let y = level_of(self.species, moment, line);
                let whisker = Path::from(at(side * 33.0, y)).bend(
                    at(side * 47.0, y + rise * 0.5),
                    at(side * 61.0, y + rise * 2.0 + trembling),
                );
                canvas.stroke(&whisker, 1.3, color);
            }
        }
    }
}

fn height_of(moment: &Moment) -> f32 {
    let lowest = if moment.mood == Mood::OutOfLimit {
        0.7
    } else {
        0.76
    };
    lerp(1.0, lowest, moment.melt)
}

/// Where a height of the box ends up. The face gets less flat than the body.
pub(super) fn level_of(species: Species, moment: &Moment, y: f32) -> f32 {
    let eyes = if species == Species::Fox { 70.0 } else { 73.0 };
    (eyes - GROUND) * height_of(moment)
        + (y - eyes) * lerp(1.0, 0.86, moment.melt)
        + moment.eating * 1.5
        + moment.melt * 2.0
}

fn stripe(canvas: &mut Canvas, from: Point, to: Point, width: f32, color: Color) {
    let (x, y) = (to.x - from.x, to.y - from.y);
    let half = width / 2.0 / x.hypot(y);
    let side = at(-y * half, x * half);
    let middle = at(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
    let near = |point: Point, amount: f32| at(point.x + side.x * amount, point.y + side.y * amount);
    let stripe = Path::from(near(from, 1.0))
        .bend(near(middle, 0.8), to)
        .bend(near(middle, -0.8), near(from, -1.0))
        .close();
    canvas.fill(&stripe, color);
}
