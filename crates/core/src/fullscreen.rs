use crate::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Desktop,
    Maximized,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Foreground {
    pub kind: WindowKind,
    pub rect: Rect,
    pub monitor: Rect,
    pub on_band_monitor: bool,
    pub exclusive_fullscreen: bool,
}

impl Foreground {
    pub fn hides_pills(&self) -> bool {
        if !self.on_band_monitor || self.kind != WindowKind::Other {
            return false;
        }
        self.exclusive_fullscreen || self.rect.contains(self.monitor)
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

    fn foreground(kind: WindowKind, rect: Rect) -> Foreground {
        Foreground {
            kind,
            rect,
            monitor: MONITOR,
            on_band_monitor: true,
            exclusive_fullscreen: false,
        }
    }

    #[test]
    fn a_window_covering_the_monitor_hides_the_pills() {
        assert!(foreground(WindowKind::Other, MONITOR).hides_pills());
    }

    #[test]
    fn a_window_larger_than_the_monitor_hides_the_pills() {
        let larger = Rect {
            left: -8,
            top: -8,
            right: 2568,
            bottom: 1448,
        };
        assert!(foreground(WindowKind::Other, larger).hides_pills());
    }

    #[test]
    fn a_window_that_leaves_the_taskbar_visible_keeps_the_pills() {
        let above_taskbar = Rect {
            bottom: 1392,
            ..MONITOR
        };
        assert!(!foreground(WindowKind::Other, above_taskbar).hides_pills());
    }

    #[test]
    fn a_maximized_window_keeps_the_pills_even_over_an_auto_hidden_taskbar() {
        assert!(!foreground(WindowKind::Maximized, MONITOR).hides_pills());
    }

    #[test]
    fn the_desktop_keeps_the_pills() {
        assert!(!foreground(WindowKind::Desktop, MONITOR).hides_pills());
    }

    #[test]
    fn fullscreen_on_another_monitor_keeps_the_pills() {
        let other = Foreground {
            on_band_monitor: false,
            ..foreground(WindowKind::Other, MONITOR)
        };
        assert!(!other.hides_pills());
    }

    #[test]
    fn exclusive_fullscreen_hides_the_pills_whatever_the_window_rect() {
        let exclusive = Foreground {
            exclusive_fullscreen: true,
            ..foreground(WindowKind::Other, Rect::default())
        };
        assert!(exclusive.hides_pills());
    }
}
