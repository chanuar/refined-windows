use std::time::Duration;

use crate::layout::{Dpi, Rect};

pub const MAX_CARDS: usize = 3;
const EDGE_MARGIN: u32 = 12;
const CARD_GAP: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    id: CardId,
    left: Duration,
}

#[derive(Debug, Default)]
pub struct CardStack {
    shown: Vec<Shown>,
    hovered: Option<CardId>,
}

impl CardStack {
    pub fn add(&mut self, id: CardId, lasting: Duration) -> Option<CardId> {
        let pushed_out = (self.shown.len() >= MAX_CARDS).then(|| self.shown.remove(0).id);
        if pushed_out.is_some() && pushed_out == self.hovered {
            self.hovered = None;
        }
        self.shown.push(Shown { id, left: lasting });
        pushed_out
    }

    pub fn remove(&mut self, id: CardId) {
        self.shown.retain(|card| card.id != id);
        self.pointer_left(id);
    }

    pub fn pointer_entered(&mut self, id: CardId) {
        if self.shown.iter().any(|card| card.id == id) {
            self.hovered = Some(id);
        }
    }

    pub fn pointer_left(&mut self, id: CardId) {
        if self.hovered == Some(id) {
            self.hovered = None;
        }
    }

    pub fn advance(&mut self, elapsed: Duration) -> Vec<CardId> {
        if self.hovered.is_some() {
            return Vec::new();
        }
        for card in &mut self.shown {
            card.left = card.left.saturating_sub(elapsed);
        }
        let ended = |card: &Shown| card.left.is_zero();
        let expired = self
            .shown
            .iter()
            .filter(|card| ended(card))
            .map(|card| card.id)
            .collect();
        self.shown.retain(|card| !ended(card));
        expired
    }

    pub fn next_end(&self) -> Option<Duration> {
        if self.hovered.is_some() {
            return None;
        }
        self.shown.iter().map(|card| card.left).min()
    }
}

pub fn stacked_above_band(band: Rect, dpi: Dpi, sizes: &[(u32, u32)]) -> Vec<Rect> {
    let margin = dpi.to_pixels(EDGE_MARGIN);
    let gap = dpi.to_pixels(CARD_GAP);
    let right = band.right - margin;
    let mut bottom = band.top - margin;
    let mut placed: Vec<Rect> = sizes
        .iter()
        .rev()
        .map(|&(width, height)| {
            let rect = Rect {
                left: right - dpi.to_pixels(width),
                top: bottom - dpi.to_pixels(height),
                right,
                bottom,
            };
            bottom = rect.top - gap;
            rect
        })
        .collect();
    placed.reverse();
    placed
}

pub fn stack_height(sizes: &[(u32, u32)]) -> u32 {
    let cards: u32 = sizes.iter().map(|&(_, height)| height + CARD_GAP).sum();
    cards + EDGE_MARGIN * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    const LASTING: Duration = Duration::from_secs(8);

    fn stack_of(ids: &[u64]) -> CardStack {
        let mut stack = CardStack::default();
        for &id in ids {
            assert_eq!(stack.add(CardId(id), LASTING), None);
        }
        stack
    }

    #[test]
    fn a_card_ends_when_its_time_is_over_and_only_once() {
        let mut stack = stack_of(&[1]);
        assert_eq!(stack.advance(Duration::from_secs(7)), Vec::<CardId>::new());
        assert_eq!(stack.next_end(), Some(Duration::from_secs(1)));
        assert_eq!(stack.advance(Duration::from_secs(1)), vec![CardId(1)]);
        assert_eq!(stack.advance(LASTING), Vec::<CardId>::new());
        assert_eq!(stack.next_end(), None);
    }

    #[test]
    fn no_card_ends_while_the_pointer_is_on_one() {
        let mut stack = stack_of(&[1, 2]);
        stack.pointer_entered(CardId(2));
        assert_eq!(stack.next_end(), None);
        assert_eq!(stack.advance(LASTING * 5), Vec::<CardId>::new());
        stack.pointer_left(CardId(2));
        assert_eq!(stack.next_end(), Some(LASTING));
        assert_eq!(stack.advance(LASTING), vec![CardId(1), CardId(2)]);
    }

    #[test]
    fn leaving_one_card_for_another_keeps_the_second_hover() {
        let mut stack = stack_of(&[1, 2]);
        stack.pointer_entered(CardId(1));
        stack.pointer_entered(CardId(2));
        stack.pointer_left(CardId(1));
        assert_eq!(stack.advance(LASTING), Vec::<CardId>::new());
    }

    #[test]
    fn a_closed_card_under_the_pointer_lets_time_run_again() {
        let mut stack = stack_of(&[1, 2]);
        stack.pointer_entered(CardId(1));
        stack.remove(CardId(1));
        assert_eq!(stack.advance(LASTING), vec![CardId(2)]);
    }

    #[test]
    fn the_oldest_card_gives_way_to_a_fourth() {
        let mut stack = stack_of(&[1, 2, 3]);
        stack.pointer_entered(CardId(1));
        assert_eq!(stack.add(CardId(4), LASTING), Some(CardId(1)));
        assert_eq!(
            stack.advance(LASTING),
            vec![CardId(2), CardId(3), CardId(4)]
        );
    }

    #[test]
    fn a_pointer_on_a_card_that_is_gone_does_not_stop_the_time() {
        let mut stack = stack_of(&[1]);
        stack.pointer_entered(CardId(9));
        assert_eq!(stack.next_end(), Some(LASTING));
    }

    #[test]
    fn a_stack_shrunk_to_its_height_stays_on_the_screen() {
        let band = Rect {
            left: 0,
            top: 1008,
            right: 1920,
            bottom: 1080,
        };
        let sizes = [(340, 103); MAX_CARDS];
        let large = Dpi::new(144).enlarged(225);
        assert!(stacked_above_band(band, large, &sizes)[0].top < 0);
        let fitting = large.shrunk_to_fit(stack_height(&sizes), band.top);
        assert!(stacked_above_band(band, fitting, &sizes)[0].top >= 0);
    }

    #[test]
    fn the_newest_card_sits_next_to_the_band_and_none_overlap() {
        let band = Rect {
            left: -1920,
            top: 1032,
            right: 0,
            bottom: 1080,
        };
        for dpi in [96, 120, 144, 192] {
            let placed =
                stacked_above_band(band, Dpi::new(dpi), &[(340, 100), (340, 80), (340, 120)]);
            assert_eq!(placed.len(), 3);
            assert!(placed.iter().all(|rect| rect.right < band.right));
            assert!(placed[2].bottom < band.top);
            assert!(placed[0].bottom < placed[1].top && placed[1].bottom < placed[2].top);
        }
        assert_eq!(
            stacked_above_band(band, Dpi::STANDARD, &[]),
            Vec::<Rect>::new()
        );
    }
}
