use std::time::{Duration, Instant};

const FADE_IN: Duration = Duration::from_millis(140);
const FADE_OUT: Duration = Duration::from_millis(110);

#[derive(Clone, Copy)]
pub(crate) struct Fade {
    started: Instant,
    leaving: bool,
    from: f32,
}

impl Fade {
    pub(crate) fn entering() -> Self {
        Self {
            started: Instant::now(),
            leaving: false,
            from: 0.0,
        }
    }

    pub(crate) fn leaving() -> Self {
        Self {
            started: Instant::now(),
            leaving: true,
            from: 1.0,
        }
    }

    pub(crate) const fn starting_at(mut self, opacity: f32) -> Self {
        self.from = opacity;
        self
    }

    pub(crate) const fn leaves(self) -> bool {
        self.leaving
    }

    pub(crate) fn opacity_now(self) -> (f32, bool) {
        self.opacity_after(self.started.elapsed())
    }

    fn opacity_after(self, elapsed: Duration) -> (f32, bool) {
        let duration = if self.leaving { FADE_OUT } else { FADE_IN };
        let progress = (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.0);
        let opacity = if self.leaving {
            self.from * (1.0 - progress)
        } else {
            1.0 - (1.0 - self.from) * (1.0 - progress).powi(3)
        };
        (opacity, elapsed >= duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_starts_and_ends_at_its_limits() {
        assert_eq!(Fade::entering().opacity_after(Duration::ZERO), (0.0, false));
        assert_eq!(Fade::entering().opacity_after(FADE_IN), (1.0, true));
        assert_eq!(Fade::leaving().opacity_after(Duration::ZERO), (1.0, false));
        assert_eq!(Fade::leaving().opacity_after(FADE_OUT * 2), (0.0, true));
    }

    #[test]
    fn a_fade_that_turns_back_continues_from_where_it_was() {
        let entering = Fade::entering().starting_at(0.5);
        assert_eq!(entering.opacity_after(Duration::ZERO), (0.5, false));
        assert_eq!(entering.opacity_after(FADE_IN), (1.0, true));
        let leaving = Fade::leaving().starting_at(0.5);
        assert_eq!(leaving.opacity_after(Duration::ZERO), (0.5, false));
        assert_eq!(leaving.opacity_after(FADE_OUT), (0.0, true));
    }
}
