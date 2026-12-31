use refined_windows_core::claude::Mood;
use refined_windows_core::scene::{Color, Point};

use super::canvas::{Canvas, Ink, Path, at, faded, hex, lerp};
use super::face::{EyeLook, brow, eye, mouth};
use super::motion::{Moment, Mouth};

pub(super) struct Ghost {
    edge: Color,
    outer: Color,
    inner: Color,
    heart: Color,
    ink: Color,
    light: Color,
}

pub(super) const GHOSTS: [Ghost; 4] = [
    Ghost {
        edge: hex(0x0075_66e8),
        outer: hex(0x00a9_9bff),
        inner: hex(0x00dc_d5ff),
        heart: hex(0x00ff_ffff),
        ink: hex(0x0023_1a52),
        light: hex(0x008f_80ff),
    },
    Ghost {
        edge: hex(0x0013_a88c),
        outer: hex(0x0058_d9bb),
        inner: hex(0x00c4_f7e6),
        heart: hex(0x00ff_ffff),
        ink: hex(0x000a_3a34),
        light: hex(0x004f_e0bd),
    },
    Ghost {
        edge: hex(0x00dd_5299),
        outer: hex(0x00ff_92c4),
        inner: hex(0x00ff_d6ea),
        heart: hex(0x00ff_ffff),
        ink: hex(0x004f_1236),
        light: hex(0x00ff_86bd),
    },
    Ghost {
        edge: hex(0x004a_5475),
        outer: hex(0x007d_89b0),
        inner: hex(0x00bc_c5e0),
        heart: hex(0x00f3_f5fd),
        ink: hex(0x0016_1a2b),
        light: hex(0x0083_90bd),
    },
];

const CHEEK: Color = hex(0x00ff_7fae);

impl Ghost {
    pub(super) const fn color(&self) -> Color {
        self.outer
    }

    pub(super) fn draw(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let height = height_of(moment);
        let glow = (0.32 + 0.08 * moment.swing(2.0, 0.0)) * moment.fade;
        canvas.glow(
            at(0.0, -54.0 * height),
            (84.0, 78.0 * height),
            0.0,
            faded(self.light, glow),
        );
        canvas.apart(|canvas| {
            canvas.fade(lerp(1.0, moment.fade, 0.6));
            self.sheet(canvas, moment, height);
            self.face(canvas, moment, is_large);
        });
    }

    fn sheet(&self, canvas: &mut Canvas, moment: &Moment, height: f32) {
        let outside = sheet_outline(moment, 1.0, 0.0);
        let downwards =
            |from: f32, to: f32, colors| Ink::Across(at(0.0, from), at(0.0, to), colors);
        canvas.fill(
            &outside,
            downwards(
                -118.0 * height,
                4.0,
                vec![(0.0, self.outer), (1.0, self.edge)],
            ),
        );
        canvas.clipped(&outside, |canvas| {
            canvas.fill(&sheet_outline(moment, 0.88, -1.5), self.inner);
            let colors = vec![(0.0, self.heart), (0.62, self.heart), (1.0, self.inner)];
            canvas.fill(
                &sheet_outline(moment, 0.75, -2.5),
                downwards(-100.0 * height, 0.0, colors),
            );
        });
    }

    fn face(&self, canvas: &mut Canvas, moment: &Moment, is_large: bool) {
        let radius = eye_radius(is_large);
        let look = EyeLook {
            radius,
            ink: self.ink,
            shine: None,
            iris: None,
            lid: self.ink,
        };
        let height = eye_height(moment);
        let cheek = faded(CHEEK, 0.55);
        for side in [-1.0, 1.0] {
            eye(canvas, at(1.0 + side * 17.0, height), look, moment.face);
            if moment.face.mouth == Mouth::Surprised {
                let top = height - radius * 1.85;
                brow(canvas, 1.0 + side * 17.0, top, side, self.ink);
            }
            let cheek_at = at(1.0 + side * 29.0, height + 13.0);
            canvas.glow(cheek_at, (8.5, 5.8), 0.0, cheek);
        }
        mouth(canvas, at(1.0, height + 14.0), 12.0, moment.face, self.ink);
    }
}

pub(super) const fn eye_radius(is_large: bool) -> f32 {
    if is_large { 9.0 } else { 10.0 }
}

pub(super) fn eye_height(moment: &Moment) -> f32 {
    -62.0 * height_of(moment) - moment.melt
}

fn height_of(moment: &Moment) -> f32 {
    let lowest = if moment.mood == Mood::OutOfLimit {
        0.6
    } else {
        0.72
    };
    lerp(1.0, lowest, moment.melt)
}

/// The sheet, smaller towards its middle, with a hem that never stops moving.
fn sheet_outline(moment: &Moment, size: f32, lower: f32) -> Path {
    let (melt, lag) = (moment.melt, moment.lag);
    let (height, width) = (height_of(moment), 1.0 + melt * 0.12);
    let hem = |place: f32| moment.swing(2.6, place * 1.5) * (2.0 + moment.energy * 2.0);
    let on = |x: f32, y: f32| -> Point {
        let arm = if x.abs() > 46.0 {
            x.signum() * (46.0 + (x.abs() - 46.0) * (1.0 - melt * 0.8))
        } else {
            x
        };
        let swept = -22.0 * (1.0 + y / 110.0) + 16.0 * (-y - 70.0).max(0.0) / 40.0;
        at(
            (arm * size + lag * swept) * width,
            ((y + 54.0) * size - 54.0 + lower) * height,
        )
    };
    let (right, left) = (hem(1.0) * 0.6, hem(4.0) * 0.6);
    let (first, second, third) = (hem(0.0), hem(2.0), hem(3.0));
    Path::from(on(0.0, -114.0))
        .curve(on(28.0, -114.0), on(46.0, -94.0), on(46.0, -66.0))
        .curve(on(47.0, -60.0), on(53.0, -61.0), on(59.0, -58.0 + right))
        .curve(
            on(68.0, -52.0 + right),
            on(64.0, -41.0 + right),
            on(54.0, -41.0),
        )
        .curve(on(48.0, -41.0), on(45.0, -40.0), on(44.0, -34.0))
        .curve(on(42.0, -24.0), on(42.0, -14.0), on(39.0, -5.0 + first))
        .curve(on(36.0, 3.0 + first), on(27.0, 3.0 + first), on(23.0, -4.0))
        .curve(on(20.0, -11.0), on(15.0, -11.0), on(12.0, -4.0 + second))
        .curve(
            on(8.0, 5.0 + second),
            on(-5.0, 5.0 + second),
            on(-9.0, -4.0),
        )
        .curve(on(-12.0, -11.0), on(-17.0, -11.0), on(-21.0, -5.0))
        .curve(
            on(-26.0, 3.0 + third),
            on(-36.0, 3.0 + third),
            on(-39.0, -6.0 + third),
        )
        .curve(on(-42.0, -14.0), on(-42.0, -24.0), on(-44.0, -34.0))
        .curve(on(-45.0, -40.0), on(-48.0, -41.0), on(-54.0, -41.0))
        .curve(
            on(-64.0, -41.0 + left),
            on(-68.0, -52.0 + left),
            on(-59.0, -58.0 + left),
        )
        .curve(on(-53.0, -61.0), on(-47.0, -60.0), on(-46.0, -66.0))
        .curve(on(-46.0, -94.0), on(-28.0, -114.0), on(0.0, -114.0))
        .close()
}
