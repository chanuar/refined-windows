use std::time::Duration;

use refined_windows_core::autohide::{
    AutoHide, Check, HIDE_DELAY, Reveal, SLIDE_DURATION, Surroundings, edge_trigger,
    taskbar_in_view,
};

use super::{AUTOHIDE_TIMER, SLIDE_TIMER, State};
use crate::autohide::{EdgeTrigger, TaskbarFollower, pointer_inside, windows_autohides_taskbar};
use crate::glass::to_f32;
use crate::panel_visual::animations_enabled;
use crate::slide::Slide;
use crate::taskbar::{self, Band};

const EDGE_THICKNESS_PX: i32 = 2;
const SLIDE_SETTLE: Duration = Duration::from_millis(20);

pub(super) enum AutoHiding {
    OwnBand {
        rule: AutoHide,
        trigger: Option<EdgeTrigger>,
    },
    WindowsTaskbar {
        _follower: Option<TaskbarFollower>,
    },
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

    pub(super) fn sync_autohide(&mut self) {
        let wanted = windows_autohides_taskbar();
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
            AutoHiding::OwnBand {
                rule: AutoHide::shown(),
                trigger: EdgeTrigger::create(self.instance).ok(),
            }
        } else {
            AutoHiding::WindowsTaskbar {
                _follower: self.owner.and_then(TaskbarFollower::follow),
            }
        });
        self.arm_hide_check();
    }

    pub(super) fn tucked_away(&self) -> bool {
        matches!(
            &self.autohide,
            Some(AutoHiding::OwnBand { rule, .. }) if rule.reveal() == Reveal::Hidden
        )
    }

    pub(super) fn out_of_sight(&self, band: Band) -> bool {
        match &self.autohide {
            Some(AutoHiding::OwnBand { rule, .. }) => rule.reveal() == Reveal::Hidden,
            Some(AutoHiding::WindowsTaskbar { .. }) => {
                self.panel.is_none() && !taskbar_in_view(band.rect, band.monitor)
            }
            None => false,
        }
    }

    pub(super) fn place_edge_trigger(&mut self, band: Band) {
        if let Some(AutoHiding::OwnBand {
            trigger: Some(trigger),
            ..
        }) = &mut self.autohide
        {
            trigger.show_at(edge_trigger(band.rect, EDGE_THICKNESS_PX));
        }
    }

    pub(super) fn hide_for_fullscreen(&mut self) {
        let Some(AutoHiding::OwnBand { rule, trigger }) = &mut self.autohide else {
            return;
        };
        let was_hidden = rule.reveal() == Reveal::Hidden;
        rule.hide_now();
        if let Some(trigger) = trigger {
            trigger.hide();
        }
        self.cancel(SLIDE_TIMER);
        if !was_hidden {
            self.slide_band(Slide::Out, false);
        }
    }

    pub(super) fn pointer_moved_on_band(&mut self, left: bool) {
        let Some(AutoHiding::OwnBand { rule, .. }) = &self.autohide else {
            return;
        };
        if left {
            self.arm_hide_check();
        } else if rule.reveal() == Reveal::Hiding {
            self.reveal_band();
        }
    }

    pub(super) fn arm_hide_check(&self) {
        if self.autohide.is_some() {
            self.schedule(AUTOHIDE_TIMER, milliseconds(HIDE_DELAY));
        }
    }

    pub(super) fn hide_check_due(&mut self) {
        let surroundings = Surroundings {
            pointer_on_band: self.band().is_some_and(|band| pointer_inside(band.rect)),
            popup_open: self.panel.is_some() || self.preview_anchor().is_some(),
        };
        let Some(AutoHiding::OwnBand { rule, .. }) = &mut self.autohide else {
            self.relayout();
            return;
        };
        match rule.check(surroundings) {
            Check::CheckAgain => self.arm_hide_check(),
            Check::SlideOut => self.slide_out(),
            Check::Nothing | Check::WaitForPopup => {}
        }
    }

    fn slide_out(&mut self) {
        if !animations_enabled() {
            self.slide_finished();
            return;
        }
        self.slide_band(Slide::Out, true);
        self.schedule(SLIDE_TIMER, milliseconds(SLIDE_DURATION + SLIDE_SETTLE));
    }

    pub(super) fn slide_finished(&mut self) {
        if let Some(AutoHiding::OwnBand { rule, .. }) = &mut self.autohide
            && rule.slide_finished()
        {
            self.lay_out_pills();
        }
    }

    pub(super) fn reveal_band(&mut self) {
        let fullscreen = self.fullscreen;
        let Some(AutoHiding::OwnBand { rule, trigger }) = &mut self.autohide else {
            return;
        };
        let was_hidden = rule.reveal() == Reveal::Hidden;
        if !rule.pointer_arrived(fullscreen) {
            return;
        }
        if let Some(trigger) = trigger {
            trigger.hide();
        }
        self.cancel(SLIDE_TIMER);
        let animate = animations_enabled();
        if was_hidden && animate {
            self.slide_band(Slide::Out, false);
        }
        self.refresh_status();
        self.relayout();
        self.slide_band(Slide::In, animate);
        self.arm_hide_check();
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

fn milliseconds(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
