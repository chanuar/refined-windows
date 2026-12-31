use std::f32::consts::{FRAC_PI_2, PI};

use refined_windows_core::claude::Mood;
use refined_windows_core::scene::{Color, Point};

use super::canvas::{Canvas, Path, WHITE, arch, at, faded, hex, lerp};
use super::motion::{BITES_PER_SECOND, Moment};

const CODE: [Color; 5] = [
    hex(0x007e_e0ff),
    hex(0x00ff_d166),
    hex(0x00ff_8fb3),
    hex(0x00b6_9cff),
    hex(0x008d_f0b2),
];
const NIGHT: Color = hex(0x001c_1838);
const SHADOW: Color = hex(0x000a_0714);
const DROP: Color = hex(0x008f_d3ff);
const ASKS: Color = hex(0x00ff_cb45);
const ASKS_EDGE: Color = hex(0x00e8_960f);
const ASKS_INK: Color = hex(0x003d_2600);
const DONE: Color = hex(0x006f_f0b8);
const DONE_EDGE: Color = hex(0x001f_a676);
const DONE_INK: Color = hex(0x0007_402c);
const EMPTY: Color = hex(0x00ff_8068);

/// A crumb takes this many bites to reach the mouth.
const BITES_ON_THE_WAY: f32 = 3.0;
const CONFETTI_AT: f32 = 0.4;

pub(super) fn shadow(canvas: &mut Canvas, moment: &Moment) {
    let size = 1.0 - moment.lift.min(60.0) / 110.0;
    let shape = (56.0 * size * moment.squash, 8.0 * size);
    canvas.glow(at(0.0, 3.0), shape, 0.0, faded(SHADOW, 0.42 * size));
}

fn color_of(index: usize) -> Color {
    CODE.into_iter().cycle().nth(index).unwrap_or(WHITE)
}

/// Pieces of code that fly to its mouth, one for each bite.
pub(super) fn crumbs(canvas: &mut Canvas, moment: &Moment, mouth: Point, is_large: bool) {
    let mouth_now = at(mouth.x + 4.0, mouth.y - moment.lift);
    for (bite, start) in [0.0, 0.2, 0.4, 0.6, 0.8].into_iter().enumerate() {
        let bites = (moment.cycle(BITES_PER_SECOND / 5.0, -start)) * 5.0;
        let along = bites / BITES_ON_THE_WAY;
        if along >= 1.0 {
            continue;
        }
        let eased = along * along * (3.0 - 2.0 * along);
        let lane = [0.0, 8.0, 16.0]
            .into_iter()
            .cycle()
            .nth(bite)
            .unwrap_or(0.0);
        let from = at(104.0, mouth.y - 36.0 + lane);
        let over = at(62.0, mouth.y + 16.0);
        let away = 1.0 - eased;
        let on = |from: f32, over: f32, to: f32| {
            away * away * from + 2.0 * eased * away * over + eased * eased * to
        };
        let size = lerp(1.25, 0.35, eased * eased) * if is_large { 1.0 } else { 1.35 };
        canvas.apart(|canvas| {
            let arrives = ((1.0 - along) * 9.0 - 0.5).clamp(0.0, 1.0);
            canvas.fade(moment.eating * (along * 6.0).min(1.0) * arrives);
            canvas.shift(
                on(from.x, over.x, mouth_now.x),
                on(from.y, over.y, mouth_now.y),
            );
            canvas.turn(-0.35 + eased * 1.1);
            canvas.scale(size, size);
            let first = Path::rounded_box(-10.0, -5.5, 19.0, 4.6, 2.3);
            let second = Path::rounded_box(-7.0, 1.5, 13.0, 4.6, 2.3);
            canvas.fill(&first, color_of(bite * 2));
            canvas.fill(&second, color_of(bite * 2 + 1));
        });
    }
}

pub(super) fn sleep(canvas: &mut Canvas, moment: &Moment, mouth: Point, is_large: bool) {
    for start in [0.0, 1.0 / 3.0, 2.0 / 3.0] {
        let along = moment.cycle(0.27, start);
        let size = (5.0 + along * 7.0) * if is_large { 0.5 } else { 0.65 };
        let center = at(
            40.0 + along * 20.0 + (along * 7.0).sin() * 4.0,
            -62.0 - along * 52.0,
        );
        let on = |x: f32, y: f32| at(center.x + size * x, center.y + size * y);
        let letter = Path::from(on(-1.0, -1.0))
            .line(on(1.0, -1.0))
            .line(on(-1.0, 1.0))
            .line(on(1.0, 1.0));
        canvas.apart(|canvas| {
            canvas.fade((along * PI).sin());
            if is_large {
                canvas.stroke(&letter, 5.4, NIGHT);
            }
            let width = if is_large { 3.0 } else { 4.0 };
            canvas.stroke(&letter, width, hex(0x00e6_e4ff));
        });
    }
    if is_large {
        nose_bubble(canvas, moment, mouth);
    }
}

fn nose_bubble(canvas: &mut Canvas, moment: &Moment, mouth: Point) {
    let along = moment.cycle(0.24, 0.0);
    if along >= 0.86 {
        return;
    }
    let growth = 8.5 * (along / 0.86 * FRAC_PI_2).sin();
    let radius = 2.0 + growth * (0.86 + 0.14 * moment.swing(1.5, 0.0));
    let (left, y) = (9.0, mouth.y * 0.66);
    let center = at(left + radius * 0.6, y);
    let bubble = Path::oval(center, radius, radius);
    canvas.fill(&bubble, faded(hex(0x00cf_eaff), 0.5));
    canvas.stroke(&bubble, 1.3, faded(WHITE, 0.75));
    canvas.oval(
        at(left + radius * 0.3, y - radius * 0.4),
        radius * 0.24,
        radius * 0.2,
        faded(WHITE, 0.88),
    );
}

pub(super) fn sweat(canvas: &mut Canvas, moment: &Moment) {
    let along = moment.cycle(0.4, 0.0) * 1.4;
    if along >= 1.0 {
        return;
    }
    canvas.apart(|canvas| {
        canvas.fade(1.0 - along * along);
        canvas.shift(40.0, -62.0 + along * 24.0);
        let drop = Path::from(at(0.0, -9.0))
            .curve(at(8.0, 2.0), at(6.0, 9.0), at(0.0, 9.0))
            .curve(at(-6.0, 9.0), at(-8.0, 2.0), at(0.0, -9.0))
            .close();
        canvas.fill(&drop, DROP);
        canvas.oval(at(-2.0, 3.0), 1.5, 2.4, faded(WHITE, 0.8));
    });
}

pub(super) fn confetti(canvas: &mut Canvas, moment: &Moment) {
    let since = moment.time - CONFETTI_AT;
    if !(0.0..1.7).contains(&since) {
        return;
    }
    let paper = Path::rounded_box(-4.0, -2.2, 8.0, 4.4, 1.4);
    let opacity = ((1.7 - since) * 2.0).min(1.0) * (since * 5.0 - 0.4).clamp(0.0, 1.0);
    let mut place = 0.0;
    for index in 0..16 {
        let angle = -FRAC_PI_2 + (place / 15.0 - 0.5) * 2.5;
        let speed = 78.0 + (place * 37.0) % 46.0;
        canvas.apart(|canvas| {
            canvas.fade(opacity);
            canvas.shift(
                angle.cos() * speed * since,
                -58.0 + angle.sin() * speed * since * 1.35 + 96.0 * since * since,
            );
            canvas.turn(since * 6.0 + place);
            canvas.scale(1.0, (since * 9.0 + place).cos());
            canvas.fill(&paper, color_of(index));
        });
        place += 1.0;
    }
}

/// What it says over its head: a question, a permission, that it is done or that it has no limit.
pub(super) fn bubble(canvas: &mut Canvas, moment: &Moment, is_large: bool) {
    if moment.bubble <= 0.0 {
        return;
    }
    let size = if is_large { 1.0 } else { 1.24 };
    let is_empty = moment.mood == Mood::OutOfLimit;
    let place = if is_empty {
        at(70.0, -94.0)
    } else {
        at(72.0, -122.0)
    };
    canvas.apart(|canvas| {
        canvas.shift(place.x, place.y + moment.swing(2.4, 0.0) * 2.0);
        canvas.scale(size, size);
        canvas.turn(moment.swing(2.0, 0.0) * 0.04);
        match moment.mood {
            Mood::OutOfLimit => battery(canvas, is_large),
            Mood::Finished => {
                balloon(canvas, DONE, DONE_EDGE, is_large);
                let check = Path::from(at(-8.0, -1.0))
                    .line(at(-2.0, 5.5))
                    .line(at(9.0, -7.0));
                canvas.stroke(&check, 5.0, DONE_INK);
            }
            Mood::WantsPermission => {
                balloon(canvas, ASKS, ASKS_EDGE, is_large);
                padlock(canvas);
            }
            _ => {
                balloon(canvas, ASKS, ASKS_EDGE, is_large);
                question_mark(canvas);
            }
        }
    });
}

fn balloon(canvas: &mut Canvas, fill: Color, edge: Color, is_large: bool) {
    let balloon = Path::drawn(
        "M-18 -4C-18 -14 -12 -19 0 -19C12 -19 18 -14 18 -4L18 2C18 12 12 17 1 17C-2 17 -4 16.8 -6 16.4C-10 21.5 -17 25 -25 25.5C-20.5 21.5 -17.6 17 -16.4 10.4C-17.6 8 -18 5 -18 2Z",
    );
    if is_large {
        let shade = faded(Color::black(255), 0.3);
        canvas.glow(at(0.0, 1.0), (30.0, 30.0), 0.0, shade);
    }
    canvas.fill(&balloon, edge);
    canvas.clipped(&balloon, |canvas| {
        canvas.shift(0.0, -2.6);
        canvas.fill(&balloon, fill);
    });
    canvas.shift(0.0, -1.4);
}

fn question_mark(canvas: &mut Canvas) {
    let hook = Path::from(at(-6.0, -5.4))
        .curve(at(-5.6, -13.6), at(7.0, -13.2), at(6.6, -5.4))
        .curve(at(6.4, -1.2), at(0.0, -1.6), at(0.0, 2.4));
    canvas.stroke(&hook, 4.8, ASKS_INK);
    canvas.oval(at(0.0, 10.0), 2.8, 2.8, ASKS_INK);
}

fn padlock(canvas: &mut Canvas) {
    let shackle = arch(at(0.0, -5.0), 5.6);
    canvas.stroke(&shackle, 4.2, ASKS_INK);
    let sides = Path::from(at(-5.6, -5.0)).line(at(-5.6, -2.0));
    canvas.stroke(&sides, 4.2, ASKS_INK);
    let sides = Path::from(at(5.6, -5.0)).line(at(5.6, -2.0));
    canvas.stroke(&sides, 4.2, ASKS_INK);
    canvas.fill(&Path::rounded_box(-9.6, -2.4, 19.2, 14.0, 4.0), ASKS_INK);
    canvas.oval(at(0.0, 4.6), 2.2, 2.6, ASKS);
}

fn battery(canvas: &mut Canvas, is_large: bool) {
    canvas.shift(0.0, -1.4);
    let case = Path::rounded_box(-20.0, -11.0, 36.0, 22.0, 6.0);
    canvas.stroke(&case, if is_large { 9.0 } else { 11.0 }, NIGHT);
    canvas.fill(&case, NIGHT);
    canvas.stroke(&case, 4.0, EMPTY);
    let tip = Path::from(at(21.5, -3.0)).line(at(21.5, 3.0));
    canvas.stroke(&tip, 4.0, EMPTY);
    canvas.fill(&Path::rounded_box(-15.0, -6.0, 6.0, 12.0, 1.5), EMPTY);
}
