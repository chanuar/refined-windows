use windows::Win32::Foundation::{LPARAM, WPARAM};

use refined_windows_core::dock::DockPreview;
use refined_windows_core::layout::{above_band, popup_dpi};
use refined_windows_core::scene::Area;

use super::{
    MAIN_DOCK, PREVIEW_HIDE_TIMER, PREVIEW_SHOW_TIMER, State, dips_to_whole, whole_pixels,
};
use crate::panel_visual::animations_enabled;
use crate::pill_window::scale_of;
use crate::preview_window::{PreviewPlace, PreviewStep, PreviewWindow};
use crate::win32::client_point;

const PREVIEW_SHOW_MS: u32 = 280;
const PREVIEW_SWITCH_MS: u32 = 30;
const PREVIEW_HIDE_MS: u32 = 180;

impl State {
    pub(super) fn refresh_open_preview(&mut self) {
        let Some((dock, point)) = self.preview_source else {
            self.fade_away_preview();
            return;
        };
        let refreshed = self.presenter.dock_preview(dock, point, self.glass.text());
        let same_app = refreshed.as_ref().is_some_and(|refreshed| {
            self.preview
                .as_ref()
                .is_some_and(|window| window.continues(refreshed))
        });
        if same_app {
            self.place_preview(dock, refreshed);
        } else {
            self.fade_away_preview();
        }
    }

    pub(super) fn pill_hovered(&mut self, sender: WPARAM, lparam: LPARAM) {
        let left = lparam.0 == -1;
        self.highlight_hovered(sender, lparam);
        self.pointer_moved_on_band(sender, left);
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.sent(sender))
        {
            if left {
                self.schedule(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
            } else {
                self.cancel(PREVIEW_HIDE_TIMER);
                if let Some(preview) = self.preview.as_mut() {
                    preview.keep();
                }
                self.move_preview();
            }
            return;
        }
        if self.menu_open() {
            return;
        }
        let Some(dock) = self.dock_sent(sender) else {
            return;
        };
        if left {
            if dock == self.hover_dock {
                self.hover_point = None;
                self.dismissed_from = None;
                self.cancel(PREVIEW_SHOW_TIMER);
                self.schedule(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
            }
            return;
        }
        let left_slot = self.hovered_slot();
        let switched = dock != self.hover_dock;
        self.hover_dock = dock;
        self.hover_point = self
            .dock_spot(dock)
            .and_then(|spot| spot.window.scene_point(client_point(lparam)));
        self.cancel(PREVIEW_HIDE_TIMER);
        let slot = self.hovered_slot().map(|slot| (dock, slot));
        if self.dismissed_from.is_some() && self.dismissed_from == slot {
            return;
        }
        self.dismissed_from = None;
        let Some(anchor) = self.preview_anchor() else {
            let fading_out = self.preview.as_ref().is_some_and(PreviewWindow::is_shown);
            if self.hover_point.is_some() && fading_out {
                self.show_preview();
            } else if self.hover_point.is_some() {
                self.schedule(PREVIEW_SHOW_TIMER, PREVIEW_SHOW_MS);
            }
            return;
        };
        let moved_out = switched
            || self
                .hover_point
                .is_none_or(|point| point.x < anchor.left || point.x >= anchor.left + anchor.width);
        if !moved_out {
            self.cancel(PREVIEW_SHOW_TIMER);
        } else if switched || self.hovered_slot() != left_slot {
            self.schedule(PREVIEW_SHOW_TIMER, PREVIEW_SWITCH_MS);
        }
    }

    pub(super) fn hovered_slot(&self) -> Option<Area> {
        self.dock_window(self.hover_dock)?
            .slot_at(self.hover_point?)
    }

    pub(super) fn preview_anchor(&self) -> Option<Area> {
        self.preview.as_ref().and_then(PreviewWindow::anchor)
    }

    pub(super) fn show_preview(&mut self) {
        self.chosen_from = None;
        let dock = self.hover_dock;
        let source = self.hover_point.map(|point| (dock, point));
        let preview = source
            .and_then(|(dock, point)| self.presenter.dock_preview(dock, point, self.glass.text()));
        if preview.is_none() {
            self.fade_away_preview();
            return;
        }
        self.preview_source = source;
        self.place_preview(dock, preview);
    }

    /// The windows stay in sight when the pointer already showed them. Another click hides them.
    pub(super) fn choose_window(&mut self, dock: usize, client: (i32, i32)) {
        self.close_panel();
        let window = self.dock_window(dock);
        let point = window.and_then(|window| window.scene_point(client));
        let slot = point.and_then(|point| window?.slot_at(point));
        let clicked = slot.map(|slot| (dock, slot));
        if self.chosen_from.is_some() && self.chosen_from == clicked {
            self.hide_preview();
            self.dismissed_from = clicked;
            return;
        }
        self.hover_dock = dock;
        self.hover_point = point;
        self.dismissed_from = None;
        self.cancel(PREVIEW_HIDE_TIMER);
        self.show_preview();
        self.chosen_from = clicked;
    }

    pub(super) fn place_preview(&mut self, dock: usize, preview: Option<DockPreview>) {
        self.cancel(PREVIEW_SHOW_TIMER);
        let placement = self.dock_spot(dock).and_then(|spot| {
            Some((
                spot.window.shown_rect()?,
                spot.window.scene_origin()?,
                spot.band,
                spot.dpi,
            ))
        });
        let (Some(preview), Some((dock_rect, (origin_x, _), band, dpi))) = (preview, placement)
        else {
            if self.hover_point.is_none() {
                self.hide_preview();
            }
            return;
        };
        let anchor_center = preview.anchor.left + preview.anchor.width / 2.0;
        let center_x = dock_rect.left + whole_pixels(origin_x + anchor_center * scale_of(dpi));
        let dpi = popup_dpi(band, dpi, dips_to_whole(preview.scene.size.width));
        let rect = above_band(
            band,
            dpi,
            center_x,
            dips_to_whole(preview.scene.size.width),
            dips_to_whole(preview.scene.size.height),
        );
        let animate = animations_enabled();
        let Some(window) = self.preview.as_mut() else {
            return;
        };
        let name = self.presenter.window_names().preview;
        let place = PreviewPlace { dock, rect, dpi };
        window.show(&self.glass, preview, name, place, animate);
        self.move_preview();
    }

    pub(super) fn fade_out_preview(&mut self) {
        self.end_preview(PreviewWindow::leave);
    }

    pub(super) fn fade_away_preview(&mut self) {
        self.end_preview(PreviewWindow::leave_for_good);
    }

    pub(super) fn end_preview(&mut self, leave: fn(&mut PreviewWindow) -> bool) {
        self.chosen_from = None;
        self.cancel(PREVIEW_SHOW_TIMER);
        self.cancel(PREVIEW_HIDE_TIMER);
        let leaving = animations_enabled() && self.preview.as_mut().is_some_and(leave);
        if leaving {
            self.move_preview();
        } else {
            self.hide_preview();
        }
    }

    fn move_preview(&self) {
        if self.preview.as_ref().is_some_and(PreviewWindow::is_moving) {
            self.frames.request();
        }
    }

    pub(super) fn step_preview(&mut self) {
        self.frames.arrived();
        let step = self
            .preview
            .as_mut()
            .map_or(PreviewStep::Still, PreviewWindow::step);
        match step {
            PreviewStep::Moving => self.frames.request(),
            PreviewStep::Hidden => self.arm_hide_check(),
            PreviewStep::Still => {}
        }
    }

    pub(super) fn hide_main_preview(&mut self) {
        if self
            .preview_source
            .is_none_or(|(dock, _)| dock == MAIN_DOCK)
        {
            self.hide_preview();
        }
    }

    pub(super) fn hide_preview(&mut self) {
        self.cancel(PREVIEW_SHOW_TIMER);
        self.cancel(PREVIEW_HIDE_TIMER);
        self.preview_source = None;
        self.chosen_from = None;
        let was_open = self.preview.as_ref().is_some_and(PreviewWindow::is_shown);
        if let Some(preview) = self.preview.as_mut() {
            preview.hide();
        }
        if was_open {
            self.arm_hide_check();
        }
    }

    pub(super) fn preview_timer_fired(&mut self, timer: usize) {
        if timer == PREVIEW_SHOW_TIMER {
            self.show_preview();
        } else {
            self.fade_out_preview();
        }
    }
}
