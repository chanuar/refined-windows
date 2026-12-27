use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows::core::Result;

use refined_windows_core::cards::{CardId, CardStack, stack_height, stacked_above_band};
use refined_windows_core::layout::{Dpi, Rect, popup_dpi};
use refined_windows_core::scene::Action;

use crate::accessibility::Kind;
use crate::appearance::Look;
use crate::fade::Fade;
use crate::glass::{Glass, PillShape};
use crate::panel_visual::animations_enabled;
use crate::pill_window::PillWindow;
use crate::presenter::PillView;
use crate::shell::dips_to_whole;
use crate::win32::room_above;

const LASTING: Duration = Duration::from_secs(8);
const FRAME: Duration = Duration::from_millis(15);

struct Card {
    id: CardId,
    window: PillWindow,
    size: (u32, u32),
    fade: Option<Fade>,
}

impl Card {
    fn is_leaving(&self) -> bool {
        self.fade.is_some_and(Fade::leaves)
    }

    fn step(&mut self) -> bool {
        let Some(fade) = self.fade else {
            return true;
        };
        let (opacity, finished) = fade.opacity_now();
        self.window.set_opacity(opacity);
        if finished {
            self.fade = None;
        }
        !(finished && fade.leaves())
    }
}

pub(crate) enum CardClick {
    NotOnACard,
    Nothing,
    Action(Action),
}

#[derive(Default)]
pub(crate) struct CardWindows {
    cards: Vec<Card>,
    stack: CardStack,
    last_id: u64,
    counted_until: Option<Instant>,
}

impl CardWindows {
    pub(crate) fn add(
        &mut self,
        instance: HINSTANCE,
        owner: HWND,
        glass: &Glass,
        look: Look,
        view: &PillView,
        animate: bool,
    ) -> Result<()> {
        let mut window = PillWindow::create(instance, owner, glass, Kind::Group)?;
        window.set_shape(PillShape::Card)?;
        window.apply_look(glass, look)?;
        window.set_view(Some(view));
        if animate {
            window.set_opacity(0.0);
        }
        self.count_time();
        self.last_id += 1;
        let id = CardId(self.last_id);
        if let Some(pushed_out) = self.stack.add(id, LASTING) {
            self.leave(pushed_out, animate);
        }
        self.cards.push(Card {
            id,
            window,
            size: (
                dips_to_whole(view.scene.size.width),
                dips_to_whole(view.scene.size.height),
            ),
            fade: animate.then(Fade::entering),
        });
        Ok(())
    }

    pub(crate) fn place(&mut self, glass: &Glass, band: Rect, dpi: Dpi) {
        let widest = self.cards.iter().map(|card| card.size.0).max();
        let dpi = popup_dpi(
            band,
            glass.enlarged_for_reading(dpi),
            widest.unwrap_or_default(),
        );
        let staying: Vec<&mut Card> = self
            .cards
            .iter_mut()
            .filter(|card| !card.is_leaving())
            .collect();
        let sizes: Vec<(u32, u32)> = staying.iter().map(|card| card.size).collect();
        let dpi = match room_above(band) {
            Some(room) => dpi.shrunk_to_fit(stack_height(&sizes), room),
            None => dpi,
        };
        for (card, rect) in staying
            .into_iter()
            .zip(stacked_above_band(band, dpi, &sizes))
        {
            card.window.show_at(glass, rect, dpi);
        }
    }

    pub(crate) fn step(&mut self) -> Option<Duration> {
        self.count_time();
        self.cards.retain_mut(Card::step);
        self.next_step()
    }

    pub(crate) fn next_step(&self) -> Option<Duration> {
        if self.cards.iter().any(|card| card.fade.is_some()) {
            return Some(FRAME);
        }
        self.stack.next_end().map(|left| left.max(FRAME))
    }

    pub(crate) fn hover(
        &mut self,
        glass: &Glass,
        sender: WPARAM,
        client: Option<(i32, i32)>,
    ) -> bool {
        self.count_time();
        let Some(card) = self.cards.iter_mut().find(|card| card.window.sent(sender)) else {
            return false;
        };
        card.window.hover(glass, client);
        if client.is_some() {
            self.stack.pointer_entered(card.id);
        } else {
            self.stack.pointer_left(card.id);
        }
        true
    }

    pub(crate) fn click(&mut self, sender: WPARAM, client: (i32, i32), animate: bool) -> CardClick {
        let Some(card) = self.cards.iter().find(|card| card.window.sent(sender)) else {
            return CardClick::NotOnACard;
        };
        let id = card.id;
        match card.window.action_at(client) {
            Some(action) if !card.is_leaving() => {
                self.count_time();
                self.leave(id, animate);
                CardClick::Action(action)
            }
            _ => CardClick::Nothing,
        }
    }

    pub(crate) fn windows(&self) -> impl Iterator<Item = &PillWindow> {
        self.cards.iter().map(|card| &card.window)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            last_id: self.last_id,
            ..Self::default()
        };
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) {
        for card in &self.cards {
            let _applied = card.window.apply_look(glass, look);
        }
    }

    fn count_time(&mut self) {
        let now = Instant::now();
        let elapsed = self
            .counted_until
            .replace(now)
            .map_or(Duration::ZERO, |before| now.duration_since(before));
        for expired in self.stack.advance(elapsed) {
            self.leave(expired, animations_enabled());
        }
    }

    fn leave(&mut self, id: CardId, animate: bool) {
        self.stack.remove(id);
        if !animate {
            self.cards.retain(|card| card.id != id);
        } else if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
            card.fade = Some(Fade::leaving());
        }
    }
}
