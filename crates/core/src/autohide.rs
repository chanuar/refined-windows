use std::time::Duration;

use crate::layout::Rect;

pub const HIDE_DELAY: Duration = Duration::from_millis(400);
pub const SLIDE_DURATION: Duration = Duration::from_millis(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    Shown,
    Hiding,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surroundings {
    pub pointer_on_band: bool,
    pub popup_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Nothing,
    WaitForPopup,
    CheckAgain,
    SlideOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoHide {
    reveal: Reveal,
}

impl AutoHide {
    pub const fn shown() -> Self {
        Self {
            reveal: Reveal::Shown,
        }
    }

    pub const fn reveal(self) -> Reveal {
        self.reveal
    }

    pub fn pointer_arrived(&mut self, fullscreen: bool) -> bool {
        if fullscreen || self.reveal == Reveal::Shown {
            return false;
        }
        self.reveal = Reveal::Shown;
        true
    }

    pub fn check(&mut self, surroundings: Surroundings) -> Check {
        if self.reveal != Reveal::Shown {
            return Check::Nothing;
        }
        if surroundings.popup_open {
            return Check::WaitForPopup;
        }
        if surroundings.pointer_on_band {
            return Check::CheckAgain;
        }
        self.reveal = Reveal::Hiding;
        Check::SlideOut
    }

    pub fn slide_finished(&mut self) -> bool {
        if self.reveal != Reveal::Hiding {
            return false;
        }
        self.reveal = Reveal::Hidden;
        true
    }

    pub fn hide_now(&mut self) {
        self.reveal = Reveal::Hidden;
    }
}

pub fn docked_at_bottom(taskbar: Rect, monitor: Rect) -> Rect {
    Rect {
        top: monitor.bottom - taskbar.height(),
        bottom: monitor.bottom,
        ..taskbar
    }
}

pub fn taskbar_in_view(taskbar: Rect, monitor: Rect) -> bool {
    let visible = taskbar.bottom.min(monitor.bottom) - taskbar.top.max(monitor.top);
    visible > 0 && visible * 4 > taskbar.height()
}

pub fn edge_trigger(band: Rect, thickness: i32) -> Rect {
    Rect {
        top: band.bottom - thickness.max(1),
        ..band
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    const DOCKED: Rect = Rect {
        left: 0,
        top: 1392,
        right: 2560,
        bottom: 1440,
    };
    const TUCKED: Rect = Rect {
        left: 0,
        top: 1438,
        right: 2560,
        bottom: 1486,
    };

    fn around(pointer_on_band: bool, popup_open: bool) -> Surroundings {
        Surroundings {
            pointer_on_band,
            popup_open,
        }
    }

    fn hidden() -> AutoHide {
        let mut rule = AutoHide::shown();
        rule.hide_now();
        rule
    }

    #[test]
    fn touching_the_edge_reveals_a_hidden_band() {
        let mut rule = hidden();
        assert!(rule.pointer_arrived(false));
        assert_eq!(rule.reveal(), Reveal::Shown);
    }

    #[test]
    fn touching_the_edge_again_does_not_reveal_twice() {
        let mut rule = AutoHide::shown();
        assert!(!rule.pointer_arrived(false));
    }

    #[test]
    fn a_fullscreen_window_keeps_the_band_hidden() {
        let mut rule = hidden();
        assert!(!rule.pointer_arrived(true));
        assert_eq!(rule.reveal(), Reveal::Hidden);
    }

    #[test]
    fn coming_back_while_it_slides_out_reveals_it_again() {
        let mut rule = AutoHide::shown();
        assert_eq!(rule.check(around(false, false)), Check::SlideOut);
        assert!(rule.pointer_arrived(false));
        assert_eq!(rule.reveal(), Reveal::Shown);
        assert!(!rule.slide_finished());
    }

    #[test]
    fn the_band_slides_out_once_the_pointer_has_left() {
        let mut rule = AutoHide::shown();
        assert_eq!(rule.check(around(false, false)), Check::SlideOut);
        assert_eq!(rule.reveal(), Reveal::Hiding);
        assert!(rule.slide_finished());
        assert_eq!(rule.reveal(), Reveal::Hidden);
    }

    #[test]
    fn the_band_stays_while_the_pointer_is_on_it() {
        let mut rule = AutoHide::shown();
        assert_eq!(rule.check(around(true, false)), Check::CheckAgain);
        assert_eq!(rule.reveal(), Reveal::Shown);
    }

    #[test]
    fn an_open_popup_holds_the_band_even_with_the_pointer_away() {
        let mut rule = AutoHide::shown();
        assert_eq!(rule.check(around(false, true)), Check::WaitForPopup);
        assert_eq!(rule.reveal(), Reveal::Shown);
    }

    #[test]
    fn checking_a_hidden_band_does_nothing() {
        let mut rule = hidden();
        assert_eq!(rule.check(around(false, false)), Check::Nothing);
        assert!(!rule.slide_finished());
    }

    #[test]
    fn a_tucked_taskbar_docks_back_at_the_bottom_edge() {
        assert_eq!(docked_at_bottom(TUCKED, MONITOR), DOCKED);
        assert_eq!(docked_at_bottom(DOCKED, MONITOR), DOCKED);
    }

    #[test]
    fn a_tucked_taskbar_is_out_of_view() {
        assert!(!taskbar_in_view(TUCKED, MONITOR));
        assert!(taskbar_in_view(DOCKED, MONITOR));
    }

    #[test]
    fn a_taskbar_halfway_in_is_in_view() {
        let halfway = Rect {
            top: 1416,
            bottom: 1464,
            ..DOCKED
        };
        assert!(taskbar_in_view(halfway, MONITOR));
    }

    #[test]
    fn a_taskbar_on_another_monitor_is_out_of_view() {
        let below = Rect {
            top: 1500,
            bottom: 1548,
            ..DOCKED
        };
        assert!(!taskbar_in_view(below, MONITOR));
    }

    #[test]
    fn the_edge_trigger_is_a_thin_strip_along_the_bottom_of_the_band() {
        let strip = edge_trigger(DOCKED, 2);
        assert_eq!(strip.top, 1438);
        assert_eq!(strip.bottom, 1440);
        assert_eq!(strip.width(), 2560);
        assert_eq!(edge_trigger(DOCKED, 0).height(), 1);
    }
}
