use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_OR, SetWindowRgn,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SetWindowPos, SetWindowTextW};
use windows::core::{HSTRING, Result};

use refined_windows_core::corners;
use refined_windows_core::figure::Reel;
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Action, Area, Point, Scene, Size};
use refined_windows_core::scene_change::{Turn, common_ends};

use crate::accessibility::{Accessible, Kind, Press};
use crate::appearance::Look;
use crate::glass::{Glass, to_f32};
use crate::panel_visual::{Hangs, MARGIN_DIPS, Marked, PanelVisual, animations_enabled, scale_of};
use crate::panel_window::{Anchor, fitting_dpi, window_rect};
use crate::pill_window::{create_pill_window, let_glass_through};
use crate::presenter::PillView;
use crate::shell::whole_pixels;
use crate::stacking;

/// What a session asks for, over its pill. It stays until it is answered or put away, and never
/// takes the keyboard. A figure can stand on its upper edge.
pub(crate) struct RequestCard {
    accessible: Accessible,
    hwnd: HWND,
    visual: PanelVisual,
    scene: Scene,
    hovered: Option<usize>,
    pointer: Option<(i32, i32)>,
    anchor: Anchor,
    dpi: u32,
    window_height: i32,
    turn: Option<Turn>,
}

impl RequestCard {
    pub(crate) fn open(
        instance: HINSTANCE,
        owner: HWND,
        glass: &Glass,
        look: Look,
        view: PillView,
        anchor: &Anchor,
    ) -> Result<Self> {
        let hwnd = create_pill_window(instance, owner)?;
        let opened = Self::prepare(hwnd, glass, look, view, anchor);
        if opened.is_err() {
            // SAFETY: the window was just created by this thread and nothing else refers to it.
            let _destroyed = unsafe { DestroyWindow(hwnd) };
        }
        opened
    }

    fn prepare(
        hwnd: HWND,
        glass: &Glass,
        look: Look,
        view: PillView,
        anchor: &Anchor,
    ) -> Result<Self> {
        let_glass_through(hwnd)?;
        let mut visual = PanelVisual::new(glass, hwnd, corners::PANEL, Hangs::OnItsBottom)?;
        visual.cast_no_shadow();
        visual.apply_look(glass, look)?;
        let dpi = fitting_dpi(glass, whole_size(&view.scene), anchor);
        visual.fit(view.scene.size, dpi)?;
        visual.draw(glass, &view.scene, Marked::default(), dpi)?;
        let mut card = Self {
            accessible: Accessible::new(hwnd, Kind::Group),
            hwnd,
            visual,
            scene: view.scene,
            hovered: None,
            pointer: None,
            anchor: *anchor,
            dpi,
            window_height: 0,
            turn: None,
        };
        card.accessible.describe(Some(&card.scene));
        card.set_name(&view.name);
        card.place()?;
        card.visual.animate_open(glass, card.source())?;
        Ok(card)
    }

    /// A figure that moves, where it stands on the screen, to bring it from the bar.
    pub(crate) fn standing_figure(&self) -> Option<(&Reel, Rect, u32)> {
        let reel = self.scene.reels.first().filter(|reel| reel.frames > 1)?;
        let window = self.rect();
        let place = self.on_window(reel.area);
        let on_screen = Rect {
            left: window.left + place.left,
            top: window.top + place.top,
            right: window.left + place.right,
            bottom: window.top + place.bottom,
        };
        Some((reel, on_screen, self.dpi))
    }

    pub(crate) fn show_figure(&mut self, is_shown: bool) {
        self.visual.reels().show(is_shown);
    }

    pub(crate) const fn turn_next(&mut self, turn: Option<Turn>) {
        self.turn = turn;
    }

    /// Tells whether it now moves towards the new content, until `settle`.
    pub(crate) fn update(
        &mut self,
        glass: &Glass,
        view: PillView,
        anchor: &Anchor,
    ) -> Result<bool> {
        let turn = self.turn.take().unwrap_or(Turn::Fade);
        let dpi = fitting_dpi(glass, whole_size(&view.scene), anchor);
        if view.scene == self.scene && *anchor == self.anchor && dpi == self.dpi {
            return Ok(false);
        }
        let changes = view.scene != self.scene;
        let turns = changes
            && dpi == self.dpi
            && *anchor == self.anchor
            && same(view.scene.size.width, self.scene.size.width)
            && animations_enabled();
        let before = std::mem::replace(&mut self.scene, view.scene);
        self.set_name(&view.name);
        self.accessible.describe(Some(&self.scene));
        self.anchor = *anchor;
        self.dpi = dpi;
        self.hovered = self.pointer.and_then(|pointer| self.hit_at(pointer));
        if turns {
            let ends = common_ends(&before, &self.scene);
            let marked = self.marked();
            self.visual
                .turn_to(glass, &self.scene, marked, ends, Some(turn), dpi)?;
        } else {
            self.visual.fit(self.scene.size, dpi)?;
            self.draw(glass)?;
        }
        self.place()?;
        Ok(turns)
    }

    pub(crate) fn settle(&mut self) -> Result<()> {
        self.visual.settle()?;
        self.place()
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.visual.apply_look(glass, look)
    }

    pub(crate) fn repaint(&mut self, glass: &Glass) {
        let _drawn = self.draw(glass);
    }

    pub(crate) fn fade_away(&self, glass: &Glass) -> Result<()> {
        self.visual.animate_close(glass, self.source())
    }

    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        self.pointer = client;
        let point = client.map(|client| self.to_scene(client));
        self.visual.reels().look_at(point);
        let hovered = client.and_then(|client| self.hit_at(client));
        if hovered != self.hovered {
            self.hovered = hovered;
            let _drawn = self.draw(glass);
        }
    }

    pub(crate) const fn has_pointer(&self) -> bool {
        self.pointer.is_some()
    }

    pub(crate) fn action_at(&self, client: (i32, i32)) -> Option<Action> {
        let hit = self.scene.hit(self.to_scene(client))?;
        Some(hit.action.clone())
    }

    pub(crate) fn pressed_by_screen_reader(&self) -> Option<Action> {
        match self.accessible.take_press()? {
            Press::Action(action) => self
                .scene
                .hits
                .iter()
                .any(|hit| hit.action == action)
                .then_some(action),
            Press::Window => None,
        }
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.hwnd.0 as usize == wparam.0
    }

    pub(crate) fn has_moving_reels(&self) -> bool {
        self.visual.has_moving_reels()
    }

    pub(crate) fn move_reels(&mut self, glass: &Glass) {
        self.visual.reels().go_on(glass);
    }

    fn set_name(&self, name: &str) {
        if self.accessible.set_name(name) {
            // SAFETY: `hwnd` is a window owned by this thread and the text is copied during the
            // call.
            let _set = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(name)) };
        }
    }

    fn draw(&mut self, glass: &Glass) -> Result<()> {
        let marked = self.marked();
        self.visual.draw(glass, &self.scene, marked, self.dpi)
    }

    fn marked(&self) -> Marked {
        let hovered = self
            .hovered
            .and_then(|hit| self.scene.hits.get(hit))
            .filter(|hit| hit.action.lights_up());
        Marked {
            hovered: hovered.map(|hit| hit.area),
            ..Marked::default()
        }
    }

    fn hit_at(&self, client: (i32, i32)) -> Option<usize> {
        let point = self.to_scene(client);
        let mut hits = self.scene.hits.iter();
        hits.position(|hit| hit.area.contains(point))
    }

    fn to_scene(&self, (x, y): (i32, i32)) -> Point {
        let scale = scale_of(self.dpi);
        let (left, top) = self.corner();
        Point {
            x: (to_f32(x) - left) / scale,
            y: (to_f32(y) - top) / scale,
        }
    }

    fn corner(&self) -> (f32, f32) {
        let scale = scale_of(self.dpi);
        let margin = (MARGIN_DIPS * scale).round();
        let height = (self.scene.size.height * scale).ceil();
        (margin, to_f32(self.window_height) - margin - height)
    }

    fn source(&self) -> Vector2 {
        let rect = self.rect();
        Vector2::new(
            to_f32(self.anchor.middle() - rect.left),
            to_f32(self.window_height + self.anchor.band.top - rect.bottom),
        )
    }

    fn rect(&self) -> Rect {
        let Size { width, height } = self.scene.size;
        let rect = window_rect(width, height, &self.anchor, self.dpi);
        let above = (self.scene.rises() - MARGIN_DIPS).max(0.0) * scale_of(self.dpi);
        Rect {
            top: rect.top - whole_pixels(above.ceil()),
            ..rect
        }
    }

    fn place(&mut self) -> Result<()> {
        let mut rect = self.rect();
        if self.visual.is_turning() {
            rect.top = rect.top.min(rect.bottom - self.window_height);
        }
        self.window_height = rect.height();
        self.accessible.place(self.corner(), scale_of(self.dpi));
        self.leave_out_what_is_empty(rect.height());
        let (after, flags) = stacking::show_in_front();
        // SAFETY: `hwnd` is a window owned by this thread.
        unsafe {
            SetWindowPos(
                self.hwnd,
                after,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                flags,
            )
        }
    }

    fn on_window(&self, area: Area) -> Rect {
        let scale = scale_of(self.dpi);
        let (left, top) = self.corner();
        Rect {
            left: whole_pixels((left + area.left * scale).floor()),
            top: whole_pixels((top + area.top * scale).floor()),
            right: whole_pixels((left + (area.left + area.width) * scale).ceil()),
            bottom: whole_pixels((top + (area.top + area.height) * scale).ceil()),
        }
    }

    /// The clicks around the card belong to the window behind it.
    fn leave_out_what_is_empty(&self, height: i32) {
        let Size {
            width,
            height: tall,
        } = self.scene.size;
        let mut glass = self.on_window(Area::new(0.0, 0.0, width, tall));
        let turning = self.visual.is_turning();
        if turning {
            glass.top = 0;
        }
        let whole = rect_region(glass);
        for reel in &self.scene.reels {
            let mut figure = self.on_window(reel.area);
            if turning {
                figure.top = 0;
                figure.bottom = height;
            }
            let part = rect_region(figure);
            // SAFETY: both regions are live and `whole` can hold the result.
            let _joined = unsafe { CombineRgn(Some(whole), Some(whole), Some(part), RGN_OR) };
            delete(part);
        }
        // SAFETY: `hwnd` is a window owned by this thread; on success the system owns `whole`.
        let applied = unsafe { SetWindowRgn(self.hwnd, Some(whole), true) };
        if applied == 0 {
            delete(whole);
        }
    }
}

impl Drop for RequestCard {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread; destroying a dead handle only fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn whole_size(scene: &Scene) -> Size {
    Size {
        height: scene.size.height + scene.rises(),
        ..scene.size
    }
}

fn same(first: f32, second: f32) -> bool {
    (first - second).abs() < f32::EPSILON
}

fn rect_region(rect: Rect) -> HRGN {
    // SAFETY: CreateRectRgn only allocates a region from plain coordinates.
    unsafe { CreateRectRgn(rect.left, rect.top, rect.right, rect.bottom) }
}

fn delete(region: HRGN) {
    // SAFETY: the region was created here and no window has taken it.
    let _deleted = unsafe { DeleteObject(region.into()) };
}
