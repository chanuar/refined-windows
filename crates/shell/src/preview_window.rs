use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows::core::Result;

use refined_windows_core::dock::DockPreview;
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Area};

use crate::appearance::Look;
use crate::glass::{Glass, PillShape, STANDARD_DPI};
use crate::pill_window::PillWindow;
use crate::presenter::PillView;
use crate::thumbnails::{Spot, Thumbnails};

const PREVIEW_NAME: &str = "Vista previa";
const FADE_IN: Duration = Duration::from_millis(140);
const FADE_OUT: Duration = Duration::from_millis(110);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    In,
    Out,
    Away,
}

impl Direction {
    const fn leaves(self) -> bool {
        matches!(self, Self::Out | Self::Away)
    }

    const fn stops_when_hovered(self) -> bool {
        matches!(self, Self::Out)
    }
}

#[derive(Clone, Copy)]
struct Fade {
    direction: Direction,
    started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FadeStep {
    Running,
    Shown,
    Hidden,
}

pub(crate) struct PreviewWindow {
    window: PillWindow,
    thumbnails: Thumbnails,
    shown: Option<(DockPreview, Rect)>,
    fade: Option<Fade>,
}

impl PreviewWindow {
    pub(crate) fn create(instance: HINSTANCE, owner: HWND, glass: &Glass) -> Result<Self> {
        let mut window = PillWindow::create(instance, owner, glass)?;
        window.set_shape(PillShape::Card)?;
        Ok(Self {
            thumbnails: Thumbnails::new(window.hwnd()),
            window,
            shown: None,
            fade: None,
        })
    }

    pub(crate) fn show(
        &mut self,
        glass: &Glass,
        preview: DockPreview,
        rect: Rect,
        dpi: Dpi,
        animate: bool,
    ) {
        self.stop_leaving();
        if self
            .shown
            .as_ref()
            .is_some_and(|(shown, at)| *shown == preview && *at == rect)
        {
            return;
        }
        let appearing = self.shown.is_none() && animate;
        if appearing {
            self.set_opacity(0.0);
        }
        self.window.set_view(Some(&PillView {
            scene: preview.scene.clone(),
            name: PREVIEW_NAME.to_owned(),
        }));
        self.window.show_at(glass, rect, dpi);
        let origin = self.window.scene_origin().unwrap_or_default();
        let scale = f32::from(u16::try_from(dpi.value()).unwrap_or(u16::MAX)) / STANDARD_DPI;
        let spots = preview
            .thumbnails
            .iter()
            .map(|thumbnail| Spot::new(thumbnail, origin, scale))
            .collect();
        self.thumbnails.show(spots);
        self.shown = Some((preview, rect));
        if appearing {
            self.fade = Some(Fade {
                direction: Direction::In,
                started: Instant::now(),
            });
        }
    }

    pub(crate) fn fade_out(&mut self) -> bool {
        self.start_leaving(Direction::Out)
    }

    pub(crate) fn fade_away(&mut self) -> bool {
        self.start_leaving(Direction::Away)
    }

    fn start_leaving(&mut self, direction: Direction) -> bool {
        if self.shown.is_none() {
            return false;
        }
        if self
            .fade
            .is_some_and(|fade| fade.direction == Direction::Away)
        {
            return true;
        }
        self.fade = Some(Fade {
            direction,
            started: Instant::now(),
        });
        true
    }

    pub(crate) fn keep(&mut self) {
        if self
            .fade
            .is_some_and(|fade| fade.direction.stops_when_hovered())
        {
            self.stop_leaving();
        }
    }

    fn stop_leaving(&mut self) {
        if self.fading_out() {
            self.fade = None;
            self.set_opacity(1.0);
        }
    }

    pub(crate) const fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    pub(crate) const fn is_fading(&self) -> bool {
        self.fade.is_some()
    }

    pub(crate) fn step_fade(&mut self) -> FadeStep {
        let Some(fade) = self.fade else {
            return FadeStep::Shown;
        };
        let duration = match fade.direction {
            Direction::In => FADE_IN,
            Direction::Out | Direction::Away => FADE_OUT,
        };
        let progress = (fade.started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
        let opacity = match fade.direction {
            Direction::In => 1.0 - (1.0 - progress).powi(3),
            Direction::Out | Direction::Away => 1.0 - progress,
        };
        self.set_opacity(opacity);
        if progress < 1.0 {
            return FadeStep::Running;
        }
        self.fade = None;
        if fade.direction.leaves() {
            self.hide();
            return FadeStep::Hidden;
        }
        FadeStep::Shown
    }

    fn fading_out(&self) -> bool {
        self.fade.is_some_and(|fade| fade.direction.leaves())
    }

    fn set_opacity(&self, opacity: f32) {
        self.window.set_opacity(opacity);
        self.thumbnails.set_opacity(opacity);
    }

    pub(crate) fn hide(&mut self) {
        self.thumbnails.show(Vec::new());
        self.window.hide();
        self.shown = None;
        self.fade = None;
        self.set_opacity(1.0);
    }

    pub(crate) fn anchor(&self) -> Option<Area> {
        if self.fading_out() {
            return None;
        }
        self.shown.as_ref().map(|(preview, _)| preview.anchor)
    }

    pub(crate) fn shows_a_window_of(&self, preview: &DockPreview) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|(shown, _)| shown.shares_a_window_with(preview))
    }

    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        self.window.hover(glass, client);
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.window.sent(wparam)
    }

    pub(crate) fn action_at(&self, client: (i32, i32)) -> Option<Action> {
        self.window.action_at(client)
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.window.apply_look(glass, look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fade_started_by_the_pointer_leaving_stops_when_hovered_again() {
        assert!(Direction::Out.stops_when_hovered());
        assert!(!Direction::Away.stops_when_hovered());
        assert!(!Direction::In.stops_when_hovered());
        assert!(Direction::Out.leaves() && Direction::Away.leaves());
        assert!(!Direction::In.leaves());
    }
}
