use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};

use refined_windows_core::autohide::{Check, Surroundings};
use refined_windows_core::layout::{BandSpacing, Dpi, Rect, at_band_end, centered_in_band};

use crate::accessibility::Kind;
use crate::appearance::Look;
use crate::autohide::{BandAutoHide, pointer_inside};
use crate::band_window::BandWindow;
use crate::fullscreen;
use crate::glass::{Glass, PillShape, to_f32};
use crate::panel_window::Anchor;
use crate::pill_window::PillWindow;
use crate::presenter::PillView;
use crate::shell::dips_to_whole;
use crate::slide::Slide;
use crate::taskbar::{Band, HiddenTaskbar};

pub(crate) struct DockSpot<'a> {
    pub(crate) window: &'a PillWindow,
    pub(crate) band: Rect,
    pub(crate) dpi: Dpi,
}

pub(crate) struct SecondaryBand {
    taskbar: HWND,
    rect: Rect,
    dpi: Dpi,
    monitor: Rect,
    window: BandWindow,
    dock: PillWindow,
    dock_view: Option<PillView>,
    status: PillWindow,
    status_view: Option<PillView>,
    merged: bool,
    covered: bool,
    autohide: Option<BandAutoHide>,
    hidden_taskbar: HiddenTaskbar,
}

pub(crate) struct BandStyle {
    pub(crate) merged: bool,
    pub(crate) look: Option<Look>,
}

impl SecondaryBand {
    pub(crate) fn create(
        instance: HINSTANCE,
        glass: &Glass,
        band: &Band,
        style: &BandStyle,
        status_view: Option<&PillView>,
    ) -> Option<Self> {
        let window = BandWindow::create(instance, glass).ok()?;
        let dock = PillWindow::create(instance, window.hwnd(), glass, Kind::Group).ok()?;
        let status = PillWindow::create(instance, window.hwnd(), glass, Kind::Group).ok()?;
        let mut secondary = Self {
            taskbar: band.window,
            rect: band.rect,
            dpi: band.dpi,
            monitor: band.monitor,
            window,
            dock,
            dock_view: None,
            status,
            status_view: None,
            merged: !style.merged,
            covered: true,
            autohide: None,
            hidden_taskbar: HiddenTaskbar::hide(band.window),
        };
        if let Some(look) = style.look {
            let _applied = secondary.window.apply_look(glass, look);
        }
        secondary.set_merged(glass, style.merged, style.look, false);
        secondary.set_status_view(glass, status_view);
        Some(secondary)
    }

    pub(crate) const fn rect(&self) -> Rect {
        self.rect
    }

    pub(crate) const fn monitor(&self) -> Rect {
        self.monitor
    }

    pub(crate) const fn dpi(&self) -> Dpi {
        self.dpi
    }

    pub(crate) fn status_anchor(&self) -> Option<Anchor> {
        Some(Anchor {
            pill: self.status.shown_rect()?,
            band: self.rect,
            dpi: self.dpi.value(),
            beside_text: None,
        })
    }

    pub(crate) const fn status(&self) -> &PillWindow {
        &self.status
    }

    pub(crate) const fn band_window(&self) -> &BandWindow {
        &self.window
    }

    pub(crate) const fn dock(&self) -> &PillWindow {
        &self.dock
    }

    pub(crate) const fn dock_mut(&mut self) -> &mut PillWindow {
        &mut self.dock
    }

    pub(crate) fn pills_mut(&mut self) -> [&mut PillWindow; 2] {
        [&mut self.dock, &mut self.status]
    }

    pub(crate) fn light_band(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        let target = client
            .filter(|_| self.merged)
            .and_then(|client| self.window.point_under(&self.dock, client));
        self.window.aim_light(glass, target);
    }

    pub(crate) fn dock_spot(&self) -> Option<DockSpot<'_>> {
        (!self.out_of_sight()).then_some(DockSpot {
            window: &self.dock,
            band: self.rect,
            dpi: self.dpi,
        })
    }

    pub(crate) fn is_hiding(&self, sender: WPARAM) -> bool {
        self.hidden_taskbar.sent(sender)
    }

    pub(crate) fn hide_taskbar_again(&self) {
        self.hidden_taskbar.hide_again();
    }

    fn moved_to(&mut self, band: &Band) -> bool {
        let moved = self.monitor != band.monitor;
        self.rect = band.rect;
        self.dpi = band.dpi;
        self.monitor = band.monitor;
        moved
    }

    pub(crate) fn lay_out(&mut self, glass: &Glass) {
        self.covered = fullscreen::hides_pills(self.monitor);
        if self.covered {
            self.hide();
            if self
                .autohide
                .as_mut()
                .is_some_and(BandAutoHide::hide_for_fullscreen)
            {
                self.slide(glass, Slide::Out, false);
            }
            return;
        }
        if let Some(autohide) = self.autohide.as_mut().filter(|band| band.tucked_away()) {
            autohide.wait_at_edge(self.rect);
            self.hide();
            return;
        }
        self.window.show_at(glass, self.rect, self.dpi, Vec::new());
        self.place_dock(glass);
        self.place_status(glass);
    }

    pub(crate) fn fullscreen_changed(&self) -> bool {
        fullscreen::hides_pills(self.monitor) != self.covered
    }

    fn out_of_sight(&self) -> bool {
        self.covered
            || self
                .autohide
                .as_ref()
                .is_some_and(BandAutoHide::tucked_away)
    }

    pub(crate) fn owns(&self, sender: WPARAM) -> bool {
        self.window.sent(sender) || self.dock.sent(sender) || self.status.sent(sender)
    }

    pub(crate) fn edge_sent(&self, sender: WPARAM) -> bool {
        self.autohide.as_ref().is_some_and(|band| band.sent(sender))
    }

    pub(crate) fn sliding_out(&self) -> bool {
        self.autohide
            .as_ref()
            .is_some_and(BandAutoHide::sliding_out)
    }

    pub(crate) fn set_autohide(
        &mut self,
        instance: HINSTANCE,
        glass: &Glass,
        wanted: bool,
    ) -> bool {
        if wanted == self.autohide.is_some() {
            return false;
        }
        self.autohide = wanted.then(|| BandAutoHide::shown(instance));
        if !wanted {
            self.slide(glass, Slide::In, false);
        }
        wanted
    }

    pub(crate) fn check_autohide(
        &mut self,
        glass: &Glass,
        popup_open: bool,
        animate: bool,
    ) -> Check {
        let pointer_on_band = pointer_inside(self.rect);
        let check = self.autohide.as_mut().map_or(Check::Nothing, |band| {
            band.check(Surroundings {
                pointer_on_band,
                popup_open,
            })
        });
        if check == Check::SlideOut && animate {
            self.slide(glass, Slide::Out, true);
        }
        check
    }

    pub(crate) fn slide_finished(&mut self) -> bool {
        self.autohide
            .as_mut()
            .is_some_and(BandAutoHide::slide_finished)
    }

    pub(crate) fn reveal(&mut self, glass: &Glass, animate: bool) -> bool {
        let covered = self.covered;
        let Some(band) = self.autohide.as_mut() else {
            return false;
        };
        let was_tucked = band.tucked_away();
        let revealed = band.reveal(covered);
        if revealed && was_tucked && animate {
            self.slide(glass, Slide::Out, false);
        }
        revealed
    }

    pub(crate) fn slide(&self, glass: &Glass, direction: Slide, animate: bool) {
        let distance = to_f32(self.rect.height());
        self.window.slide(glass, distance, direction, animate);
        self.dock.slide(glass, distance, direction, animate);
        self.status.slide(glass, distance, direction, animate);
    }

    pub(crate) fn hide(&mut self) {
        self.dock.hide();
        self.status.hide();
        self.window.hide();
    }

    pub(crate) fn shows_status(&self) -> bool {
        self.status.shown_rect().is_some()
    }

    pub(crate) fn set_dock_view(&mut self, glass: &Glass, view: Option<PillView>) {
        if view == self.dock_view {
            return;
        }
        self.dock_view = view;
        self.dock.set_view(self.dock_view.as_ref());
        self.place_dock(glass);
    }

    pub(crate) fn set_status_view(&mut self, glass: &Glass, view: Option<&PillView>) {
        if view == self.status_view.as_ref() {
            return;
        }
        self.status_view = view.cloned();
        self.status.set_view(self.status_view.as_ref());
        self.place_status(glass);
    }

    pub(crate) fn step_fade(&mut self) -> bool {
        self.window.step_fade()
    }

    pub(crate) fn set_merged(
        &mut self,
        glass: &Glass,
        merged: bool,
        look: Option<Look>,
        animate: bool,
    ) {
        if merged == self.merged {
            return;
        }
        self.merged = merged;
        self.window.aim_light(glass, None);
        self.window.fade(merged, animate);
        let shape = if merged {
            PillShape::Flat
        } else {
            PillShape::Round
        };
        for pill in [&mut self.dock, &mut self.status] {
            let _shaped = pill.set_shape(shape);
            if let Some(look) = look {
                let _applied = pill.apply_look(glass, look);
            }
        }
        self.place_dock(glass);
        self.place_status(glass);
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> bool {
        [
            self.window.apply_look(glass, look),
            self.dock.apply_look(glass, look),
            self.status.apply_look(glass, look),
        ]
        .iter()
        .all(Result::is_ok)
    }

    pub(crate) fn place_dock(&mut self, glass: &Glass) {
        if self.out_of_sight() {
            return;
        }
        match &self.dock_view {
            Some(view) => {
                let width = dips_to_whole(view.scene.size.width);
                let rect = centered_in_band(self.rect, self.dpi, BandSpacing::DEFAULT, width);
                self.dock.show_at(glass, rect, self.dpi);
            }
            None => self.dock.hide(),
        }
    }

    fn place_status(&mut self, glass: &Glass) {
        if self.out_of_sight() {
            return;
        }
        match &self.status_view {
            Some(view) => {
                let width = dips_to_whole(view.scene.size.width);
                let rect = at_band_end(self.rect, self.dpi, BandSpacing::DEFAULT, width);
                self.status.show_at(glass, rect, self.dpi);
            }
            None => self.status.hide(),
        }
    }
}

pub(crate) fn sync(
    secondaries: &mut Vec<SecondaryBand>,
    found: &[Band],
    mut create: impl FnMut(&Band) -> Option<SecondaryBand>,
) -> bool {
    let before = secondaries.len();
    secondaries.retain(|secondary| found.iter().any(|band| band.window == secondary.taskbar));
    let mut changed = secondaries.len() != before;
    for band in found {
        if let Some(known) = secondaries
            .iter_mut()
            .find(|secondary| secondary.taskbar == band.window)
        {
            changed |= known.moved_to(band);
        } else if let Some(created) = create(band) {
            secondaries.push(created);
            changed = true;
        }
    }
    changed
}
