use crate::scene::{Area, Color, Point};

/// What one notch of the wheel moves a list.
const NOTCH_DIPS: f32 = 84.0;
const WHEEL_NOTCH: f32 = 120.0;
const BAR_WIDTH: f32 = 3.0;
const HELD_BAR_WIDTH: f32 = 6.0;
const BAR_EDGE: f32 = 3.0;
/// The bar is thin, but it is taken anywhere on this strip.
const STRIP_WIDTH: f32 = 12.0;
const SHORTEST_THUMB: f32 = 32.0;

const EASE_FIRST: (f32, f32) = (0.22, 0.9);
const EASE_SECOND: (f32, f32) = (0.3, 1.0);
const EASE_STEPS: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListName {
    Start,
    Notifications,
    Clipboard,
    ClipboardPreview,
    ClaudeSessions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollMove {
    By(i32),
    To(i32),
}

/// A list that does not fit in the place it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollList {
    pub name: ListName,
    pub view: Area,
    pub scrolled: f32,
    pub height: f32,
    pub bar: Color,
}

impl ScrollList {
    pub fn place(&self) -> i32 {
        whole(self.scrolled)
    }

    fn farthest(&self) -> f32 {
        (self.height - self.view.height).max(0.0)
    }

    pub fn thumb(&self, held: bool) -> Area {
        let length = (self.view.height * self.view.height / self.height)
            .max(SHORTEST_THUMB)
            .min(self.view.height);
        let share = if self.farthest() > 0.0 {
            self.scrolled / self.farthest()
        } else {
            0.0
        };
        let width = if held { HELD_BAR_WIDTH } else { BAR_WIDTH };
        Area::new(
            self.view.left + self.view.width - BAR_EDGE - width,
            self.view.top + share * (self.view.height - length),
            width,
            length,
        )
    }

    pub fn is_on_bar(&self, point: Point) -> bool {
        self.view.contains(point) && point.x >= self.view.left + self.view.width - STRIP_WIDTH
    }

    /// How far below the top of the thumb it is held. Away from the thumb, its middle comes.
    pub fn grip(&self, y: f32) -> f32 {
        let thumb = self.thumb(true);
        let grip = y - thumb.top;
        if (0.0..=thumb.height).contains(&grip) {
            grip
        } else {
            thumb.height / 2.0
        }
    }

    pub fn dragged_to(&self, y: f32, grip: f32) -> ScrollMove {
        let way = self.view.height - self.thumb(true).height;
        let share = if way > 0.0 {
            ((y - grip - self.view.top) / way).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ScrollMove::To(whole(share * self.farthest()))
    }

    pub fn turned(delta: i32) -> ScrollMove {
        let turn = f32::from(i16::try_from(delta).unwrap_or_default());
        let distance = whole(-turn * NOTCH_DIPS / WHEEL_NOTCH);
        ScrollMove::By(if distance == 0 {
            -delta.signum()
        } else {
            distance
        })
    }

    /// Whether only the place of the list changed between the two.
    pub fn moves_to(&self, next: &Self) -> bool {
        (self.scrolled - next.scrolled).abs() > f32::EPSILON
            && Self {
                scrolled: next.scrolled,
                ..*self
            } == *next
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a list is a few thousand units tall at most"
)]
fn whole(distance: f32) -> i32 {
    distance.round() as i32
}

/// A list on its way to where it was sent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub from: f32,
    pub to: f32,
}

impl Glide {
    /// `share` is the part of the time that has gone by.
    pub fn at(self, share: f32) -> f32 {
        (self.to - self.from).mul_add(eased(share), self.from)
    }
}

pub const fn easing() -> [(f32, f32); 2] {
    [EASE_FIRST, EASE_SECOND]
}

fn eased(share: f32) -> f32 {
    if share >= 1.0 {
        return 1.0;
    }
    let curve = |t: f32, first: f32, second: f32| {
        let rest = 1.0 - t;
        3.0 * rest * rest * t * first + 3.0 * rest * t * t * second + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..EASE_STEPS {
        let middle = f32::midpoint(low, high);
        if curve(middle, EASE_FIRST.0, EASE_SECOND.0) < share {
            low = middle;
        } else {
            high = middle;
        }
    }
    curve(f32::midpoint(low, high), EASE_FIRST.1, EASE_SECOND.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(scrolled: f32) -> ScrollList {
        ScrollList {
            name: ListName::Start,
            view: Area::new(0.0, 100.0, 300.0, 400.0),
            scrolled,
            height: 2_000.0,
            bar: Color::white(70),
        }
    }

    #[test]
    fn the_thumb_goes_from_end_to_end_with_the_list() {
        assert!((list(0.0).thumb(false).top - 100.0).abs() < 0.01);
        let last = list(1_600.0).thumb(false);
        assert!((last.top + last.height - 500.0).abs() < 0.01);
        assert!((last.height - 80.0).abs() < 0.01);
        assert!(list(0.0).thumb(true).width > last.width);
    }

    #[test]
    fn a_very_long_list_keeps_a_thumb_that_can_be_taken() {
        let long = ScrollList {
            height: 90_000.0,
            ..list(89_600.0)
        };
        let thumb = long.thumb(false);
        assert!((thumb.height - SHORTEST_THUMB).abs() < f32::EPSILON);
        assert!((thumb.top + thumb.height - 500.0).abs() < 0.01);
    }

    #[test]
    fn dragging_the_thumb_takes_the_list_along_and_stops_at_the_ends() {
        let list = list(0.0);
        let grip = list.grip(110.0);
        assert!((grip - 10.0).abs() < 0.01);
        assert_eq!(list.dragged_to(110.0, grip), ScrollMove::To(0));
        assert_eq!(list.dragged_to(270.0, grip), ScrollMove::To(800));
        assert_eq!(list.dragged_to(5_000.0, grip), ScrollMove::To(1_600));
        assert_eq!(list.dragged_to(-50.0, grip), ScrollMove::To(0));
    }

    #[test]
    fn a_press_away_from_the_thumb_brings_its_middle() {
        assert!((list(0.0).grip(400.0) - 40.0).abs() < 0.01);
    }

    #[test]
    fn the_bar_is_taken_near_the_edge_and_only_inside_the_list() {
        let list = list(0.0);
        assert!(list.is_on_bar(Point { x: 290.0, y: 300.0 }));
        assert!(!list.is_on_bar(Point { x: 280.0, y: 300.0 }));
        assert!(!list.is_on_bar(Point { x: 290.0, y: 80.0 }));
    }

    #[test]
    fn the_wheel_moves_down_when_turned_towards_the_user_even_a_little() {
        assert_eq!(ScrollList::turned(-120), ScrollMove::By(84));
        assert_eq!(ScrollList::turned(240), ScrollMove::By(-168));
        assert_eq!(ScrollList::turned(-1), ScrollMove::By(1));
        assert_eq!(ScrollList::turned(0), ScrollMove::By(0));
    }

    #[test]
    fn only_a_list_with_the_same_content_moves() {
        assert!(list(0.0).moves_to(&list(84.0)));
        assert!(!list(0.0).moves_to(&list(0.0)));
        let grown = ScrollList {
            height: 2_042.0,
            ..list(84.0)
        };
        assert!(!list(0.0).moves_to(&grown));
    }

    #[test]
    fn a_glide_starts_fast_and_ends_where_it_was_sent() {
        let glide = Glide {
            from: 100.0,
            to: 200.0,
        };
        assert!((glide.at(0.0) - 100.0).abs() < 0.5);
        assert!((glide.at(1.0) - 200.0).abs() < f32::EPSILON);
        assert!(glide.at(0.25) > 150.0);
        assert!(glide.at(0.5) > glide.at(0.25));
    }
}
