use crate::scene::Area;

pub const SMALL_STEP: i8 = 2;
pub const LARGE_STEP: i8 = 10;
const FULL: u8 = 100;
const WHEEL_NOTCH: i32 = 120;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Level {
    MainVolume,
    AppVolume(String),
    Brightness(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    pub level: Level,
    /// Where the middle of the knob travels.
    pub track: Area,
    pub percent: u8,
}

impl Slider {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the fraction is clamped to 0..=1 before scaling to a percent"
    )]
    pub fn percent_at(&self, x: f32) -> u8 {
        if self.track.width <= 0.0 {
            return self.percent;
        }
        let fraction = ((x - self.track.left) / self.track.width).clamp(0.0, 1.0);
        (fraction * f32::from(FULL)).round() as u8
    }
}

pub fn stepped(percent: u8, step: i8) -> u8 {
    percent.saturating_add_signed(step).min(FULL)
}

/// Adds up the small turns that precise wheels and touchpads send until they make a notch.
#[derive(Debug, Default)]
pub struct WheelTurns {
    pending: i32,
}

impl WheelTurns {
    pub fn turn(&mut self, delta: i32) -> i32 {
        if delta.signum() != self.pending.signum() {
            self.pending = 0;
        }
        self.pending += delta;
        let notches = self.pending / WHEEL_NOTCH;
        self.pending %= WHEEL_NOTCH;
        notches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_on_the_track_is_a_percent_and_outside_it_stops_at_the_ends() {
        let slider = Slider {
            level: Level::MainVolume,
            track: Area::new(20.0, 0.0, 200.0, 6.0),
            percent: 10,
        };
        assert_eq!(slider.percent_at(20.0), 0);
        assert_eq!(slider.percent_at(120.0), 50);
        assert_eq!(slider.percent_at(219.9), 100);
        assert_eq!(slider.percent_at(-400.0), 0);
        assert_eq!(slider.percent_at(900.0), 100);
    }

    #[test]
    fn steps_stop_at_silence_and_at_full_volume() {
        assert_eq!(stepped(42, SMALL_STEP), 44);
        assert_eq!(stepped(1, -SMALL_STEP), 0);
        assert_eq!(stepped(95, LARGE_STEP), 100);
        assert_eq!(stepped(255, LARGE_STEP), 100);
    }

    #[test]
    fn small_turns_add_up_to_a_notch_and_a_change_of_direction_starts_again() {
        let mut wheel = WheelTurns::default();
        assert_eq!(wheel.turn(120), 1);
        assert_eq!(wheel.turn(-240), -2);
        assert_eq!(wheel.turn(50), 0);
        assert_eq!(wheel.turn(80), 1);
        assert_eq!(wheel.turn(-60), 0);
        assert_eq!(wheel.turn(-60), -1);
    }
}
