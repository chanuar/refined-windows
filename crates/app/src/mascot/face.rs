use refined_windows_core::scene::{Color, Point};

use super::canvas::{Canvas, Ink, Path, WHITE, at, faded, hex, mix};
use super::motion::{Eyes, Face, Mouth};

const EYE_LIGHT: Color = hex(0x007a_5a9c);
const INSIDE: Color = hex(0x005a_1f33);
const TONGUE: Color = hex(0x00ff_8a96);

/// How far the eyes go to the side, for an eye of radius one.
pub(super) const REACH: Point = at(0.34, 0.26);

#[derive(Debug, Clone, Copy)]
pub(super) struct EyeLook {
    pub(super) radius: f32,
    pub(super) ink: Color,
    /// The lighter lower half, when it is not made from the ink.
    pub(super) shine: Option<Color>,
    pub(super) iris: Option<Color>,
    /// The line of a closed or tired eye.
    pub(super) lid: Color,
}

pub(super) fn eye(canvas: &mut Canvas, center: Point, look: EyeLook, face: Face) {
    let side = if center.x < 0.0 { -1.0 } else { 1.0 };
    canvas.eyes(|canvas| {
        canvas.shift(center.x, center.y);
        match face.eyes {
            Eyes::Happy => eyelid(canvas, look, -1.0),
            Eyes::Shut => eyelid(canvas, look, 0.72),
            _ if face.open < 0.16 => eyelid(canvas, look, 0.72),
            Eyes::Open => pupil(canvas, look, face),
            Eyes::Tired => tired_eye(canvas, look, face, side),
        }
    });
}

fn eyelid(canvas: &mut Canvas, look: EyeLook, bend: f32) {
    let radius = look.radius;
    let end = -bend * radius * 0.18;
    let line = Path::from(at(-radius * 0.92, end))
        .bend(at(0.0, bend * radius * 1.05), at(radius * 0.92, end));
    canvas.stroke(&line, (radius * 0.36).max(2.6), look.lid);
}

fn tired_eye(canvas: &mut Canvas, look: EyeLook, face: Face, side: f32) {
    let radius = look.radius;
    let on = |x: f32, y: f32| at(side * radius * x, radius * y);
    let below_the_lid = Path::from(on(-1.6, -0.72))
        .line(on(1.6, 0.5))
        .line(on(2.0, 3.0))
        .line(on(-2.0, 3.0))
        .close();
    canvas.clipped(&below_the_lid, |canvas| pupil(canvas, look, face));
    let lid = Path::from(on(-1.02, -0.5)).bend(on(0.0, -0.32), on(1.1, 0.34));
    canvas.stroke(&lid, (radius * 0.36).max(2.6), look.lid);
}

fn pupil(canvas: &mut Canvas, look: EyeLook, face: Face) {
    let radius = look.radius;
    let place = at(
        face.gaze.x * radius * REACH.x,
        face.gaze.y * radius * REACH.y,
    );
    let (width, height) = (
        radius * 0.86 * face.wide,
        radius * 1.14 * face.open * face.wide,
    );
    if let Some(iris) = look.iris {
        let middle = at(0.0, 0.0);
        canvas.oval(middle, width * 1.12, height * 1.04, look.ink);
        canvas.oval(middle, width * 0.98, height * 0.92, iris);
        let shine = (width * 0.9, height * 0.5);
        canvas.glow(at(0.0, height * 0.5), shine, 0.0, faded(WHITE, 0.5));
        canvas.oval(place, width * 0.8, height * 0.8, look.ink);
    } else {
        let light = look.shine.unwrap_or_else(|| mix(look.ink, EYE_LIGHT, 0.45));
        let ink = Ink::Across(
            at(0.0, -height),
            at(0.0, height),
            vec![(0.0, look.ink), (1.0, light)],
        );
        canvas.oval(place, width, height, ink);
    }
    let glint = radius * 0.31;
    canvas.oval(
        at(place.x - width * 0.3, place.y - height * 0.38),
        glint,
        glint * (face.open * 1.2).min(1.0),
        WHITE,
    );
    canvas.oval(
        at(place.x + width * 0.34, place.y + height * 0.4),
        radius * 0.15,
        radius * 0.15,
        faded(WHITE, 0.69),
    );
}

/// A mouth like the one of cats, which most animals have when they say nothing.
pub(super) fn animal_mouth(canvas: &mut Canvas, center: Point, width: f32, ink: Color) {
    let line = Path::from(at(-width * 0.8, -width * 0.02))
        .bend(at(-width * 0.42, width * 0.56), at(0.0, 0.0))
        .bend(
            at(width * 0.42, width * 0.56),
            at(width * 0.8, -width * 0.02),
        );
    canvas.apart(|canvas| {
        canvas.shift(center.x, center.y);
        canvas.stroke(&line, line_width(width), ink);
    });
}

fn line_width(width: f32) -> f32 {
    (width * 0.2).max(2.3)
}

pub(super) fn mouth(canvas: &mut Canvas, center: Point, width: f32, face: Face, ink: Color) {
    let on = |x: f32, y: f32| at(width * x, width * y);
    let line = line_width(width);
    canvas.apart(|canvas| {
        canvas.shift(center.x, center.y);
        match face.mouth {
            Mouth::Eating => {
                let size = on(0.34 + 0.2 * face.bite, 0.08 + 0.6 * face.bite);
                let open = Path::oval(at(0.0, 0.0), size.x, size.y);
                open_mouth(canvas, &open, Some(size), line, ink);
            }
            Mouth::Surprised => {
                let size = on(0.34, 0.42);
                let open = Path::oval(at(0.0, 0.0), size.x, size.y);
                open_mouth(canvas, &open, None, line, ink);
            }
            Mouth::Joyful => {
                let size = on(0.78, 0.72);
                let (left, right) = (at(-size.x, -1.0), at(size.x, -1.0));
                let open = Path::from(left)
                    .bend(on(0.0, 0.16), right)
                    .curve(
                        at(size.x * 0.9, size.y * 1.25),
                        at(-size.x * 0.9, size.y * 1.25),
                        left,
                    )
                    .close();
                open_mouth(canvas, &open, Some(size), line, ink);
            }
            Mouth::Wavy => {
                let wave = Path::from(on(-0.75, 0.12))
                    .curve(on(-0.4, -0.34), on(-0.2, 0.42), on(0.0, 0.08))
                    .curve(on(0.2, -0.3), on(0.42, 0.42), on(0.75, 0.02));
                canvas.stroke(&wave, line, ink);
            }
            Mouth::Flat => {
                canvas.stroke(&Path::from(on(-0.42, 0.0)).line(on(0.42, 0.0)), line, ink);
            }
            Mouth::Smile => {
                let smile = Path::from(on(-0.72, -0.1)).bend(on(0.0, 0.72), on(0.72, -0.1));
                canvas.stroke(&smile, line, ink);
            }
        }
    });
}

fn open_mouth(canvas: &mut Canvas, open: &Path, tongue: Option<Point>, line: f32, ink: Color) {
    canvas.fill(open, INSIDE);
    if let Some(size) = tongue {
        canvas.clipped(open, |canvas| {
            canvas.oval(at(0.0, size.y * 0.95), size.x * 0.8, size.y * 0.6, TONGUE);
        });
    }
    canvas.stroke(open, line * 0.7, ink);
}

/// Raised, over an eye at `x` whose upper edge is at `y`.
pub(super) fn brow(canvas: &mut Canvas, x: f32, y: f32, side: f32, ink: Color) {
    let y = if side < 0.0 { y - 2.5 } else { y };
    let line =
        Path::from(at(x - side * 5.0, y + 0.5)).bend(at(x, y - 3.5), at(x + side * 6.0, y + 1.5));
    canvas.stroke(&line, 2.4, ink);
}
