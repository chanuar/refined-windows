use std::time::Duration;

/// Moves to its target without passing it, and can be sent somewhere else at any moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    response: Duration,
    at_rest: f32,
}

impl Spring {
    /// It has arrived once it is `at_rest` or less from its target.
    pub const fn at(value: f32, response: Duration, at_rest: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            response,
            at_rest,
        }
    }

    pub const fn value(self) -> f32 {
        self.value
    }

    pub const fn target(self) -> f32 {
        self.target
    }

    pub const fn aim(&mut self, target: f32) {
        self.target = target;
    }

    pub const fn respond_in(&mut self, response: Duration) {
        self.response = response;
    }

    pub const fn jump(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
        self.target = value;
    }

    /// `false` once it has arrived.
    pub fn step(&mut self, elapsed: Duration) -> bool {
        let seconds = elapsed.as_secs_f32();
        let frequency = std::f32::consts::TAU / self.response.as_secs_f32();
        let distance = self.value - self.target;
        let pull = self.velocity + frequency * distance;
        let decay = (-frequency * seconds).exp();
        self.value = self.target + (distance + pull * seconds) * decay;
        self.velocity = (self.velocity - frequency * pull * seconds) * decay;
        let left = (self.value - self.target).abs();
        if left > self.at_rest || self.velocity.abs() / frequency > self.at_rest {
            return true;
        }
        self.jump(self.target);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: Duration = Duration::from_millis(300);
    const FRAME: Duration = Duration::from_micros(6_944);

    fn close(first: f32, second: f32) -> bool {
        (first - second).abs() < 0.01
    }

    #[test]
    fn it_arrives_without_passing_the_target() {
        let mut spring = Spring::at(0.0, RESPONSE, 0.1);
        spring.aim(500.0);
        let mut last = 0.0;
        let mut frames = 0;
        while spring.step(FRAME) {
            assert!(spring.value() >= last && spring.value() <= 500.0);
            last = spring.value();
            frames += 1;
            assert!(frames < 200);
        }
        assert!(close(spring.value(), 500.0));
        assert!(!spring.step(FRAME));
    }

    #[test]
    fn turning_back_halfway_keeps_the_speed_instead_of_jumping() {
        let mut spring = Spring::at(0.0, RESPONSE, 0.1);
        spring.aim(500.0);
        for _ in 0..10 {
            spring.step(FRAME);
        }
        let before = spring.value();
        spring.step(FRAME);
        let speed = spring.value() - before;
        let turned_at = spring.value();
        spring.aim(0.0);
        spring.step(FRAME);
        assert!(spring.value() > turned_at);
        assert!(spring.value() - turned_at < speed);
        while spring.step(FRAME) {}
        assert!(close(spring.value(), 0.0));
    }

    #[test]
    fn slow_and_fast_frames_follow_the_same_path() {
        let mut smooth = Spring::at(0.0, RESPONSE, 0.1);
        let mut slow = smooth;
        smooth.aim(100.0);
        slow.aim(100.0);
        for _ in 0..8 {
            smooth.step(FRAME);
        }
        slow.step(FRAME * 8);
        assert!(close(smooth.value(), slow.value()));
    }
}
