use windows::Win32::Foundation::{HWND, WPARAM};

use refined_windows_core::claude::ClaudeCommand;
use refined_windows_core::scene::Action;

use super::{
    CARD_LEAVES_TIMER, CARD_TURN_TIMER, FIGURE_LANDS_TIMER, PANEL_CLOSE_MS, PANEL_TURN_MS,
    REEL_TIMER, State,
};
use crate::flight::{FLIGHT_MS, Flight};
use crate::foreground::press_nothing;
use crate::panel_visual::animations_enabled;
use crate::panel_window::{Anchor, PanelContent, PanelWindow, room_for_panels};
use crate::pill_window::PillWindow;
use crate::power_events;
use crate::reels::BEAT_MS;
use crate::request_card::RequestCard;
use crate::taskbar::Band;

#[derive(Default)]
pub(super) struct RequestState {
    card: Option<RequestCard>,
    leaving: Option<RequestCard>,
    /// The figure of the card, while it comes from the bar.
    flight: Option<Flight>,
    reels_move: bool,
}

impl RequestState {
    pub(super) const fn shows_a_card(&self) -> bool {
        self.card.is_some()
    }
}

impl State {
    pub(super) fn act_on_claude(&mut self, command: &ClaudeCommand) {
        let action = Action::Claude(command.clone());
        if matches!(
            command,
            ClaudeCommand::ShowRequest(_)
                | ClaudeCommand::OpenSession(_)
                | ClaudeCommand::AnswerInClaude(_)
                | ClaudeCommand::StartTaskIn(..)
                | ClaudeCommand::Fix(_)
        ) || (*command == ClaudeCommand::StartTask && self.offers_a_folder())
        {
            self.close_panel();
        }
        self.presenter.act(&action);
        self.turn_panel(&action);
        if let Some(card) = self.requests.card.as_mut() {
            card.turn_next(action.turn());
        }
        if self.refresh_views() {
            self.relayout();
        }
        if let Some(pill) = self.presenter.claude_task_pill() {
            self.open_claude_task(pill);
        }
        self.refresh_panel();
        self.sync_request_card();
    }

    fn open_claude_task(&mut self, pill: usize) {
        if self.panel.is_none() {
            self.reveal_band();
            self.open_panel(PanelContent::Pill(pill));
        }
    }

    /// The folder that was known for a failure turned out to be another one. With a fullscreen
    /// window the question waits until a moment after the user leaves it, because while Windows
    /// still changes the window in front the panel would close.
    pub(super) fn ask_for_a_folder(&mut self) {
        if self.fullscreen {
            return;
        }
        if let Some(pill) = self.presenter.take_claude_question() {
            self.open_claude_task(pill);
        }
    }

    /// Without one the user is asked for it, and its dialog comes from the open panel.
    fn offers_a_folder(&self) -> bool {
        let starts =
            |action: &Action| matches!(action, Action::Claude(ClaudeCommand::StartTaskIn(..)));
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.actions().any(starts))
    }

    pub(super) fn claude_hotkey_pressed(&mut self) {
        if self.fullscreen {
            return;
        }
        let ready = self.presenter.claude_task_pill();
        if ready.is_some_and(|pill| self.panel_shows(PanelContent::Pill(pill))) {
            self.dismiss_panel();
            return;
        }
        press_nothing();
        self.close_panel();
        self.act_on_claude(&ClaudeCommand::ShowNewTask);
    }

    /// The place of the mascot in the bar changes along with the card.
    pub(super) fn refresh_request_card(&mut self) {
        if self.refresh_views() {
            self.relayout();
        }
        self.sync_request_card();
    }

    /// The card gives way to a panel, and comes back when it closes.
    pub(super) fn sync_request_card(&mut self) {
        let has_room = !self.fullscreen
            && self.panel.is_none()
            && self.tray_menu.is_none()
            && power_events::display_is_on();
        let shown = has_room.then(|| self.show_request_card()).flatten();
        if shown.is_none() {
            self.put_request_card_away();
        }
        self.keep_reels_moving();
        self.schedule_tick();
    }

    fn show_request_card(&mut self) -> Option<()> {
        let owner = self.panel_owner()?;
        let band = self.band().map(Band::docked)?;
        let on_band = Anchor {
            pill: band.rect,
            band: band.rect,
            dpi: band.dpi.value(),
            beside_text: None,
        };
        let room = room_for_panels(&self.glass, &on_band);
        let (pill, view) = self.presenter.request_card(self.glass.text(), room)?;
        let shown = self.pills.get(pill).and_then(PillWindow::shown_rect);
        let anchor = Anchor {
            pill: shown.unwrap_or(refined_windows_core::layout::Rect {
                right: band.rect.left,
                ..band.rect
            }),
            ..on_band
        };
        if let Some(card) = self.requests.card.as_mut() {
            if card.update(&self.glass, view, &anchor).ok()? {
                self.schedule(CARD_TURN_TIMER, PANEL_TURN_MS);
            }
            return Some(());
        }
        let look = self.material.current_look();
        let card =
            RequestCard::open(self.instance, owner, &self.glass, look, view, &anchor).ok()?;
        self.requests.card = Some(card);
        self.bring_figure_from_the_bar(pill, owner);
        Some(())
    }

    fn bring_figure_from_the_bar(&mut self, pill: usize, owner: HWND) {
        let place_in_the_bar = Action::Claude(ClaudeCommand::HideCard);
        let from = self
            .pills
            .get(pill)
            .and_then(|pill| pill.place_on_screen(&place_in_the_bar));
        let (Some(from), Some(card), true) =
            (from, self.requests.card.as_mut(), animations_enabled())
        else {
            return;
        };
        let started = card.standing_figure().and_then(|(reel, to, dpi)| {
            Flight::start(self.instance, owner, &self.glass, reel, (from, to), dpi).ok()
        });
        if started.is_some() {
            card.show_figure(false);
            self.schedule(FIGURE_LANDS_TIMER, FLIGHT_MS);
        }
        self.requests.flight = started;
    }

    pub(super) fn land_figure(&mut self) {
        if let Some(card) = self.requests.card.as_mut() {
            card.show_figure(true);
        }
        self.requests.flight = None;
    }

    fn put_request_card_away(&mut self) {
        let Some(card) = self.requests.card.take() else {
            return;
        };
        self.requests.flight = None;
        self.presenter.request_card_hovered(false);
        if !self.fullscreen && animations_enabled() && card.fade_away(&self.glass).is_ok() {
            self.requests.leaving = Some(card);
            self.schedule(CARD_LEAVES_TIMER, PANEL_CLOSE_MS);
        }
    }

    pub(super) fn settle_request_card(&mut self) {
        if let Some(card) = self.requests.card.as_mut()
            && card.settle().is_err()
        {
            self.requests.card = None;
        }
    }

    pub(super) fn request_card_left(&mut self) {
        self.requests.leaving = None;
    }

    pub(super) fn forget_request_card(&mut self) {
        self.requests = RequestState {
            reels_move: self.requests.reels_move,
            ..RequestState::default()
        };
    }

    pub(super) fn dress_request_card(&mut self) {
        let look = self.material.current_look();
        if let Some(card) = self.requests.card.as_mut() {
            let _applied = card.apply_look(&self.glass, look);
            card.repaint(&self.glass);
        }
    }

    pub(super) fn hover_request_card(
        &mut self,
        sender: WPARAM,
        client: Option<(i32, i32)>,
    ) -> bool {
        let Some(card) = self.requests.card.as_mut().filter(|card| card.sent(sender)) else {
            return false;
        };
        let was_over = card.has_pointer();
        card.hover(&self.glass, client);
        if was_over != client.is_some() {
            self.presenter.request_card_hovered(client.is_some());
        }
        true
    }

    pub(super) fn click_request_card(&mut self, sender: WPARAM, client: (i32, i32)) -> bool {
        let is_leaving = self.requests.leaving.as_ref();
        if is_leaving.is_some_and(|card| card.sent(sender)) {
            return true;
        }
        let Some(card) = self.requests.card.as_ref().filter(|card| card.sent(sender)) else {
            return false;
        };
        if let Some(action) = card.action_at(client) {
            self.perform(&action);
        }
        true
    }

    pub(super) fn request_card_pressed_by_screen_reader(&mut self, sender: WPARAM) -> bool {
        let Some(card) = self.requests.card.as_ref().filter(|card| card.sent(sender)) else {
            return false;
        };
        if let Some(action) = card.pressed_by_screen_reader() {
            self.perform(&action);
        }
        true
    }

    /// Without a figure in sight that moves there is no timer.
    pub(super) fn keep_reels_moving(&mut self) {
        let moves = self.any_reel_moves();
        if moves && !self.requests.reels_move {
            self.schedule(REEL_TIMER, BEAT_MS);
        } else if !moves && self.requests.reels_move {
            self.cancel(REEL_TIMER);
        }
        self.requests.reels_move = moves;
    }

    fn any_reel_moves(&self) -> bool {
        let in_sight = !self.fullscreen && power_events::display_is_on() && animations_enabled();
        in_sight
            && (self.pills.iter().any(PillWindow::has_moving_reels)
                || self
                    .panel
                    .as_ref()
                    .is_some_and(PanelWindow::has_moving_reels)
                || self
                    .requests
                    .card
                    .as_ref()
                    .is_some_and(RequestCard::has_moving_reels))
    }

    pub(super) fn move_reels(&mut self) {
        self.requests.reels_move = false;
        self.glass.strips.go_on();
        for pill in &self.pills {
            pill.move_reels(&self.glass);
        }
        if let Some(panel) = self.panel.as_mut() {
            panel.move_reels(&self.glass);
        }
        if let Some(card) = self.requests.card.as_mut() {
            card.move_reels(&self.glass);
        }
        if let Some(flight) = &self.requests.flight {
            flight.move_reel(&self.glass);
        }
        self.keep_reels_moving();
    }
}
