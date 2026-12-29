use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, SetCapture, UnregisterHotKey, VK_ESCAPE,
};

use refined_windows_core::dock::{AppId, DockCommand};
use refined_windows_core::dock_drag::{Arrangement, DockDrag, DropSpot, Release, Step};
use refined_windows_core::scene::Action;

use super::State;
use crate::glass::Glass;
use crate::pill_window::PillWindow;
use crate::secondary_band::SecondaryBand;
use crate::win32::{client_point, drag_threshold, has_capture, release_capture};

pub(super) const ESCAPE_HOTKEY: usize = 2;
const ESCAPE_HOTKEY_I32: i32 = 2;
pub(super) const LEFT_THE_WINDOW: LPARAM = LPARAM(-1);

#[derive(Default)]
pub(super) struct IconDrag {
    drag: DockDrag,
    pressed_window: Option<HWND>,
    screen_x: i32,
}

impl State {
    pub(super) const fn is_dragging_icon(&self) -> bool {
        self.icon_drag.drag.is_dragging()
    }

    pub(super) fn button_pressed(&mut self, sender: WPARAM, lparam: LPARAM) {
        self.cancel_icon_drag();
        let client = client_point(lparam);
        let mut icon_drag = std::mem::take(&mut self.icon_drag);
        icon_drag.drag.press_elsewhere();
        icon_drag.pressed_window = self
            .dock_sent(sender)
            .and_then(|dock| self.dock_window(dock))
            .filter(|window| {
                let (Some(point), Some(rect)) = (window.scene_point(client), window.shown_rect())
                else {
                    return false;
                };
                icon_drag.screen_x = rect.left + client.0;
                icon_drag
                    .drag
                    .press(window.tiles(), point, icon_drag.screen_x)
            })
            .map(PillWindow::hwnd);
        self.icon_drag = icon_drag;
        if let Some(dock) = self.dock_sent(sender) {
            self.with_dock(dock, |window, glass| window.press_tile_at(glass, client));
        }
        if let Some(window) = self.icon_drag.pressed_window {
            // SAFETY: `window` is a live window of this thread; it was just found in the state.
            unsafe { SetCapture(window) };
        }
    }

    pub(super) fn pointer_moved(&mut self, sender: WPARAM, lparam: LPARAM) {
        let Some(dock) = self.pressed_dock().filter(|_| self.was_pressed(sender)) else {
            self.pill_hovered(sender, lparam);
            return;
        };
        if lparam != LEFT_THE_WINDOW {
            self.move_pointer(dock, client_point(lparam));
        }
        if !self.is_dragging_icon() {
            self.hover_or_leave(dock, sender, lparam);
        } else if lparam != LEFT_THE_WINDOW {
            self.highlight_hovered(sender, lparam);
        }
    }

    fn hover_or_leave(&mut self, dock: usize, sender: WPARAM, lparam: LPARAM) {
        let inside = lparam != LEFT_THE_WINDOW && self.is_inside(dock, lparam);
        self.pill_hovered(sender, if inside { lparam } else { LEFT_THE_WINDOW });
    }

    pub(super) fn button_released(&mut self, sender: WPARAM, lparam: LPARAM) {
        if let Some(dock) = self.dock_sent(sender) {
            self.with_dock(dock, PillWindow::release_tile);
        }
        let dock = self.pressed_dock().filter(|_| self.was_pressed(sender));
        if let Some(dock) = dock {
            self.move_pointer(dock, client_point(lparam));
        }
        let release = self.icon_drag.drag.release();
        self.let_go();
        match (release, dock) {
            (Release::Click, Some(dock)) if !self.is_inside(dock, lparam) => {
                self.pill_hovered(sender, LEFT_THE_WINDOW);
            }
            (Release::Click, _) => self.pill_clicked(sender, lparam),
            (Release::Swallowed, _) => {}
            (Release::Dropped(spot), _) => self.drop_icon(sender, spot),
        }
    }

    pub(super) fn capture_lost(&mut self, sender: WPARAM) {
        let taken_back = self.icon_drag.pressed_window.is_some_and(has_capture);
        if self.was_pressed(sender) && !taken_back {
            self.cancel_icon_drag();
        }
    }

    pub(super) fn cancel_icon_drag(&mut self) {
        let window = self.icon_drag.pressed_window;
        let was_dragging = self.is_dragging_icon();
        if let Some(dock) = self.pressed_dock() {
            self.with_dock(dock, PillWindow::release_tile);
        }
        self.icon_drag.drag.cancel();
        self.let_go();
        if let Some(window) = window.filter(|_| was_dragging) {
            self.put_icons_back(sent_by(window));
        }
    }

    pub(super) fn keep_drag_in_step(&mut self) {
        if self.icon_drag.pressed_window.is_none() {
            return;
        }
        let Some((dock, left)) = self.pressed_dock().and_then(|dock| {
            let rect = self.dock_window(dock)?.shown_rect()?;
            Some((dock, rect.left))
        }) else {
            self.cancel_icon_drag();
            return;
        };
        let client = (self.icon_drag.screen_x - left, 0);
        let step = self.with_drag_over(dock, client, |drag, window, scene_x| {
            drag.follow(window.tiles(), scene_x)
        });
        self.show_step(dock, step);
    }

    fn move_pointer(&mut self, dock: usize, client: (i32, i32)) {
        let Some(placed) = self.dock_spot(dock) else {
            return;
        };
        let threshold = drag_threshold(placed.dpi);
        let Some(rect) = placed.window.shown_rect() else {
            return;
        };
        let screen_x = rect.left + client.0;
        self.icon_drag.screen_x = screen_x;
        let step = self.with_drag_over(dock, client, |drag, window, scene_x| {
            drag.pointer_moved(window.tiles(), scene_x, screen_x, threshold)
        });
        self.show_step(dock, step);
    }

    fn with_drag_over(
        &mut self,
        dock: usize,
        client: (i32, i32),
        action: impl FnOnce(&mut DockDrag, &PillWindow, f32) -> Step,
    ) -> Step {
        let mut drag = std::mem::take(&mut self.icon_drag.drag);
        let step = self
            .dock_window(dock)
            .and_then(|window| {
                let point = window.scene_point(client)?;
                Some(action(&mut drag, window, point.x))
            })
            .unwrap_or(Step::NotDragging);
        self.icon_drag.drag = drag;
        step
    }

    fn show_step(&mut self, dock: usize, step: Step) {
        match step {
            Step::NotDragging => {}
            Step::Started(arrangement) => {
                self.start_icon_drag();
                self.arrange_dock(dock, &arrangement);
            }
            Step::Moved(arrangement) => self.arrange_dock(dock, &arrangement),
            Step::Lost => {
                let window = self.icon_drag.pressed_window;
                self.let_go();
                if let Some(window) = window {
                    self.put_icons_back(sent_by(window));
                }
            }
        }
    }

    fn start_icon_drag(&mut self) {
        self.hover_point = None;
        self.hide_preview();
        // SAFETY: `control` is this thread's window and the id is private to it. The key only
        // belongs to the app while an icon is held.
        let _registered = unsafe {
            RegisterHotKey(
                Some(self.control),
                ESCAPE_HOTKEY_I32,
                MOD_NOREPEAT,
                u32::from(VK_ESCAPE.0),
            )
        };
    }

    fn let_go(&mut self) {
        let Some(window) = self.icon_drag.pressed_window.take() else {
            return;
        };
        release_capture(window);
        // SAFETY: `control` is this thread's window; unregistering an unused id only fails.
        let _unregistered = unsafe { UnregisterHotKey(Some(self.control), ESCAPE_HOTKEY_I32) };
        self.arm_hide_check();
    }

    fn drop_icon(&mut self, sender: WPARAM, spot: Option<DropSpot>) {
        self.close_panel();
        if let (Some(dock), Some(DropSpot { moved, onto })) = (self.dock_sent(sender), spot) {
            self.presenter.act(&Action::Dock(DockCommand::Reorder {
                dock,
                moved: AppId::new(&moved),
                onto: AppId::new(&onto),
            }));
            self.refresh_dock();
        }
        self.put_icons_back(sender);
    }

    fn put_icons_back(&mut self, sender: WPARAM) {
        let Some(dock) = self.dock_sent(sender) else {
            return;
        };
        self.with_dock(dock, PillWindow::return_tiles);
        let pointer = self.dock_window(dock).and_then(PillWindow::pointer_inside);
        self.with_dock(dock, |window, glass| window.hover(glass, pointer));
        self.light_band(sender, pointer);
    }

    fn arrange_dock(&mut self, dock: usize, arrangement: &Arrangement) {
        self.with_dock(dock, |window, glass| {
            window.arrange_tiles(glass, arrangement);
        });
    }

    /// The app may take a while, and until its window opens nothing else tells it is on its way.
    pub(super) fn launch_from(&mut self, dock: usize, app: &AppId) {
        self.with_dock(dock, |window, glass| window.hop_tile(glass, app.as_str()));
    }

    fn with_dock(&mut self, dock: usize, action: impl FnOnce(&mut PillWindow, &Glass)) {
        let window = match dock.checked_sub(1) {
            None => self.dock.as_mut(),
            Some(index) => self.secondaries.get_mut(index).map(SecondaryBand::dock_mut),
        };
        if let Some(window) = window {
            action(window, &self.glass);
        }
    }

    fn was_pressed(&self, sender: WPARAM) -> bool {
        self.icon_drag
            .pressed_window
            .is_some_and(|window| sent_by(window) == sender)
    }

    fn pressed_dock(&self) -> Option<usize> {
        self.dock_sent(sent_by(self.icon_drag.pressed_window?))
    }

    fn is_inside(&self, dock: usize, lparam: LPARAM) -> bool {
        self.dock_window(dock)
            .is_some_and(|window| window.contains(client_point(lparam)))
    }
}

fn sent_by(window: HWND) -> WPARAM {
    WPARAM(window.0 as usize)
}
