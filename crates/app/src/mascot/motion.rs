use std::f32::consts::{PI, TAU};

use refined_windows_core::claude::{Mascot, Mood};
use refined_windows_core::scene::Point;

use super::canvas::at;

pub(super) const FRAMES_PER_SECOND: f32 = 12.0;
const LONGEST_STEP: f32 = 1.0 / 120.0;
/// The springs have forgotten where they started by then.
const LOOPS_TO_SETTLE: usize = 2;

const WORK_LOOP: f32 = 4.0;
pub(super) const BITES_PER_SECOND: f32 = 1.25;
const TILT_SIDE: f32 = 2.6;
const SHAKE_EVERY: f32 = 2.8;
const JUMP_EVERY: f32 = 3.4;
const SLEEP_LOOP: f32 = 4.0;
const LIMIT_LOOP: f32 = 5.0;
const BLINK: f32 = 0.16;
const BLINKS_AT: f32 = 0.55;

pub(super) const fn loop_seconds(mood: Mood) -> f32 {
    match mood {
        Mood::Working => WORK_LOOP,
        Mood::Asking => TILT_SIDE * 2.0,
        Mood::WantsPermission => SHAKE_EVERY * 2.0,
        Mood::Finished => JUMP_EVERY,
        Mood::Resting => SLEEP_LOOP,
        Mood::OutOfLimit => LIMIT_LOOP,
    }
}

/// The moment that says the most when nothing moves.
const fn still_moment(mood: Mood) -> f32 {
    match mood {
        Mood::Finished => 2.6,
        _ => 1.6,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Eyes {
    Open,
    Happy,
    Shut,
    Tired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mouth {
    Eating,
    Surprised,
    Flat,
    Joyful,
    Smile,
    Wavy,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Face {
    pub(super) eyes: Eyes,
    pub(super) mouth: Mouth,
    /// From 0, closed, to 1.
    pub(super) open: f32,
    pub(super) wide: f32,
    pub(super) bite: f32,
    pub(super) gaze: Point,
}

/// Everything that changes from one frame to the next.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    pub(super) mood: Mood,
    /// Since the loop started.
    pub(super) time: f32,
    pub(super) squash: f32,
    /// From sitting, 0, to lying flat, 1.
    pub(super) melt: f32,
    pub(super) perk: f32,
    pub(super) energy: f32,
    pub(super) heat: f32,
    pub(super) tilt: f32,
    pub(super) fade: f32,
    pub(super) eating: f32,
    /// What hangs follows a little later.
    pub(super) lag: f32,
    pub(super) lift: f32,
    pub(super) bubble: f32,
    pub(super) face: Face,
}

impl Moment {
    /// A swing that comes back to where it was when the loop ends.
    pub(super) fn swing(&self, speed: f32, start: f32) -> f32 {
        swing(self.mood, self.time, speed, start)
    }

    /// Goes from 0 to 1 again and again, about that many times each second.
    pub(super) fn cycle(&self, per_second: f32, start: f32) -> f32 {
        let whole = loop_seconds(self.mood);
        let times = (per_second * whole).round().max(1.0);
        (self.time / whole * times + start).rem_euclid(1.0)
    }
}

fn swing(mood: Mood, time: f32, speed: f32, start: f32) -> f32 {
    let whole = loop_seconds(mood);
    let turns = (speed * whole / TAU).round().max(1.0);
    (time / whole * turns * TAU + start).sin()
}

#[derive(Debug, Clone, Copy, Default)]
struct Spring {
    value: f32,
    velocity: f32,
}

impl Spring {
    const fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    fn follow(&mut self, target: f32, frequency: f32, damping: f32, step: f32) {
        let speed = frequency * TAU;
        let pull = speed * speed * (target - self.value) - 2.0 * damping * speed * self.velocity;
        self.velocity += pull * step;
        self.value += self.velocity * step;
    }
}

#[derive(Debug, Clone, Copy)]
struct Pose {
    squash: f32,
    melt: f32,
    perk: f32,
    energy: f32,
    heat: f32,
    tilt: f32,
    fade: f32,
    eating: f32,
    lift: f32,
}

const fn resting_pose(mood: Mood) -> Pose {
    let awake = Pose {
        squash: 1.0,
        melt: 0.0,
        perk: 1.0,
        energy: 1.0,
        heat: 1.0,
        tilt: 0.0,
        fade: 1.0,
        eating: 0.0,
        lift: 0.0,
    };
    match mood {
        Mood::Working => Pose {
            perk: 0.4,
            heat: 1.02,
            eating: 1.0,
            ..awake
        },
        Mood::Asking => Pose {
            squash: 0.95,
            energy: 0.6,
            ..awake
        },
        Mood::WantsPermission => Pose {
            squash: 0.92,
            energy: 0.35,
            heat: 1.1,
            ..awake
        },
        Mood::Finished => Pose {
            perk: 0.9,
            heat: 1.2,
            ..awake
        },
        Mood::Resting => Pose {
            squash: 1.02,
            melt: 0.75,
            perk: -0.5,
            energy: 0.12,
            heat: 0.62,
            fade: 0.92,
            ..awake
        },
        Mood::OutOfLimit => Pose {
            squash: 1.02,
            melt: 0.95,
            perk: -1.0,
            energy: 0.1,
            heat: 0.0,
            fade: 0.62,
            ..awake
        },
    }
}

fn highest_jump(mascot: Mascot) -> f32 {
    match mascot {
        Mascot::Flame => 46.0,
        Mascot::Ghost => 20.0,
        _ => 36.0,
    }
}

fn jump(pose: &mut Pose, moment: f32, highest: f32) {
    match moment {
        ..0.16 => pose.squash = 1.17,
        0.16..0.66 => {
            let along = (moment - 0.16) / 0.5;
            pose.lift = highest * (along * PI).sin();
            pose.squash = 0.88;
            pose.tilt = 0.1 * (along * TAU).sin();
        }
        0.66..0.8 => pose.squash = 1.15,
        0.8..1.12 => {
            pose.lift = 15.0 * ((moment - 0.8) / 0.32 * PI).sin();
            pose.squash = 0.95;
        }
        1.12..1.24 => pose.squash = 1.06,
        _ => {}
    }
}

fn wanted_pose(mascot: Mascot, mood: Mood, time: f32) -> Pose {
    let mut pose = resting_pose(mood);
    let swing = |speed: f32| swing(mood, time, speed, 0.0);
    match mood {
        Mood::Working => {
            let bite = (time * BITES_PER_SECOND).rem_euclid(1.0);
            if bite < 0.18 {
                pose.squash += 0.075 * (bite / 0.18 * PI).sin();
            }
            pose.squash += 0.02 * swing(4.0);
        }
        Mood::Asking => {
            let later = (time + 0.4).rem_euclid(TILT_SIDE * 2.0);
            pose.tilt = if later < TILT_SIDE { 0.13 } else { -0.12 };
            let hop = later.rem_euclid(TILT_SIDE);
            if hop < 0.34 {
                pose.lift = 11.0 * (hop / 0.34 * PI).sin();
                pose.squash -= 0.05;
            }
        }
        Mood::WantsPermission => {
            let shake = time.rem_euclid(SHAKE_EVERY);
            if shake < 0.5 {
                pose.tilt = (shake * 42.0).sin() * 0.07 * (1.0 - shake * 2.0);
            }
        }
        Mood::Finished => jump(&mut pose, time.rem_euclid(JUMP_EVERY), highest_jump(mascot)),
        Mood::Resting => pose.squash += 0.03 * swing(1.5),
        Mood::OutOfLimit => pose.squash += 0.018 * swing(1.1),
    }
    pose
}

struct Springs {
    squash: Spring,
    melt: Spring,
    perk: Spring,
    energy: Spring,
    heat: Spring,
    tilt: Spring,
    fade: Spring,
    eating: Spring,
    lag: Spring,
    lift: Spring,
}

impl Springs {
    fn new(mood: Mood) -> Self {
        let pose = resting_pose(mood);
        Self {
            squash: Spring::at(pose.squash),
            melt: Spring::at(pose.melt),
            perk: Spring::at(pose.perk),
            energy: Spring::at(pose.energy),
            heat: Spring::at(pose.heat),
            tilt: Spring::at(pose.tilt),
            fade: Spring::at(pose.fade),
            eating: Spring::at(pose.eating),
            lag: Spring::default(),
            lift: Spring::default(),
        }
    }

    fn follow(&mut self, mascot: Mascot, mood: Mood, time: f32, step: f32) {
        let pose = wanted_pose(mascot, mood, time);
        let floating = if mascot == Mascot::Ghost {
            (1.0 - self.melt.value) * (9.0 + 4.0 * swing(mood, time, 1.8, 0.0))
        } else {
            0.0
        };
        self.melt.follow(pose.melt, 1.7, 0.75, step);
        self.perk.follow(pose.perk, 2.8, 0.45, step);
        self.energy.follow(pose.energy, 1.6, 1.0, step);
        self.heat.follow(pose.heat, 1.5, 0.6, step);
        self.fade.follow(pose.fade, 1.5, 1.0, step);
        self.eating.follow(pose.eating, 1.6, 1.0, step);
        self.squash.follow(pose.squash, 4.6, 0.36, step);
        self.tilt.follow(pose.tilt, 2.7, 0.46, step);
        self.lift.follow(pose.lift + floating, 9.0, 0.9, step);
        let behind = -self.tilt.velocity * 0.55 - self.lift.velocity * 0.0016;
        self.lag.follow(behind.clamp(-1.0, 1.0), 2.6, 0.24, step);
    }

    fn moment(&self, mood: Mood, time: f32) -> Moment {
        Moment {
            mood,
            time,
            squash: self.squash.value,
            melt: self.melt.value.clamp(0.0, 1.0),
            perk: self.perk.value.clamp(-1.0, 1.0),
            energy: self.energy.value,
            heat: self.heat.value.clamp(0.0, 1.35),
            tilt: self.tilt.value,
            fade: self.fade.value.clamp(0.0, 1.0),
            eating: self.eating.value.clamp(0.0, 1.0),
            lag: self.lag.value.clamp(-1.0, 1.0),
            lift: self.lift.value.max(0.0),
            bubble: if matches!(mood, Mood::Working | Mood::Resting) {
                0.0
            } else {
                1.0
            },
            face: face(mood, time),
        }
    }
}

pub(super) const fn resting_gaze(mood: Mood) -> Point {
    match mood {
        Mood::Working => at(0.75, 0.1),
        Mood::Asking => at(0.35, -0.25),
        _ => at(0.0, 0.0),
    }
}

fn face(mood: Mood, time: f32) -> Face {
    let since_blink = time - loop_seconds(mood) * BLINKS_AT;
    let open = if (0.0..BLINK).contains(&since_blink) {
        ((since_blink - BLINK / 2.0).abs() / (BLINK / 2.0)).max(0.05)
    } else {
        1.0
    };
    let (eyes, mouth, wide) = match mood {
        Mood::Working => (Eyes::Open, Mouth::Eating, 1.0),
        Mood::Asking => (Eyes::Open, Mouth::Surprised, 1.1),
        Mood::WantsPermission => (Eyes::Open, Mouth::Flat, 1.16),
        Mood::Finished => (Eyes::Happy, Mouth::Joyful, 1.0),
        Mood::Resting => (Eyes::Shut, Mouth::Smile, 1.0),
        Mood::OutOfLimit => (Eyes::Tired, Mouth::Wavy, 1.0),
    };
    let bite = ((time * BITES_PER_SECOND + 0.12) * TAU)
        .sin()
        .clamp(0.0, 1.0);
    Face {
        eyes,
        mouth,
        open: if matches!(eyes, Eyes::Happy | Eyes::Shut) {
            1.0
        } else {
            open
        },
        wide,
        bite,
        gaze: resting_gaze(mood),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a loop has a few dozen frames"
)]
pub(super) fn frames_of(mood: Mood) -> usize {
    (loop_seconds(mood) * FRAMES_PER_SECOND).round() as usize
}

/// One for each frame. The last one leads to the first.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a loop has a few dozen frames with a few steps each"
)]
pub(super) fn moments(mascot: Mascot, mood: Mood) -> Vec<Moment> {
    let frames = frames_of(mood);
    let frame = loop_seconds(mood) / frames as f32;
    let steps = (frame / LONGEST_STEP).ceil() as usize;
    let step = frame / steps as f32;
    let mut springs = Springs::new(mood);
    let mut last_loop = Vec::with_capacity(frames);
    for turn in 0..=LOOPS_TO_SETTLE {
        for index in 0..frames {
            let start = index as f32 * frame;
            if turn == LOOPS_TO_SETTLE {
                last_loop.push(springs.moment(mood, start));
            }
            for part in 0..steps {
                springs.follow(mascot, mood, start + part as f32 * step, step);
            }
        }
    }
    last_loop
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a loop has a few dozen frames"
)]
pub(super) fn still_frame(mood: Mood) -> usize {
    (still_moment(mood) * FRAMES_PER_SECOND).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_ends_where_it_starts() {
        for mascot in Mascot::ALL {
            for mood in Mood::ALL {
                let moments = moments(mascot, mood);
                assert_eq!(moments.len(), frames_of(mood));
                assert!(still_frame(mood) < moments.len());
                let lifts: Vec<f32> = moments.iter().map(|moment| moment.lift).collect();
                let steps = lifts.windows(2).map(|pair| (pair[1] - pair[0]).abs());
                let widest = steps.fold(0.5, f32::max);
                let seam = (lifts[0] - lifts[lifts.len() - 1]).abs();
                assert!(seam <= widest, "{mascot:?} {mood:?}: {seam} over {widest}");
            }
        }
    }

    #[test]
    fn a_swing_fits_in_its_loop() {
        for mood in Mood::ALL {
            let end = loop_seconds(mood);
            for speed in [0.9, 1.1, 2.6, 7.0] {
                let gap = swing(mood, 0.0, speed, 1.0) - swing(mood, end, speed, 1.0);
                assert!(gap.abs() < 0.001, "{mood:?} at {speed}");
            }
        }
    }
}
