use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos,
};
use windows::core::Result;

use refined_windows_core::dock::{DockPreview, Thumbnail};
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Area};
use refined_windows_core::spring::Spring;

use crate::accessibility::Kind;
use crate::glass::{Glass, PillShape, to_f32};
use crate::picture_window::PictureWindow;
use crate::pill_window::{PillWindow, scale_of};
use crate::presenter::PillView;
use crate::shell::whole_pixels;
use crate::stacking;
use crate::thumbnails::{Spot, Thumbnails};

const SLIDE: Duration = Duration::from_millis(300);
const LIFT: Duration = Duration::from_millis(260);
const APPEAR: Duration = Duration::from_millis(200);
const DISAPPEAR: Duration = Duration::from_millis(130);
const LONGEST_FRAME: Duration = Duration::from_millis(50);
const PIXELS_AT_REST: f32 = 0.25;
const OPACITY_AT_REST: f32 = 0.004;
const RISES_FROM: f32 = 10.0;
const SINKS_TO: f32 = 6.0;
const SWAP_IN: Duration = Duration::from_millis(140);
const SWAP_OUT_DELAY: Duration = Duration::from_millis(40);
const SWAP_OUT: Duration = Duration::from_millis(100);
const SWAP: Duration = SWAP_OUT_DELAY.saturating_add(SWAP_OUT);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaving {
    /// The pointer left, and coming back keeps the preview.
    Undecided,
    Decided,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewStep {
    Moving,
    Still,
    Hidden,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PreviewPlace {
    pub(crate) dock: usize,
    pub(crate) rect: Rect,
    pub(crate) dpi: Dpi,
}

pub(crate) struct PreviewWindow {
    instance: HINSTANCE,
    thumbnails: Thumbnails,
    cards: Cards,
    outgoing: Cards,
    shown: Option<(DockPreview, PreviewPlace)>,
    leaving: Option<Leaving>,
    motion: Motion,
}

impl PreviewWindow {
    pub(crate) fn create(instance: HINSTANCE, owner: HWND, glass: &Glass) -> Result<Self> {
        Ok(Self {
            instance,
            thumbnails: Thumbnails::new(),
            cards: Cards::create(instance, owner, glass)?,
            outgoing: Cards::create(instance, owner, glass)?,
            shown: None,
            leaving: None,
            motion: Motion::new(),
        })
    }

    pub(crate) const fn window(&self) -> &PillWindow {
        &self.cards.tags
    }

    pub(crate) fn show(
        &mut self,
        glass: &Glass,
        preview: DockPreview,
        name: &str,
        place: PreviewPlace,
        animate: bool,
    ) {
        let returning = self.leaving.take().is_some();
        if returning {
            self.motion.arrive();
        }
        let before = self.shown.as_ref();
        if before.is_some_and(|(shown, at)| *shown == preview && *at == place) {
            return;
        }
        let stays = before.is_some_and(|(shown, _)| shown.continues(&preview));
        let slides = animate && before.is_some_and(|(_, at)| at.dock == place.dock);
        let appears = animate && before.is_none();
        let center = center_of(place.rect);
        if stays {
            self.motion.recenter(center);
        } else if slides {
            std::mem::swap(&mut self.cards, &mut self.outgoing);
            self.motion.slide_to(center);
        } else {
            self.outgoing.hide();
            self.motion.place_at(center);
            if appears {
                self.motion.rise(scale_of(place.dpi));
            }
        }
        let view = PillView {
            scene: preview.scene.clone(),
            name: name.to_owned(),
        };
        self.cards
            .show(self.instance, glass, &view, &preview.thumbnails, place);
        self.shown = Some((preview, place));
        self.show_thumbnails();
        self.follow_motion();
    }

    fn show_thumbnails(&self) {
        let spots = self.cards.spots().chain(self.outgoing.spots()).collect();
        self.thumbnails.show(spots);
    }

    pub(crate) fn leave(&mut self) -> bool {
        self.start_leaving(Leaving::Undecided)
    }

    pub(crate) fn leave_for_good(&mut self) -> bool {
        self.start_leaving(Leaving::Decided)
    }

    fn start_leaving(&mut self, leaving: Leaving) -> bool {
        let Some((_, place)) = &self.shown else {
            return false;
        };
        self.motion.leave(scale_of(place.dpi));
        if self.leaving != Some(Leaving::Decided) {
            self.leaving = Some(leaving);
        }
        true
    }

    pub(crate) fn keep(&mut self) {
        if self.leaving == Some(Leaving::Undecided) {
            self.leaving = None;
            self.motion.arrive();
        }
    }

    pub(crate) const fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.is_shown() && self.motion.is_moving()
    }

    pub(crate) fn step(&mut self) -> PreviewStep {
        if !self.is_moving() {
            return PreviewStep::Still;
        }
        let moving = self.motion.step();
        if self.leaving.is_some() && self.motion.is_faded_out() {
            self.hide();
            return PreviewStep::Hidden;
        }
        self.follow_motion();
        if self.motion.outgoing_opacity() <= 0.0 && self.outgoing.is_shown() {
            self.outgoing.hide();
            self.show_thumbnails();
        }
        if moving {
            PreviewStep::Moving
        } else {
            PreviewStep::Still
        }
    }

    fn follow_motion(&self) {
        let (center, lift) = (self.motion.center.value(), self.motion.lift.value());
        self.cards.set_opacity(self.motion.opacity());
        self.outgoing.set_opacity(self.motion.outgoing_opacity());
        let moves = self
            .cards
            .moves(center, lift)
            .chain(self.outgoing.moves(center, lift));
        move_together(&moves.collect::<Vec<_>>());
    }

    pub(crate) fn hide(&mut self) {
        self.thumbnails.show(Vec::new());
        self.cards.hide();
        self.outgoing.hide();
        self.shown = None;
        self.leaving = None;
    }

    pub(crate) fn anchor(&self) -> Option<Area> {
        if self.leaving.is_some() {
            return None;
        }
        self.shown.as_ref().map(|(preview, _)| preview.anchor)
    }

    pub(crate) fn continues(&self, preview: &DockPreview) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|(shown, _)| shown.continues(preview))
    }

    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        self.cards.tags.hover(glass, client);
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.cards.tags.sent(wparam)
    }

    pub(crate) fn action_at(&self, client: (i32, i32)) -> Option<Action> {
        self.cards.tags.action_at(client)
    }
}

struct Picture {
    window: PictureWindow,
    source: Thumbnail,
    place: Rect,
}

/// The titles are drawn in one window that also takes the pointer, with the pictures over it.
struct Cards {
    tags: PillWindow,
    pictures: Vec<Picture>,
    place: Option<Rect>,
}

impl Cards {
    fn create(instance: HINSTANCE, owner: HWND, glass: &Glass) -> Result<Self> {
        let mut tags = PillWindow::create(instance, owner, glass, Kind::Group)?;
        tags.set_shape(PillShape::Loose)?;
        Ok(Self {
            tags,
            pictures: Vec::new(),
            place: None,
        })
    }

    fn show(
        &mut self,
        instance: HINSTANCE,
        glass: &Glass,
        view: &PillView,
        thumbnails: &[Thumbnail],
        PreviewPlace { rect, dpi, .. }: PreviewPlace,
    ) {
        self.place = Some(rect);
        self.tags.set_view(Some(view));
        self.tags.show_at(glass, rect, dpi);
        let origin = self.tags.scene_origin().unwrap_or_default();
        let owner = self.tags.hwnd();
        let mut before = std::mem::take(&mut self.pictures);
        self.pictures = thumbnails
            .iter()
            .filter_map(|&source| {
                let place = on_screen(source.area, rect, origin, scale_of(dpi));
                let same = before
                    .iter()
                    .position(|picture| picture.source.window == source.window);
                let window = match same {
                    Some(index) => before.swap_remove(index).window,
                    None => PictureWindow::create(instance, owner, place).ok()?,
                };
                show_in_place(window.hwnd(), place);
                Some(Picture {
                    window,
                    source,
                    place,
                })
            })
            .collect();
    }

    fn spots(&self) -> impl Iterator<Item = Spot> {
        self.pictures.iter().map(|picture| {
            let size = (picture.place.width(), picture.place.height());
            Spot::new(picture.source.window, picture.window.hwnd(), size)
        })
    }

    const fn is_shown(&self) -> bool {
        self.place.is_some()
    }

    fn set_opacity(&self, opacity: f32) {
        if !self.is_shown() {
            return;
        }
        self.tags.set_opacity(opacity);
        for picture in &self.pictures {
            picture.window.set_opacity(opacity);
        }
    }

    /// Where each window goes when the middle of the cards is at `center`.
    fn moves(&self, center: f32, lift: f32) -> impl Iterator<Item = (HWND, i32, i32)> {
        let place = self.place.unwrap_or_default();
        let across = whole_pixels(center - center_of(place));
        let down = whole_pixels(lift);
        self.place
            .map(|place| (self.tags.hwnd(), place))
            .into_iter()
            .chain(
                self.pictures
                    .iter()
                    .map(|picture| (picture.window.hwnd(), picture.place)),
            )
            .map(move |(window, place)| (window, place.left + across, place.top + down))
    }

    fn hide(&mut self) {
        self.pictures.clear();
        self.tags.hide();
        self.place = None;
    }
}

#[derive(Clone, Copy)]
struct Swap {
    elapsed: Duration,
    /// The old cards may not have been whole yet when they were replaced.
    outgoing_from: f32,
}

struct Motion {
    center: Spring,
    lift: Spring,
    visible: Spring,
    swapping: Option<Swap>,
    stepped: Option<Instant>,
}

impl Motion {
    const fn new() -> Self {
        Self {
            center: Spring::at(0.0, SLIDE, PIXELS_AT_REST),
            lift: Spring::at(0.0, LIFT, PIXELS_AT_REST),
            visible: Spring::at(0.0, APPEAR, OPACITY_AT_REST),
            swapping: None,
            stepped: None,
        }
    }

    fn slide_to(&mut self, center: f32) {
        self.start();
        self.center.aim(center);
        self.swapping = Some(Swap {
            elapsed: Duration::ZERO,
            outgoing_from: self.share_of_incoming(),
        });
    }

    fn recenter(&mut self, center: f32) {
        if (self.center.target() - center).abs() > f32::EPSILON {
            self.center.jump(center);
        }
    }

    const fn place_at(&mut self, center: f32) {
        self.center.jump(center);
        self.lift.jump(0.0);
        self.visible.jump(1.0);
        self.swapping = None;
        self.stepped = None;
    }

    fn rise(&mut self, scale: f32) {
        self.lift.jump(RISES_FROM * scale);
        self.visible.jump(0.0);
        self.arrive();
    }

    fn arrive(&mut self) {
        self.start();
        self.lift.aim(0.0);
        self.visible.respond_in(APPEAR);
        self.visible.aim(1.0);
    }

    fn leave(&mut self, scale: f32) {
        self.start();
        self.lift.aim(SINKS_TO * scale);
        self.visible.respond_in(DISAPPEAR);
        self.visible.aim(0.0);
    }

    fn start(&mut self) {
        self.stepped.get_or_insert_with(Instant::now);
    }

    const fn is_moving(&self) -> bool {
        self.stepped.is_some()
    }

    fn step(&mut self) -> bool {
        let now = Instant::now();
        let elapsed = self
            .stepped
            .replace(now)
            .map_or(Duration::ZERO, |before| now.duration_since(before))
            .min(LONGEST_FRAME);
        let moving = self.advance(elapsed);
        if !moving {
            self.stepped = None;
        }
        moving
    }

    fn advance(&mut self, elapsed: Duration) -> bool {
        self.swapping = self
            .swapping
            .map(|swap| Swap {
                elapsed: swap.elapsed + elapsed,
                ..swap
            })
            .filter(|swap| swap.elapsed < SWAP);
        let slides = self.center.step(elapsed);
        let lifts = self.lift.step(elapsed);
        let fades = self.visible.step(elapsed);
        slides || lifts || fades || self.swapping.is_some()
    }

    fn is_faded_out(&self) -> bool {
        self.visible.target() <= 0.0 && self.visible.value() < 0.01
    }

    fn opacity(&self) -> f32 {
        self.visible.value() * self.share_of_incoming()
    }

    fn share_of_incoming(&self) -> f32 {
        self.swapping
            .map_or(1.0, |swap| part_of(swap.elapsed, SWAP_IN))
    }

    fn outgoing_opacity(&self) -> f32 {
        self.swapping.map_or(0.0, |swap| {
            let gone = part_of(swap.elapsed.saturating_sub(SWAP_OUT_DELAY), SWAP_OUT);
            self.visible.value() * swap.outgoing_from * (1.0 - gone)
        })
    }
}

fn part_of(elapsed: Duration, whole: Duration) -> f32 {
    (elapsed.as_secs_f32() / whole.as_secs_f32()).min(1.0)
}

fn center_of(place: Rect) -> f32 {
    f32::midpoint(to_f32(place.left), to_f32(place.right))
}

fn on_screen(area: Area, window: Rect, (left, top): (f32, f32), scale: f32) -> Rect {
    let across = |dips: f32| window.left + whole_pixels(left + dips * scale);
    let down = |dips: f32| window.top + whole_pixels(top + dips * scale);
    Rect {
        left: across(area.left),
        top: down(area.top),
        right: across(area.left + area.width),
        bottom: down(area.top + area.height),
    }
}

fn show_in_place(window: HWND, place: Rect) {
    let (after, flags) = stacking::show_in_front();
    // SAFETY: `window` is a window owned by this thread.
    let _shown = unsafe {
        SetWindowPos(
            window,
            after,
            place.left,
            place.top,
            place.width(),
            place.height(),
            flags,
        )
    };
}

/// All of them in the same frame, so the titles never come apart from the pictures.
fn move_together(moves: &[(HWND, i32, i32)]) {
    let count = i32::try_from(moves.len()).unwrap_or_default();
    // SAFETY: BeginDeferWindowPos only takes a count.
    let Ok(mut batch) = (unsafe { BeginDeferWindowPos(count) }) else {
        return;
    };
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    for &(window, left, top) in moves {
        // SAFETY: `batch` is the live handle of the last call and `window` belongs to this thread.
        let Ok(next) = (unsafe { DeferWindowPos(batch, window, None, left, top, 0, 0, flags) })
        else {
            return;
        };
        batch = next;
    }
    // SAFETY: `batch` is live and is not used again.
    let _moved = unsafe { EndDeferWindowPos(batch) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(7);

    fn shown_at(center: f32) -> Motion {
        let mut motion = Motion::new();
        motion.place_at(center);
        motion
    }

    #[test]
    fn something_is_always_in_sight_during_a_swap() {
        let mut motion = shown_at(100.0);
        motion.slide_to(400.0);
        assert!(motion.outgoing_opacity() > 0.99 && motion.opacity() < 0.01);
        while motion.advance(FRAME) {
            let (old, new) = (motion.outgoing_opacity(), motion.opacity());
            assert!(1.0 - (1.0 - old) * (1.0 - new) > 0.7);
        }
        assert!(motion.outgoing_opacity() < 0.01);
        assert!(motion.opacity() > 0.99);
        assert!((motion.center.value() - 400.0).abs() < 0.01);
    }

    #[test]
    fn cards_replaced_before_they_are_whole_do_not_light_up_first() {
        let mut motion = shown_at(100.0);
        motion.slide_to(400.0);
        motion.advance(FRAME * 4);
        let halfway = motion.opacity();
        assert!(halfway < 0.5);
        motion.slide_to(700.0);
        assert!((motion.outgoing_opacity() - halfway).abs() < 0.01);
    }

    #[test]
    fn a_preview_that_is_wanted_again_comes_back_from_where_it_was() {
        let mut motion = shown_at(100.0);
        motion.leave(1.0);
        motion.advance(FRAME * 4);
        let halfway = motion.opacity();
        assert!(halfway > 0.0 && halfway < 1.0 && !motion.is_faded_out());
        motion.arrive();
        assert!((motion.opacity() - halfway).abs() < 0.01);
        while motion.advance(FRAME) {}
        assert!(motion.opacity() > 0.99 && motion.lift.value().abs() < 0.01);
    }

    #[test]
    fn a_preview_that_leaves_ends_out_of_sight() {
        let mut motion = shown_at(100.0);
        motion.leave(1.0);
        while motion.advance(FRAME) {}
        assert!(motion.is_faded_out());
    }

    #[test]
    fn pictures_keep_their_place_inside_the_window_of_the_titles() {
        let window = Rect {
            left: 1000,
            top: 500,
            right: 1400,
            bottom: 700,
        };
        let place = on_screen(Area::new(10.0, 40.0, 100.0, 80.0), window, (4.0, 2.0), 1.5);
        assert_eq!((place.left, place.top), (1019, 562));
        assert_eq!((place.width(), place.height()), (150, 120));
    }
}
