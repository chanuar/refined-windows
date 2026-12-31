mod animals;
mod canvas;
mod coats;
mod extras;
mod face;
mod flame;
mod ghost;
mod motion;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use refined_windows_core::claude::{Mascot, Mood};
use refined_windows_core::figure::{Drawing, Gaze, Placement, Reel};
use refined_windows_core::scene::{Area, Color, Point};

use animals::{Animal, Species, level_of};
use canvas::{Canvas, at};
use coats::{CATS, Coat, FOXES};
use flame::FLAMES;
use ghost::GHOSTS;
use motion::{Moment, moments, resting_gaze, still_frame};

/// What a mascot and what flies around it take, with its feet at the origin.
const VIEW: Area = Area::new(-100.0, -150.0, 208.0, 164.0);
/// Narrower ones are drawn with larger eyes and without the smallest details.
const LARGE_FROM: f32 = 80.0;

/// How high a mascot of that width is.
pub(crate) fn height_for(width: f32) -> f32 {
    width * VIEW.height / VIEW.width
}

/// A session of Claude as one of the mascots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Figure {
    pub(crate) mascot: Mascot,
    pub(crate) look: usize,
    pub(crate) mood: Mood,
    pub(crate) moves: bool,
}

impl Figure {
    /// `seed` keeps several of them from moving as one.
    pub(crate) fn reel(self, left: f32, top: f32, width: f32, seed: usize) -> Reel {
        let scale = width / VIEW.width;
        let is_large = width >= LARGE_FROM;
        let moments = moments(self.mascot, self.mood);
        let still = still_frame(self.mood);
        let gaze = moments
            .get(still)
            .and_then(|moment| self.gaze(moment, is_large, scale));
        let frames = if self.moves { moments.len() } else { 1 };
        Reel {
            area: Area::new(left, top, width, height_for(width)),
            id: self.id(width),
            frames,
            first: seed * 7 % frames,
            gaze,
            view: None,
            draw: Arc::new(move |frame| {
                let frame = if self.moves { frame } else { still };
                moments
                    .get(frame)
                    .map_or_default(|moment| self.draw(moment, scale, is_large))
            }),
        }
    }

    fn id(self, width: f32) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self, width.to_bits()).hash(&mut hasher);
        hasher.finish()
    }

    fn gaze(self, moment: &Moment, is_large: bool, scale: f32) -> Option<Gaze> {
        if matches!(self.mood, Mood::Finished | Mood::Resting | Mood::OutOfLimit) {
            return None;
        }
        let (radius, height) = match self.painted() {
            Painted::Flame(_) => (flame::EYE_RADIUS, flame::eye_height(moment)),
            Painted::Ghost(_) => (ghost::eye_radius(is_large), ghost::eye_height(moment)),
            Painted::Animal(animal) => (
                animal.eye_radius(is_large),
                level_of(animal.species, moment, animal.eye_line()),
            ),
        };
        let reach = radius * scale;
        Some(Gaze {
            eyes: at(-VIEW.left * scale, (height - VIEW.top) * scale),
            rest: resting_gaze(self.mood),
            reach: Point {
                x: face::REACH.x * reach,
                y: face::REACH.y * reach,
            },
        })
    }

    fn painted(self) -> Painted {
        let animal = |species, coats: &'static [Coat]| {
            Painted::Animal(Animal {
                species,
                coat: one_of(coats, self.look),
            })
        };
        match self.mascot {
            Mascot::Flame => Painted::Flame(one_of(&FLAMES, self.look)),
            Mascot::Ghost => Painted::Ghost(one_of(&GHOSTS, self.look)),
            Mascot::Cat => animal(Species::Cat, &CATS),
            Mascot::Fox => animal(Species::Fox, &FOXES),
        }
    }

    fn draw(self, moment: &Moment, scale: f32, is_large: bool) -> Drawing {
        let placement = Placement::STILL
            .scaled(scale, scale)
            .moved(-VIEW.left, -VIEW.top);
        let mut canvas = Canvas::new(placement);
        extras::shadow(&mut canvas, moment);
        canvas.apart(|canvas| {
            canvas.shift(0.0, -moment.lift);
            canvas.turn(moment.tilt);
            canvas.scale(moment.squash, 1.0 / moment.squash);
            match self.painted() {
                Painted::Flame(flame) => flame.draw(canvas, moment, is_large),
                Painted::Ghost(ghost) => ghost.draw(canvas, moment, is_large),
                Painted::Animal(animal) => animal.draw(canvas, moment, is_large),
            }
        });
        let mouth = mouth_of(self.mascot);
        match self.mood {
            Mood::Working => extras::crumbs(&mut canvas, moment, mouth, is_large),
            Mood::Resting => extras::sleep(&mut canvas, moment, mouth, is_large),
            Mood::Finished => extras::confetti(&mut canvas, moment),
            Mood::OutOfLimit if self.mascot != Mascot::Flame => {
                extras::sweat(&mut canvas, moment);
            }
            _ => {}
        }
        extras::bubble(&mut canvas, moment, is_large);
        canvas.finish()
    }
}

enum Painted {
    Flame(&'static flame::Flame),
    Ghost(&'static ghost::Ghost),
    Animal(Animal<'static>),
}

fn one_of<T>(looks: &'static [T], look: usize) -> &'static T {
    &looks[look % looks.len()]
}

const fn mouth_of(mascot: Mascot) -> Point {
    match mascot {
        Mascot::Flame => at(0.0, -22.0),
        Mascot::Cat => at(0.0, -26.0),
        Mascot::Fox => at(0.0, -24.0),
        Mascot::Ghost => at(1.0, -48.0),
    }
}

/// The color that stands for a look.
pub(crate) fn color_of(mascot: Mascot, look: usize) -> Color {
    match mascot {
        Mascot::Flame => one_of(&FLAMES, look).color(),
        Mascot::Ghost => one_of(&GHOSTS, look).color(),
        Mascot::Cat => one_of(&CATS, look).base,
        Mascot::Fox => one_of(&FOXES, look).base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figure(mascot: Mascot, look: usize, mood: Mood) -> Figure {
        Figure {
            mascot,
            look,
            mood,
            moves: true,
        }
    }

    #[test]
    fn every_mascot_has_the_looks_it_promises() {
        assert_eq!(FLAMES.len(), Mascot::Flame.looks());
        assert_eq!(CATS.len(), Mascot::Cat.looks());
        assert_eq!(FOXES.len(), Mascot::Fox.looks());
        assert_eq!(GHOSTS.len(), Mascot::Ghost.looks());
    }

    #[test]
    fn every_frame_draws_a_body_and_eyes() {
        for mascot in Mascot::ALL {
            for mood in Mood::ALL {
                for width in [48.0, 118.0] {
                    let reel = figure(mascot, 0, mood).reel(0.0, 0.0, width, 0);
                    for frame in 0..reel.frames {
                        let drawing = (reel.draw)(frame);
                        assert!(drawing.body.len() > 5, "{mascot:?} {mood:?} {frame}");
                        assert!(drawing.eyes.len() >= 2, "{mascot:?} {mood:?} {frame}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_same_drawing_shares_its_frames() {
        let cat = figure(Mascot::Cat, 1, Mood::Working);
        let id = |figure: Figure, width| figure.reel(0.0, 0.0, width, 0).id;
        assert_eq!(id(cat, 48.0), id(cat, 48.0));
        assert_ne!(id(cat, 48.0), id(cat, 118.0));
        assert_ne!(
            id(cat, 48.0),
            id(figure(Mascot::Cat, 2, Mood::Working), 48.0)
        );
        let still = Figure {
            moves: false,
            ..cat
        };
        assert_ne!(id(cat, 48.0), id(still, 48.0));
        assert_eq!(still.reel(0.0, 0.0, 48.0, 5).frames, 1);
    }
}
