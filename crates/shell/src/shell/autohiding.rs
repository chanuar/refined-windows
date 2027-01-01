use std::time::Duration;

use windows::Win32::Foundation::WPARAM;

use refined_windows_core::autohide::{
    Check, HIDE_DELAY, SLIDE_DURATION, Surroundings, taskbar_in_view,
};

use super::{AUTOHIDE_TIMER, SLIDE_TIMER, State};
use crate::autohide::{BandAutoHide, TaskbarFollower, pointer_inside};
use crate::explorer_answers::Question;
use crate::glass::to_f32;
use crate::panel_visual::animations_enabled;
use crate::slide::Slide;
use crate::taskbar::{self, Band};

const SLIDE_SETTLE: Duration = Duration::from_millis(20);

pub(super) enum AutoHiding {
    OwnBand(BandAutoHide),
    WindowsTaskbar { _follower: Option<TaskbarFollower> },
}

impl State {
    pub(super) fn band(&self) -> Option<Band> {
        let band = taskbar::primary_band()?;
        Some(match &self.autohide {
            None => band,
            Some(AutoHiding::WindowsTaskbar { .. }) if self.panel.is_none() => band,
            Some(_) => band.docked(),
        })
    }

    pub(super) fn secondary_bands(&self) -> Vec<Band> {
        let mut bands = taskbar::secondary_bands();
        if self.hides_own_bands() {
            for band in &mut bands {
                *band = band.docked();
            }
        }
        bands
    }

    pub(super) const fn hides_own_bands(&self) -> bool {
        matches!(&self.autohide, Some(AutoHiding::OwnBand(_)))
    }

    pub(super) fn sync_autohide(&mut self) {
        let wanted = Question::AutohidesTaskbar.last_answer();
        if wanted == self.autohide.is_some() {
            return;
        }
        if wanted {
            self.start_autohide();
        } else {
            self.reset_autohide();
            self.slide_band(Slide::In, false);
        }
    }

    pub(super) fn reset_autohide(&mut self) {
        self.autohide = None;
        self.cancel(AUTOHIDE_TIMER);
        self.cancel(SLIDE_TIMER);
    }

    fn start_autohide(&mut self) {
        self.autohide = Some(if self.band_window.is_some() {
            AutoHiding::OwnBand(BandAutoHide::shown(self.instance))
        } else {
            AutoHiding::WindowsTaskbar {
                _follower: self.owner.and_then(TaskbarFollower::follow),
            }
        });
        self.arm_hide_check();
    }

    const fn own_band(&self) -> Option<&BandAutoHide> {
        match &self.autohide {
            Some(AutoHiding::OwnBand(band)) => Some(band),
            _ => None,
        }
    }

    const fn own_band_mut(&mut self) -> Option<&mut BandAutoHide> {
        match &mut self.autohide {
            Some(AutoHiding::OwnBand(band)) => Some(band),
            _ => None,
        }
    }

    pub(super) fn tucked_away(&self) -> bool {
        self.own_band().is_some_and(BandAutoHide::tucked_away)
    }

    pub(super) fn out_of_sight(&self, band: Band) -> bool {
        match &self.autohide {
            Some(AutoHiding::OwnBand(own)) => own.tucked_away(),
            Some(AutoHiding::WindowsTaskbar { .. }) => {
                self.panel.is_none() && !taskbar_in_view(band.rect, band.monitor)
            }
            None => false,
        }
    }

    pub(super) fn place_edge_trigger(&mut self, band: Band) {
        if let Some(own) = self.own_band_mut() {
            own.wait_at_edge(band.rect);
        }
    }

    pub(super) fn hide_for_fullscreen(&mut self) {
        if self
            .own_band_mut()
            .is_some_and(BandAutoHide::hide_for_fullscreen)
        {
            self.slide_band(Slide::Out, false);
        }
    }

    pub(super) fn pointer_moved_on_band(&mut self, sender: WPARAM, left: bool) {
        if !self.hides_own_bands() {
            return;
        }
        if left {
            self.arm_hide_check();
            return;
        }
        match self
            .secondaries
            .iter()
            .position(|secondary| secondary.owns(sender))
        {
            Some(index) => {
                if self.secondaries[index].sliding_out() {
                    self.reveal_secondary(index);
                }
            }
            None => {
                if self.own_band().is_some_and(BandAutoHide::sliding_out) {
                    self.reveal_band();
                }
            }
        }
    }

    pub(super) fn arm_hide_check(&self) {
        if self.autohide.is_some() {
            self.schedule(AUTOHIDE_TIMER, milliseconds(HIDE_DELAY));
        }
    }

    pub(super) fn hide_check_due(&mut self) {
        let popup_open =
            self.panel.is_some() || self.preview_anchor().is_some() || self.is_dragging_icon();
        let pointer_on_band = self.band().is_some_and(|band| pointer_inside(band.rect));
        let Some(own) = self.own_band_mut() else {
            self.relayout();
            return;
        };
        let primary = own.check(Surroundings {
            pointer_on_band,
            popup_open,
        });
        let animate = animations_enabled();
        if primary == Check::SlideOut && animate {
            self.slide_band(Slide::Out, true);
        }
        let mut checks = vec![primary];
        for secondary in &mut self.secondaries {
            checks.push(secondary.check_autohide(&self.glass, popup_open, animate));
        }
        if checks.contains(&Check::CheckAgain) {
            self.arm_hide_check();
        }
        if checks.contains(&Check::SlideOut) {
            if animate {
                self.schedule(SLIDE_TIMER, milliseconds(SLIDE_DURATION + SLIDE_SETTLE));
            } else {
                self.slide_finished();
            }
        }
    }

    pub(super) fn slide_finished(&mut self) {
        let mut finished = self
            .own_band_mut()
            .is_some_and(BandAutoHide::slide_finished);
        for secondary in &mut self.secondaries {
            finished |= secondary.slide_finished();
        }
        if finished {
            self.lay_out_pills();
            self.keep_drag_in_step();
        }
    }

    pub(super) fn edge_touched(&mut self, sender: WPARAM) {
        if self.own_band().is_some_and(|own| own.sent(sender)) {
            self.reveal_band();
        } else if let Some(index) = self
            .secondaries
            .iter()
            .position(|secondary| secondary.edge_sent(sender))
        {
            self.reveal_secondary(index);
        }
    }

    pub(super) fn reveal_band(&mut self) {
        let fullscreen = self.fullscreen;
        let was_tucked = self.tucked_away();
        if !self
            .own_band_mut()
            .is_some_and(|own| own.reveal(fullscreen))
        {
            return;
        }
        let animate = animations_enabled();
        if was_tucked && animate {
            self.slide_band(Slide::Out, false);
        }
        self.refresh_status();
        self.relayout();
        self.slide_band(Slide::In, animate);
        self.arm_hide_check();
    }

    fn reveal_secondary(&mut self, index: usize) {
        let animate = animations_enabled();
        if !self.secondaries[index].reveal(&self.glass, animate) {
            return;
        }
        self.refresh_status();
        self.relayout();
        if let Some(secondary) = self.secondaries.get(index) {
            secondary.slide(&self.glass, Slide::In, animate);
        }
        self.arm_hide_check();
    }

    pub(super) fn sync_secondary_autohide(&mut self) {
        let wanted = self.hides_own_bands();
        let mut started = false;
        for secondary in &mut self.secondaries {
            started |= secondary.set_autohide(self.instance, &self.glass, wanted);
        }
        if started {
            self.arm_hide_check();
        }
    }

    fn slide_band(&self, direction: Slide, animate: bool) {
        let Some(band) = self.band() else {
            return;
        };
        let distance = to_f32(band.rect.height());
        if let Some(band_window) = &self.band_window {
            band_window.slide(&self.glass, distance, direction, animate);
        }
        for pill in self.pills.iter().chain(&self.dock).chain(&self.status) {
            pill.slide(&self.glass, distance, direction, animate);
        }
    }
}

pub(super) fn milliseconds(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
