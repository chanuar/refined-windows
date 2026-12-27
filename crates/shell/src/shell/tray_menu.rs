use std::time::Instant;

use refined_windows_core::scene::Action;
use refined_windows_core::tray::TrayGesture;
use refined_windows_core::tray_menu::{MenuWatch, Sight, Verdict};

use super::{State, TRAY_MENU_TIMER};
use crate::hidden_icons::hidden_icons_open;
use crate::panel_window::PanelWindow;
use crate::stacking;
use crate::window_contact::menu_of_another_program_open;

const LOOK_EVERY_MS: u32 = 100;

pub(super) struct OpenMenu {
    asked: Instant,
    watch: MenuWatch,
}

impl State {
    pub(super) fn act_on_tray(&mut self, action: &Action) {
        let opens_menu = matches!(
            action,
            Action::Tray(command) if command.gesture == TrayGesture::ShowMenu
        );
        if opens_menu && self.panel.is_some() {
            self.tray_menu = Some(OpenMenu {
                asked: Instant::now(),
                watch: MenuWatch::default(),
            });
            stacking::hold(true);
            self.schedule(TRAY_MENU_TIMER, LOOK_EVERY_MS);
        } else {
            self.close_panel();
        }
        self.presenter.act(action);
    }

    pub(super) fn follow_tray_menu(&mut self) {
        let Some(menu) = self.tray_menu.as_mut() else {
            return;
        };
        let sight = Sight {
            panel_in_front: self.panel.as_ref().is_some_and(PanelWindow::is_in_front),
            menu: menu_of_another_program_open(),
            hidden_icons: hidden_icons_open(),
        };
        match menu.watch.observe(sight, menu.asked.elapsed()) {
            Verdict::KeepPanel => self.schedule(TRAY_MENU_TIMER, LOOK_EVERY_MS),
            Verdict::PanelIsBackInFront => self.stop_following_tray_menu(),
            Verdict::ClosePanel => self.close_panel(),
        }
    }

    pub(super) fn stop_following_tray_menu(&mut self) {
        if self.tray_menu.take().is_some() {
            stacking::hold(false);
            self.show_new_cards();
        }
    }
}
