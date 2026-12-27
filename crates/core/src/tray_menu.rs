use std::time::Duration;

/// Longest time an app may take to show its menu after it is asked for.
const PATIENCE: Duration = Duration::from_secs(3);
/// A menu that opens another one may leave a moment without any.
const MISSES_AFTER_THE_MENU: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sight {
    pub panel_in_front: bool,
    pub menu: bool,
    pub hidden_icons: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    KeepPanel,
    PanelIsBackInFront,
    ClosePanel,
}

/// Follows the menu of a tray icon, which belongs to another program, to know how long the
/// panel it was opened from stays.
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuWatch {
    left_the_panel: bool,
    saw_menu: bool,
    saw_hidden_icons: bool,
    misses: u8,
}

impl MenuWatch {
    pub fn observe(&mut self, sight: Sight, since_asked: Duration) -> Verdict {
        let too_late = since_asked >= PATIENCE;
        if sight.panel_in_front {
            return if self.left_the_panel || too_late {
                Verdict::PanelIsBackInFront
            } else {
                Verdict::KeepPanel
            };
        }
        self.left_the_panel = true;
        self.saw_menu |= sight.menu;
        self.saw_hidden_icons |= sight.hidden_icons;
        // Windows closes its own window a while after the menu, so the menu decides once seen.
        let still_open = if self.saw_menu {
            sight.menu
        } else {
            sight.hidden_icons
        };
        if still_open {
            self.misses = 0;
            return Verdict::KeepPanel;
        }
        self.misses = self.misses.saturating_add(1);
        let ended =
            (self.saw_menu || self.saw_hidden_icons) && self.misses >= MISSES_AFTER_THE_MENU;
        if ended || too_late {
            Verdict::ClosePanel
        } else {
            Verdict::KeepPanel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Sight = Sight {
        panel_in_front: true,
        menu: false,
        hidden_icons: false,
    };
    const ICONS: Sight = Sight {
        panel_in_front: false,
        menu: false,
        hidden_icons: true,
    };
    const MENU: Sight = Sight {
        menu: true,
        ..ICONS
    };
    const NOTHING: Sight = Sight {
        panel_in_front: false,
        menu: false,
        hidden_icons: false,
    };

    fn verdicts(sights: &[Sight]) -> Vec<Verdict> {
        let mut watch = MenuWatch::default();
        (1u32..)
            .zip(sights)
            .map(|(step, &sight)| watch.observe(sight, Duration::from_millis(100) * step))
            .collect()
    }

    fn last(sights: &[Sight]) -> Verdict {
        *verdicts(sights).last().expect("at least one look")
    }

    #[test]
    fn the_panel_stays_while_the_menu_is_open_and_closes_with_it() {
        let seen = verdicts(&[PANEL, ICONS, MENU, MENU, ICONS, ICONS]);
        assert!(
            seen[..5]
                .iter()
                .all(|&verdict| verdict == Verdict::KeepPanel)
        );
        assert_eq!(seen[5], Verdict::ClosePanel);
    }

    #[test]
    fn opening_a_submenu_does_not_close_the_panel() {
        assert_eq!(last(&[ICONS, MENU, ICONS, MENU, ICONS]), Verdict::KeepPanel);
    }

    #[test]
    fn coming_back_to_the_panel_keeps_it() {
        assert_eq!(last(&[MENU, ICONS, PANEL]), Verdict::PanelIsBackInFront);
    }

    #[test]
    fn a_menu_that_is_not_recognized_lasts_as_long_as_the_hidden_icons() {
        assert_eq!(last(&[ICONS, ICONS, NOTHING]), Verdict::KeepPanel);
        assert_eq!(last(&[ICONS, NOTHING, NOTHING]), Verdict::ClosePanel);
    }

    #[test]
    fn an_app_that_shows_nothing_is_not_waited_for_forever() {
        let mut watch = MenuWatch::default();
        assert_eq!(watch.observe(NOTHING, Duration::ZERO), Verdict::KeepPanel);
        assert_eq!(watch.observe(NOTHING, PATIENCE), Verdict::ClosePanel);
        let mut watch = MenuWatch::default();
        assert_eq!(watch.observe(PANEL, PATIENCE), Verdict::PanelIsBackInFront);
    }

    #[test]
    fn a_long_menu_keeps_the_panel_past_the_patience() {
        let mut watch = MenuWatch::default();
        assert_eq!(watch.observe(MENU, PATIENCE * 20), Verdict::KeepPanel);
    }
}
