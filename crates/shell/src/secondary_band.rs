use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};

use refined_windows_core::layout::{BandSpacing, Dpi, Rect, at_band_end, centered_in_band};

use crate::appearance::Look;
use crate::band_window::BandWindow;
use crate::fullscreen;
use crate::glass::{Glass, PillShape};
use crate::pill_window::PillWindow;
use crate::presenter::PillView;
use crate::shell::dips_to_whole;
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
        let dock = PillWindow::create(instance, window.hwnd(), glass).ok()?;
        let status = PillWindow::create(instance, window.hwnd(), glass).ok()?;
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

    pub(crate) const fn status(&self) -> &PillWindow {
        &self.status
    }

    pub(crate) const fn band_window(&self) -> &BandWindow {
        &self.window
    }

    pub(crate) const fn dock(&self) -> &PillWindow {
        &self.dock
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
        (!self.covered).then_some(DockSpot {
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
        self.covered = fullscreen::foreground_hides_pills(self.taskbar);
        if self.covered {
            self.hide();
            return;
        }
        self.window.show_at(glass, self.rect, self.dpi, Vec::new());
        self.place_dock(glass);
        self.place_status(glass);
    }

    pub(crate) fn fullscreen_changed(&self) -> bool {
        fullscreen::foreground_hides_pills(self.taskbar) != self.covered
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
        let _faded = self.window.fade(glass, merged, animate);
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

    fn place_dock(&mut self, glass: &Glass) {
        if self.covered {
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
        if self.covered {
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
