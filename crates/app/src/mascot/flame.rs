use std::f32::consts::PI;

use refined_windows_core::claude::Mood;
use refined_windows_core::scene::{Color, Point};

use super::canvas::{Canvas, Ink, Path, WHITE, at, faded, hex};
use super::face::{EyeLook, eye, mouth};
use super::motion::Moment;

pub(super) struct Flame {
    edge: Color,
    outer: Color,
    inner: Color,
    heart: Color,
    ink: Color,
    light: Color,
}

pub(super) const FLAMES: [Flame; 4] = [
    Flame {
        edge: hex(0x00ff_4b2b),
        outer: hex(0x00ff_8a2a),
        inner: hex(0x00ff_d34d),
        heart: hex(0x00ff_f6c4),
        ink: hex(0x005a_1a10),
        light: hex(0x00ff_7a33),
    },
    Flame {
        edge: hex(0x002f_5bff),
        outer: hex(0x003a_a0ff),
        inner: hex(0x008b_e6ff),
        heart: hex(0x00ef_fdff),
        ink: hex(0x000f_2560),
        light: hex(0x004d_9bff),
    },
    Flame {
        edge: hex(0x008a_2be8),
        outer: hex(0x00c2_5bff),
        inner: hex(0x00f5_a8ff),
        heart: hex(0x00ff_f0ff),
        ink: hex(0x003d_0d5c),
        light: hex(0x00b7_65ff),
    },
    Flame {
        edge: hex(0x000f_9f6e),
        outer: hex(0x0035_d48f),
        inner: hex(0x00b6_f79a),
        heart: hex(0x00f8_ffe0),
        ink: hex(0x000b_4030),
        light: hex(0x003f_e0a0),
    },
];

pub(super) const EYE_RADIUS: f32 = 8.8;
const COLD_INK: Color = hex(0x00f4_ecf2);
const CHEEK: Color = hex(0x00ff_5a4d);
const SMOKE: Color = hex(0x00b9_b4c4);

impl Flame {
    pub(super) const fn color(&self) -> Color {
        self.outer
    }

    pub(super) fn draw(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let cold = (1.0 - moment.heat * 1.9).clamp(0.0, 1.0);
        if cold > 0.01 {
            canvas.apart(|canvas| {
                canvas.fade(cold);
                self.coal(canvas, moment);
            });
            if moment.mood == Mood::OutOfLimit {
                smoke(canvas, moment);
            }
        }
        if cold < 0.99 {
            canvas.apart(|canvas| {
                canvas.fade(1.0 - cold);
                self.fire(canvas, moment);
            });
        }
        if is_large && moment.heat > 0.8 {
            self.sparks(canvas, moment);
        }
        self.face(canvas, moment, cold);
    }

    fn face(&self, canvas: &mut Canvas, moment: &Moment, cold: f32) {
        let is_cold = cold > 0.5;
        let ink = if is_cold { COLD_INK } else { self.ink };
        let look = EyeLook {
            radius: EYE_RADIUS,
            ink,
            shine: is_cold.then_some(COLD_INK),
            iris: None,
            lid: ink,
        };
        let height = eye_height(moment);
        let cheek = faded(CHEEK, if is_cold { 0.3 } else { 0.6 });
        for side in [-1.0, 1.0] {
            eye(canvas, at(side * 16.0, height), look, moment.face);
            canvas.glow(at(side * 27.0, height + 11.0), (8.0, 5.44), 0.0, cheek);
        }
        mouth(canvas, at(0.0, height + 12.0), 11.5, moment.face, ink);
    }

    fn fire(&self, canvas: &mut Canvas, moment: &Moment) {
        let heat = moment.heat;
        let glow = (0.36 + 0.08 * flicker(moment, 6.0, 0.0)) * heat;
        canvas.glow(at(0.0, -46.0), (92.0, 86.0), 0.0, faded(self.light, glow));
        let outside = tongue(moment, 1.0, 0.0);
        let upwards = Ink::Across(
            at(0.0, -110.0 * heat),
            at(0.0, 4.0),
            vec![(0.0, self.edge), (0.75, self.outer), (1.0, self.outer)],
        );
        canvas.fill(&outside, upwards);
        canvas.fill(&tongue(moment, 0.84, 0.5), self.outer);
        let upwards = Ink::Across(
            at(0.0, -80.0),
            at(0.0, 0.0),
            vec![(0.0, self.outer), (0.45, self.inner), (1.0, self.inner)],
        );
        canvas.fill(&tongue(moment, 0.68, 1.0), upwards);
        canvas.clipped(&outside, |canvas| {
            canvas.glow(at(0.0, -14.0), (36.0, 26.0), 0.0, faded(self.heart, 0.95));
            canvas.glow(at(-30.0, -44.0), (9.0, 24.0), 0.25, faded(WHITE, 0.42));
        });
    }

    fn coal(&self, canvas: &mut Canvas, moment: &Moment) {
        let outline = [
            at(-6.0, -48.0),
            at(18.0, -46.0),
            at(37.0, -30.0),
            at(42.0, -9.0),
            at(24.0, 3.0),
            at(-14.0, 3.0),
            at(-39.0, -3.0),
            at(-41.0, -22.0),
            at(-27.0, -41.0),
        ];
        let coal = Path::around(&outline, 0.8);
        let (light, base, dark) = (hex(0x008d_8794), hex(0x0055_505f), hex(0x002a_2631));
        let colors = vec![(0.0, light), (0.42, base), (1.0, dark)];
        canvas.fill(&coal, Ink::Around(at(-12.6, -33.3), 56.7, colors));
        canvas.clipped(&coal, |canvas| {
            canvas.glow(at(4.2, -5.3), (46.2, 11.3), 0.0, faded(dark, 0.75));
            canvas.glow(at(30.2, -13.9), (17.6, 18.9), -0.25, faded(WHITE, 0.35));
            canvas.glow(at(-15.1, -38.2), (26.0, 9.7), -0.32, faded(WHITE, 0.25));
        });
        let ember = faded(self.outer, 0.775 + 0.225 * moment.swing(1.6, 0.0));
        let left = [at(-34.0, -18.0), at(-27.0, -9.0), at(-29.0, -1.0)];
        let right = [
            at(30.0, -31.0),
            at(33.0, -20.0),
            at(27.0, -12.0),
            at(30.0, -4.0),
        ];
        canvas.stroke(&Path::through(&left, 1.0), 2.6, ember);
        canvas.stroke(&Path::through(&right, 1.0), 2.6, ember);
    }

    fn sparks(&self, canvas: &mut Canvas, moment: &Moment) {
        for spark in [0.0, 1.0, 2.0, 3.0] {
            let along = moment.cycle(0.7, spark * 0.27);
            let place = at(
                (spark * 7.0 + along * 4.0).sin() * 30.0,
                -62.0 - along * 66.0,
            );
            let radius = 2.4 * (1.0 - along) + 0.6;
            canvas.oval(place, radius, radius, faded(self.inner, 1.0 - along));
        }
    }
}

pub(super) fn eye_height(moment: &Moment) -> f32 {
    -34.0 + (1.0 - moment.heat * 1.9).clamp(0.0, 1.0) * 8.0
}

fn smoke(canvas: &mut Canvas, moment: &Moment) {
    for puff in [0.0, 1.0, 2.0] {
        let along = moment.cycle(0.32, puff / 3.0);
        let radius = 7.0 + along * 9.0;
        let place = at((along * 5.0 + puff).sin() * 9.0, -52.0 - along * 58.0);
        let opacity = 0.55 * (along * PI).sin();
        canvas.glow(place, (radius, radius), 0.0, faded(SMOKE, opacity));
    }
}

fn flicker(moment: &Moment, speed: f32, start: f32) -> f32 {
    moment.swing(speed, start) * 0.6 + moment.swing(speed * 1.73, start * 2.1) * 0.4
}

/// One of the layers of the fire, smaller towards the heart and a little out of step.
fn tongue(moment: &Moment, size: f32, delay: f32) -> Path {
    let heat = moment.heat;
    let (height, width) = (size * (0.42 + 0.62 * heat), size * (0.72 + 0.28 * heat));
    let dance = |speed: f32, start: f32| flicker(moment, speed, start + delay) * (4.0 + heat * 5.0);
    let on = |x: f32, y: f32| at(x * width, y * height);
    let pushed =
        |point: Point, lag: f32, x: f32, y: f32| at(point.x + moment.lag * lag + x, point.y - y);
    let points = [
        pushed(
            on(5.0, -118.0),
            26.0,
            dance(4.0, 0.0) * 0.9,
            dance(5.0, 1.0),
        ),
        pushed(on(13.0, -92.0), 12.0, 0.0, 0.0),
        pushed(on(24.0, -78.0), 6.0, 0.0, 0.0),
        pushed(
            on(37.0, -90.0),
            14.0,
            dance(5.0, 3.0) * 0.5,
            dance(6.0, 2.0),
        ),
        on(42.0, -62.0),
        on(49.0, -35.0),
        on(38.0, -7.0),
        at(0.0, 3.0 * size),
        on(-38.0, -7.0),
        on(-49.0, -36.0),
        on(-41.0, -62.0),
        pushed(
            on(-36.0, -82.0),
            12.0,
            dance(4.6, 5.0) * 0.5,
            dance(5.4, 4.0),
        ),
        pushed(on(-23.0, -74.0), 5.0, 0.0, 0.0),
        pushed(on(-9.0, -94.0), 9.0, 0.0, 0.0),
    ];
    Path::around(&points, 0.92)
}
