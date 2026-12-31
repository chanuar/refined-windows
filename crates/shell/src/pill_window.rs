use std::time::{Duration, Instant};

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindow, MA_NOACTIVATE, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, SetWindowTextW, WM_CAPTURECHANGED,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONUP, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use refined_windows_core::dock_drag::Arrangement;
use refined_windows_core::highlight::{self, RoundedArea};
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Area, Point, Size};
use refined_windows_core::tile::{self, Tile};

use crate::accessibility::{self, Accessible, Kind, Press};
use crate::appearance::Look;
use crate::control::{
    self, WM_PILL_CAPTURE_LOST, WM_PILL_CLICK, WM_PILL_HOVER, WM_PILL_MENU, WM_PILL_MIDDLE,
    WM_PILL_PRESS, WM_PILL_WHEEL,
};
use crate::glass::{
    Fit, Glass, Highlight, PillShape, PillVisual, STANDARD_DPI, centered, to_f32, to_f32_dpi,
};
use crate::panel_visual::animations_enabled;
use crate::presenter::PillView;
use crate::shell::whole_pixels;
use crate::slide::Slide;
use crate::stacking;
use crate::tiles::MAKE_ROOM;
use crate::win32::{
    WM_MOUSELEAVE, left_button_down, packed_wheel, register_class, release_capture, track_leave,
};

pub(crate) fn scale_of(dpi: Dpi) -> f32 {
    to_f32_dpi(dpi.value()) / STANDARD_DPI
}

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Pill");
const AFTER_MOVING: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Placement {
    rect: Rect,
    dpi: Dpi,
}

impl Placement {
    fn has_the_middle_of(self, other: Self) -> bool {
        self.dpi == other.dpi
            && self.rect.left + self.rect.right == other.rect.left + other.rect.right
            && self.rect.top == other.rect.top
            && self.rect.bottom == other.rect.bottom
    }
}

pub(crate) struct PillWindow {
    accessible: Accessible,
    visual: PillVisual,
    hwnd: HWND,
    shown_at: Option<Placement>,
    visible: bool,
    drawn_at: Option<Placement>,
    /// Kept when the content changes, unlike `shown_at`.
    standing: Option<Placement>,
    tiles_change: bool,
    moves_until: Option<Instant>,
    pointer: Option<(i32, i32)>,
}

impl PillWindow {
    pub(crate) fn register(instance: HINSTANCE) -> Result<()> {
        register_class(instance, CLASS_NAME, Some(pill_proc), HBRUSH::default())
    }

    pub(crate) fn create(
        instance: HINSTANCE,
        taskbar: HWND,
        glass: &Glass,
        kind: Kind,
    ) -> Result<Self> {
        let hwnd = create_pill_window(instance, taskbar)?;
        let created = Self::prepare(hwnd, glass, kind);
        if created.is_err() {
            // SAFETY: the window was just created by this thread and nothing else refers to it.
            let _destroyed = unsafe { DestroyWindow(hwnd) };
        }
        created
    }

    fn prepare(hwnd: HWND, glass: &Glass, kind: Kind) -> Result<Self> {
        let_glass_through(hwnd)?;
        let visual = PillVisual::new(glass, hwnd)?;
        Ok(Self {
            accessible: Accessible::new(hwnd, kind),
            visual,
            hwnd,
            shown_at: None,
            visible: false,
            drawn_at: None,
            standing: None,
            tiles_change: false,
            moves_until: None,
            pointer: None,
        })
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.visual.apply_look(glass, look)
    }

    pub(crate) fn show_at(&mut self, glass: &Glass, rect: Rect, dpi: Dpi) {
        let target = Placement { rect, dpi };
        let starts_moving = self.starts_moving(target);
        let placement = self.with_room_to_move(target);
        if self.shown_at == Some(placement) && self.drawn_at.is_some() {
            return;
        }
        self.redraw_if_needed(glass, placement, rect.width(), starts_moving);
        let rect = placement.rect;
        let (after, flags) = stacking::show_in_front();
        // SAFETY: `hwnd` is a window owned by this thread.
        let moved = unsafe {
            SetWindowPos(
                self.hwnd,
                after,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                flags,
            )
        };
        self.shown_at = moved.is_ok().then_some(placement);
        self.standing = self.shown_at;
        self.visible |= moved.is_ok();
        if let Some(origin) = self.scene_origin() {
            self.accessible.place(origin, scale_of(dpi));
        }
        if self.pointer.is_some() {
            self.show_hover(glass);
        }
    }

    fn starts_moving(&mut self, target: Placement) -> bool {
        let starts = std::mem::take(&mut self.tiles_change)
            && self
                .standing
                .is_some_and(|standing| standing.has_the_middle_of(target))
            && animations_enabled();
        if starts {
            self.moves_until = Some(Instant::now() + MAKE_ROOM);
        }
        starts
    }

    /// The window keeps its width until the icons that leave are gone.
    fn with_room_to_move(&mut self, target: Placement) -> Placement {
        let now = Instant::now();
        if self.moves_until.take_if(|until| *until <= now).is_some() {
            self.visual.forget_gone_tiles();
        }
        self.standing
            .filter(|standing| {
                self.moves_until.is_some()
                    && standing.has_the_middle_of(target)
                    && standing.rect.width() > target.rect.width()
            })
            .unwrap_or(target)
    }

    /// How long until the window can take the size of its content.
    pub(crate) fn settles_in(&self) -> Option<Duration> {
        let until = self.moves_until?;
        Some(until.saturating_duration_since(Instant::now()) + AFTER_MOVING)
    }

    pub(crate) fn set_opacity(&self, opacity: f32) {
        self.visual.set_opacity(opacity);
    }

    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        self.pointer = client;
        let point = client.and_then(|client| self.scene_point(client));
        self.visual.look_at(point);
        self.show_hover(glass);
    }

    pub(crate) fn has_moving_reels(&self) -> bool {
        self.shown_at.is_some() && self.visual.has_moving_reels()
    }

    pub(crate) fn move_reels(&self, glass: &Glass) {
        if self.has_moving_reels() {
            self.visual.move_reels(glass);
        }
    }

    pub(crate) fn tiles(&self) -> &[Tile] {
        self.visual.scene().map_or(&[], |scene| &scene.tiles)
    }

    pub(crate) fn press_tile_at(&mut self, glass: &Glass, client: (i32, i32)) {
        let pressed = self
            .scene_point(client)
            .and_then(|point| Some(self.visual.scene()?.tile_at(point)?.id.clone()));
        self.visual.press_tile(glass, pressed.as_deref());
    }

    pub(crate) fn release_tile(&mut self, glass: &Glass) {
        self.visual.press_tile(glass, None);
    }

    pub(crate) fn hop_tile(&mut self, glass: &Glass, id: &str) {
        self.visual.hop_tile(glass, id);
    }

    pub(crate) fn arrange_tiles(&mut self, glass: &Glass, arrangement: &Arrangement) {
        self.visual.arrange_tiles(glass, arrangement);
    }

    pub(crate) fn return_tiles(&mut self, glass: &Glass) {
        self.visual.return_tiles(glass);
    }

    pub(crate) fn pointer_inside(&self) -> Option<(i32, i32)> {
        self.pointer.filter(|&client| self.contains(client))
    }

    pub(crate) fn contains(&self, (x, y): (i32, i32)) -> bool {
        self.shown_rect()
            .is_some_and(|rect| (0..rect.width()).contains(&x) && (0..rect.height()).contains(&y))
    }

    fn show_hover(&mut self, glass: &Glass) {
        if self.visual.has_tiles() {
            self.show_tile_hover(glass);
        } else if self.visual.shape() != PillShape::Loose {
            let highlight = self.pointer.and_then(|client| self.highlight_at(client));
            self.visual.highlight(glass, highlight);
        }
        let layers = self
            .pointer
            .map_or_default(|client| self.hover_layers_at(client));
        if self.visual.set_hovered_layers(layers)
            && let Some(drawn) = self.drawn_at
        {
            let _redrawn = self.visual.redraw(glass, drawn.dpi);
        }
    }

    fn show_tile_hover(&mut self, glass: &Glass) {
        let point = self.pointer.and_then(|client| self.scene_point(client));
        self.visual.hover_tile(glass, point);
        let target = self
            .pointer
            .map(|(x, y)| Vector2::new(to_f32(x), to_f32(y)));
        self.visual.aim_light(glass, target);
    }

    fn hover_layers_at(&self, client: (i32, i32)) -> Vec<usize> {
        let Some(point) = self.scene_point(client) else {
            return Vec::new();
        };
        self.visual
            .scene()
            .map_or_default(|scene| scene.hover_layers_at(point))
    }

    fn highlight_at(&self, client: (i32, i32)) -> Option<Highlight> {
        let ground = self.ground()?;
        let lit = highlight::highlight_at(
            self.visual.scene()?,
            ground.origin,
            ground.window,
            self.visual.shape().glass(),
            ground.to_dips(client),
        )?;
        Some(on_pixels(lit, ground.scale))
    }

    fn redraw_if_needed(
        &mut self,
        glass: &Glass,
        placement: Placement,
        pill_width: i32,
        moving: bool,
    ) {
        let same_size = self.drawn_at.is_some_and(|drawn| {
            drawn.dpi == placement.dpi
                && drawn.rect.width() == placement.rect.width()
                && drawn.rect.height() == placement.rect.height()
        });
        if same_size {
            return;
        }
        let fit = Fit {
            window_width: placement.rect.width(),
            pill_width,
            height: placement.rect.height(),
            dpi: placement.dpi,
            moving,
        };
        let drawn = self.visual.resize(glass, fit);
        self.drawn_at = drawn.is_ok().then_some(placement);
    }

    pub(crate) fn slide(&self, glass: &Glass, distance: f32, direction: Slide, animate: bool) {
        self.visual.slide(glass, distance, direction, animate);
    }

    pub(crate) fn set_shape(&mut self, shape: PillShape) -> Result<()> {
        self.drawn_at = None;
        self.shown_at = None;
        self.standing = None;
        self.visual.set_shape(shape)
    }

    pub(crate) const fn invalidate(&mut self) {
        self.drawn_at = None;
        self.shown_at = None;
    }

    /// Only a pill in sight that keeps its size can stay where it is.
    pub(crate) fn redraw_in_place(&mut self, glass: &Glass, view: &PillView) -> bool {
        let Some(Placement { dpi, .. }) = self.shown_at.filter(|_| self.drawn_at.is_some()) else {
            return false;
        };
        let keeps_size = self.visual.scene().is_some_and(|scene| {
            scene.size == view.scene.size && scene.tiles.is_empty() && view.scene.tiles.is_empty()
        });
        if !keeps_size {
            return false;
        }
        self.take_view(Some(view));
        if self.visual.redraw(glass, dpi).is_err() {
            return false;
        }
        if self.pointer.is_some() {
            self.show_hover(glass);
        }
        true
    }

    pub(crate) fn set_view(&mut self, view: Option<&PillView>) {
        self.take_view(view);
        self.invalidate();
    }

    fn take_view(&mut self, view: Option<&PillView>) {
        let tiles = view.map_or(&[][..], |view| &view.scene.tiles);
        self.tiles_change |= !tile::same_places(self.tiles(), tiles);
        self.visual.set_scene(view.map(|view| view.scene.clone()));
        let name = view.map_or("", |view| view.name.as_str());
        set_accessible_name(self.hwnd, name);
        self.accessible.set_name(name);
        self.accessible.describe(self.visual.scene());
    }

    pub(crate) fn pressed_by_screen_reader(&self) -> Option<Press> {
        self.accessible.take_press()
    }

    pub(crate) fn center_of(&self, action: &Action) -> Option<(i32, i32)> {
        let place = self.place_of(action)?;
        Some((place.center_x(), place.top + place.height() / 2))
    }

    /// Where the control that does this is in the window.
    fn place_of(&self, action: &Action) -> Option<Rect> {
        let hits = &self.visual.scene()?.hits;
        let area = hits.iter().find(|hit| hit.action == *action)?.area;
        let (origin_x, origin_y) = self.scene_origin()?;
        let scale = scale_of(self.shown_at?.dpi);
        Some(Rect {
            left: whole_pixels(origin_x + area.left * scale),
            top: whole_pixels(origin_y + area.top * scale),
            right: whole_pixels(origin_x + (area.left + area.width) * scale),
            bottom: whole_pixels(origin_y + (area.top + area.height) * scale),
        })
    }

    pub(crate) fn place_on_screen(&self, action: &Action) -> Option<Rect> {
        let window = self.shown_rect()?;
        let place = self.place_of(action)?;
        Some(Rect {
            left: window.left + place.left,
            top: window.top + place.top,
            right: window.left + place.right,
            bottom: window.top + place.bottom,
        })
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.hwnd.0 as usize == wparam.0
    }

    pub(crate) fn action_at(&self, client: (i32, i32)) -> Option<Action> {
        let point = self.scene_point(client)?;
        let scene = self.visual.scene()?;
        scene.hit(point).map(|hit| hit.action.clone())
    }

    pub(crate) fn slot_at(&self, point: Point) -> Option<Area> {
        self.visual.scene()?.tile_at(point).map(|tile| tile.area)
    }

    pub(crate) fn scene_point(&self, client: (i32, i32)) -> Option<Point> {
        let ground = self.ground()?;
        Some(highlight::point_in_scene(
            self.visual.scene()?,
            ground.origin,
            ground.window,
            ground.to_dips(client),
        ))
    }

    pub(crate) fn scene_origin(&self) -> Option<(f32, f32)> {
        let Ground { origin, scale, .. } = self.ground()?;
        Some((origin.x * scale, origin.y * scale))
    }

    fn ground(&self) -> Option<Ground> {
        let placement = self.shown_at?;
        let scene = self.visual.scene()?;
        let scale = scale_of(placement.dpi);
        let window = Size {
            width: to_f32(placement.rect.width()) / scale,
            height: to_f32(placement.rect.height()) / scale,
        };
        Some(Ground {
            origin: centered(scene, window.width, window.height),
            window,
            scale,
        })
    }

    pub(crate) const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn shown_rect(&self) -> Option<Rect> {
        self.shown_at.map(|placement| placement.rect)
    }

    pub(crate) fn is_alive(&self) -> bool {
        // SAFETY: IsWindow only checks the handle; the system destroys owned windows with the taskbar.
        unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
    }

    pub(crate) fn hide(&mut self) {
        if !self.visible {
            return;
        }
        // SAFETY: `hwnd` is a window owned by this thread.
        let _hidden = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW,
            )
        };
        self.shown_at = None;
        self.standing = None;
        self.moves_until = None;
        self.visible = false;
        self.pointer = None;
        self.visual.darken();
        self.visual.rest_tiles();
        if self.visual.set_hovered_layers(Vec::new()) {
            self.drawn_at = None;
        }
    }
}

impl Drop for PillWindow {
    fn drop(&mut self) {
        if self.is_alive() {
            // SAFETY: the window was created by this thread and is still alive.
            let _destroyed = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

/// A window that never takes the keyboard and tells the bar about the pointer.
pub(crate) fn create_pill_window(instance: HINSTANCE, owner: HWND) -> Result<HWND> {
    // SAFETY: the class is registered by `register`, every pointer argument is null or static,
    // and owning the window by the taskbar keeps it above the taskbar in z-order.
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            CLASS_NAME,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }
}

pub(crate) fn let_glass_through(hwnd: HWND) -> Result<()> {
    set_window_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND)?;
    set_window_attribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &BOOL::from(true))
}

fn set_accessible_name(hwnd: HWND, label: &str) {
    // SAFETY: `hwnd` is a window owned by this thread and the text is copied during the call.
    let _set = unsafe { SetWindowTextW(hwnd, &HSTRING::from(label)) };
}

pub(crate) fn set_window_attribute<T>(
    hwnd: HWND,
    attribute: DWMWINDOWATTRIBUTE,
    value: &T,
) -> Result<()> {
    // SAFETY: `value` points to a live value of the type DWM expects for `attribute`, and its
    // exact size is passed.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            std::ptr::from_ref(value).cast(),
            u32::try_from(size_of::<T>())?,
        )
    }
}

extern "system" fn pill_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(answer) = accessibility::answer(hwnd, message, wparam, lparam) {
        return answer;
    }
    if message == WM_MOUSEACTIVATE {
        return LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default());
    }
    if message == WM_MBUTTONUP {
        control::post(WM_PILL_MIDDLE, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    if message == WM_MOUSEWHEEL {
        let packed = packed_wheel(hwnd, wparam, lparam);
        control::post(WM_PILL_WHEEL, WPARAM(hwnd.0 as usize), packed);
        return LRESULT(0);
    }
    if message == WM_RBUTTONUP {
        control::post(WM_PILL_MENU, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    if message == WM_LBUTTONDOWN {
        control::post(WM_PILL_PRESS, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    if message == WM_CAPTURECHANGED {
        control::post(WM_PILL_CAPTURE_LOST, WPARAM(hwnd.0 as usize), LPARAM(0));
        return LRESULT(0);
    }
    if message == WM_MOUSEMOVE {
        if !left_button_down(wparam) {
            release_capture(hwnd);
        }
        track_leave(hwnd);
        control::post(WM_PILL_HOVER, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    if message == WM_MOUSELEAVE {
        control::post(WM_PILL_HOVER, WPARAM(hwnd.0 as usize), LPARAM(-1));
        return LRESULT(0);
    }
    if message == WM_LBUTTONUP {
        control::post(WM_PILL_CLICK, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

struct Ground {
    origin: Point,
    window: Size,
    scale: f32,
}

impl Ground {
    fn to_dips(&self, (x, y): (i32, i32)) -> Point {
        Point {
            x: to_f32(x) / self.scale,
            y: to_f32(y) / self.scale,
        }
    }
}

fn on_pixels(lit: RoundedArea, scale: f32) -> Highlight {
    let edge = |dips: f32| (dips * scale).round();
    let (left, top) = (edge(lit.area.left), edge(lit.area.top));
    Highlight {
        left,
        top,
        width: edge(lit.area.left + lit.area.width) - left,
        height: edge(lit.area.top + lit.area.height) - top,
        radius: lit.radius * scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_land_on_whole_pixels_and_reach_the_edge_of_the_window() {
        let window = RoundedArea {
            area: Area::new(0.0, 0.0, 170.0 / 1.25, 53.0 / 1.25),
            radius: 53.0 / 2.5,
        };
        let lit = on_pixels(window, 1.25);
        assert_eq!((lit.left, lit.top), (0.0, 0.0));
        assert_eq!((lit.width, lit.height), (170.0, 53.0));
        assert!((lit.radius - 26.5).abs() < 0.01);
    }
}
