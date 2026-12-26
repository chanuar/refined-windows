use crate::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Desktop,
    Taskbar,
    Maximized,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenWindow {
    pub kind: WindowKind,
    pub rect: Rect,
    pub monitor: Rect,
    pub always_on_top: bool,
}

impl ScreenWindow {
    fn covers(&self, monitor: Rect) -> bool {
        self.kind == WindowKind::Other && self.rect.contains(monitor)
    }

    fn is_in_front_on(&self, monitor: Rect) -> bool {
        match self.kind {
            WindowKind::Desktop => self.rect.contains(monitor),
            WindowKind::Taskbar => false,
            WindowKind::Maximized | WindowKind::Other => {
                self.monitor == monitor && (!self.always_on_top || self.covers(monitor))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Foreground {
    pub window: ScreenWindow,
    pub exclusive_fullscreen: bool,
}

pub fn hides_pills(
    monitor: Rect,
    foreground: Option<Foreground>,
    front_to_back: impl FnOnce() -> Vec<ScreenWindow>,
) -> bool {
    if let Some(Foreground {
        window,
        exclusive_fullscreen,
    }) = foreground
        && window.monitor == monitor
        && window.kind != WindowKind::Desktop
    {
        let exclusive = exclusive_fullscreen && window.kind == WindowKind::Other;
        return exclusive || window.covers(monitor);
    }
    front_to_back()
        .iter()
        .find(|window| window.is_in_front_on(monitor))
        .is_some_and(|window| window.covers(monitor))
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
    const LEFT_MONITOR: Rect = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    const BOTH_MONITORS: Rect = Rect {
        left: -1920,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    const SMALL: Rect = Rect {
        left: 200,
        top: 200,
        right: 900,
        bottom: 700,
    };

    fn window(kind: WindowKind, rect: Rect) -> ScreenWindow {
        ScreenWindow {
            kind,
            rect,
            monitor: MONITOR,
            always_on_top: false,
        }
    }

    fn on_the_left(rect: Rect) -> ScreenWindow {
        ScreenWindow {
            monitor: LEFT_MONITOR,
            ..window(WindowKind::Other, rect)
        }
    }

    const fn focused(window: ScreenWindow) -> Foreground {
        Foreground {
            window,
            exclusive_fullscreen: false,
        }
    }

    fn hidden_by_focus(kind: WindowKind, rect: Rect) -> bool {
        hides_pills(MONITOR, Some(focused(window(kind, rect))), || {
            panic!("the focused window decides on its own monitor")
        })
    }

    fn hidden_behind_focus_elsewhere(windows: &[ScreenWindow]) -> bool {
        hides_pills(MONITOR, Some(focused(on_the_left(LEFT_MONITOR))), || {
            windows.to_vec()
        })
    }

    #[test]
    fn a_window_covering_the_monitor_hides_the_pills() {
        assert!(hidden_by_focus(WindowKind::Other, MONITOR));
    }

    #[test]
    fn a_window_larger_than_the_monitor_hides_the_pills() {
        let larger = Rect {
            left: -8,
            top: -8,
            right: 2568,
            bottom: 1448,
        };
        assert!(hidden_by_focus(WindowKind::Other, larger));
    }

    #[test]
    fn a_window_that_leaves_the_taskbar_visible_keeps_the_pills() {
        let above_taskbar = Rect {
            bottom: 1392,
            ..MONITOR
        };
        assert!(!hidden_by_focus(WindowKind::Other, above_taskbar));
    }

    #[test]
    fn a_maximized_window_keeps_the_pills_even_over_an_auto_hidden_taskbar() {
        assert!(!hidden_by_focus(WindowKind::Maximized, MONITOR));
        assert!(!hidden_behind_focus_elsewhere(&[window(
            WindowKind::Maximized,
            MONITOR
        )]));
    }

    #[test]
    fn using_the_taskbar_keeps_the_pills_over_a_fullscreen_window() {
        assert!(!hidden_by_focus(WindowKind::Taskbar, SMALL));
    }

    #[test]
    fn fullscreen_on_another_monitor_keeps_the_pills() {
        assert!(!hidden_behind_focus_elsewhere(&[on_the_left(LEFT_MONITOR)]));
    }

    #[test]
    fn focus_on_another_monitor_keeps_the_pills_hidden_under_a_fullscreen_window() {
        assert!(hidden_behind_focus_elsewhere(&[
            on_the_left(LEFT_MONITOR),
            window(WindowKind::Other, MONITOR),
            window(WindowKind::Desktop, BOTH_MONITORS),
        ]));
    }

    #[test]
    fn a_window_in_front_of_the_fullscreen_one_brings_the_pills_back() {
        assert!(!hidden_behind_focus_elsewhere(&[
            window(WindowKind::Other, SMALL),
            window(WindowKind::Other, MONITOR),
        ]));
    }

    #[test]
    fn a_small_floating_window_does_not_count_as_leaving_fullscreen() {
        let floating = ScreenWindow {
            always_on_top: true,
            ..window(WindowKind::Other, SMALL)
        };
        assert!(hidden_behind_focus_elsewhere(&[
            floating,
            window(WindowKind::Other, MONITOR),
        ]));
        assert!(!hidden_behind_focus_elsewhere(&[floating]));
    }

    #[test]
    fn a_floating_window_that_covers_the_monitor_hides_the_pills() {
        let floating = ScreenWindow {
            always_on_top: true,
            ..window(WindowKind::Other, MONITOR)
        };
        assert!(hidden_behind_focus_elsewhere(&[floating]));
    }

    #[test]
    fn showing_the_desktop_brings_the_pills_back() {
        let desktop = window(WindowKind::Desktop, BOTH_MONITORS);
        let windows = [desktop, window(WindowKind::Other, MONITOR)];
        assert!(!hides_pills(MONITOR, Some(focused(desktop)), || windows.to_vec()));
    }

    #[test]
    fn a_click_on_the_desktop_of_another_monitor_keeps_the_pills_hidden() {
        let desktop = window(WindowKind::Desktop, BOTH_MONITORS);
        let windows = [window(WindowKind::Other, MONITOR), desktop];
        assert!(hides_pills(MONITOR, Some(focused(desktop)), || windows.to_vec()));
        assert!(!hides_pills(LEFT_MONITOR, Some(focused(desktop)), || {
            windows.to_vec()
        }));
    }

    #[test]
    fn with_no_focused_window_the_front_one_decides() {
        assert!(hides_pills(MONITOR, None, || {
            vec![window(WindowKind::Other, MONITOR)]
        }));
        assert!(!hides_pills(MONITOR, None, Vec::new));
    }

    #[test]
    fn exclusive_fullscreen_hides_the_pills_whatever_the_window_rect() {
        let exclusive = Foreground {
            window: window(WindowKind::Other, Rect::default()),
            exclusive_fullscreen: true,
        };
        assert!(hides_pills(MONITOR, Some(exclusive), Vec::new));
        assert!(!hides_pills(LEFT_MONITOR, Some(exclusive), Vec::new));
    }
}
