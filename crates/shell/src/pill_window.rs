use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST, IsWindow, MA_NOACTIVATE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    SetWindowTextW, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use refined_windows_core::dock_drag::Arrangement;
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Area, Point};
use refined_windows_core::tile::Tile;

use crate::accessibility::{self, Accessible, Kind, Press};
use crate::appearance::Look;
use crate::control::{
    self, WM_PILL_CAPTURE_LOST, WM_PILL_CLICK, WM_PILL_HOVER, WM_PILL_MENU, WM_PILL_MIDDLE,
    WM_PILL_PRESS,
};
use crate::glass::{Glass, Highlight, PillShape, PillVisual, STANDARD_DPI, to_f32};
use crate::presenter::PillView;
use crate::shell::whole_pixels;
use crate::slide::Slide;
use crate::win32::{WM_MOUSELEAVE, register_class, release_capture, track_leave};

fn scale_of(dpi: Dpi) -> f32 {
    f32::from(u16::try_from(dpi.value()).unwrap_or(u16::MAX)) / STANDARD_DPI
}

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Pill");
const HIGHLIGHT_INSET_DIPS: f32 = 3.0;
const HIGHLIGHT_RADIUS_DIPS: f32 = 6.0;
const CAPSULE_MAX_HEIGHT_DIPS: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Placement {
    rect: Rect,
    dpi: Dpi,
}

pub(crate) struct PillWindow {
    accessible: Accessible,
    visual: PillVisual,
    hwnd: HWND,
    shown_at: Option<Placement>,
    visible: bool,
    drawn_at: Option<Placement>,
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
        // SAFETY: the class is registered by `register`, every pointer argument is null or static,
        // and owning the window by the taskbar keeps it above the taskbar in z-order.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(taskbar),
                None,
                Some(instance),
                None,
            )
        }?;
        let created = Self::prepare(hwnd, glass, kind);
        if created.is_err() {
            // SAFETY: the window was just created by this thread and nothing else refers to it.
            let _destroyed = unsafe { DestroyWindow(hwnd) };
        }
        created
    }

    fn prepare(hwnd: HWND, glass: &Glass, kind: Kind) -> Result<Self> {
        set_window_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND)?;
        set_window_attribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &BOOL::from(true))?;
        let visual = PillVisual::new(glass, hwnd)?;
        Ok(Self {
            accessible: Accessible::new(hwnd, kind),
            visual,
            hwnd,
            shown_at: None,
            visible: false,
            drawn_at: None,
            pointer: None,
        })
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.visual.apply_look(glass, look)
    }

    pub(crate) fn show_at(&mut self, glass: &Glass, rect: Rect, dpi: Dpi) {
        let placement = Placement { rect, dpi };
        if self.shown_at == Some(placement) && self.drawn_at.is_some() {
            return;
        }
        self.redraw_if_needed(glass, placement);
        // SAFETY: `hwnd` is a window owned by this thread.
        let moved = unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        self.shown_at = moved.is_ok().then_some(placement);
        self.visible |= moved.is_ok();
        if let Some(origin) = self.scene_origin() {
            self.accessible.place(origin, scale_of(dpi));
        }
        if self.pointer.is_some() {
            self.show_hover(glass);
        }
    }

    pub(crate) fn set_opacity(&self, opacity: f32) {
        self.visual.set_opacity(opacity);
    }

    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        self.pointer = client;
        self.show_hover(glass);
    }

    pub(crate) fn tiles(&self) -> &[Tile] {
        self.visual.scene().map_or(&[], |scene| &scene.tiles)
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
        } else {
            let highlight = self.pointer.and_then(|client| self.highlight_at(client));
            self.visual.highlight(highlight);
        }
        let layers = self
            .pointer
            .map_or_default(|client| self.hover_layers_at(client));
        if self.visual.set_hovered_layers(layers)
            && let Some(drawn) = self.drawn_at
        {
            let _redrawn = self.visual.redraw(
                glass,
                drawn.rect.width(),
                drawn.rect.height(),
                drawn.dpi.value(),
            );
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
        let placement = self.shown_at?;
        let point = self.scene_point(client)?;
        let scene = self.visual.scene()?;
        let (area, radius) = if scene.hits.is_empty() {
            let whole = Area::new(0.0, 0.0, scene.size.width, scene.size.height);
            let inside = point.x >= 0.0
                && point.y >= 0.0
                && point.x < scene.size.width
                && point.y < scene.size.height;
            let corner = self.visual.shape().corner_dips(scene.size.height);
            (inside.then_some(whole)?, corner.max(HIGHLIGHT_RADIUS_DIPS))
        } else {
            let area = scene.outermost_hit(point)?.area;
            (area, highlight_radius(area))
        };
        let (origin_x, origin_y) = self.scene_origin()?;
        let scale = scale_of(placement.dpi);
        Some(Highlight {
            left: (origin_x + (area.left + HIGHLIGHT_INSET_DIPS) * scale).round(),
            top: (origin_y + (area.top + HIGHLIGHT_INSET_DIPS) * scale).round(),
            width: ((area.width - HIGHLIGHT_INSET_DIPS * 2.0) * scale).round(),
            height: ((area.height - HIGHLIGHT_INSET_DIPS * 2.0) * scale).round(),
            radius: (radius - HIGHLIGHT_INSET_DIPS).max(0.0) * scale,
        })
    }

    fn redraw_if_needed(&mut self, glass: &Glass, placement: Placement) {
        let same_size = self.drawn_at.is_some_and(|drawn| {
            drawn.dpi == placement.dpi
                && drawn.rect.width() == placement.rect.width()
                && drawn.rect.height() == placement.rect.height()
        });
        if same_size {
            return;
        }
        let rect = placement.rect;
        let drawn = self
            .visual
            .resize(glass, rect.width(), rect.height(), placement.dpi.value());
        self.drawn_at = drawn.is_ok().then_some(placement);
    }

    pub(crate) fn slide(&self, glass: &Glass, distance: f32, direction: Slide, animate: bool) {
        self.visual.slide(glass, distance, direction, animate);
    }

    pub(crate) fn set_shape(&mut self, shape: PillShape) -> Result<()> {
        self.drawn_at = None;
        self.shown_at = None;
        self.visual.set_shape(shape)
    }

    pub(crate) const fn invalidate(&mut self) {
        self.drawn_at = None;
        self.shown_at = None;
    }

    pub(crate) fn set_view(&mut self, view: Option<&PillView>) {
        self.visual.set_scene(view.map(|view| view.scene.clone()));
        self.drawn_at = None;
        self.shown_at = None;
        let name = view.map_or("", |view| view.name.as_str());
        set_accessible_name(self.hwnd, name);
        self.accessible.set_name(name);
        self.accessible.describe(self.visual.scene());
    }

    pub(crate) fn pressed_by_screen_reader(&self) -> Option<Press> {
        self.accessible.take_press()
    }

    pub(crate) fn center_of(&self, action: &Action) -> Option<(i32, i32)> {
        let hits = &self.visual.scene()?.hits;
        let area = hits.iter().find(|hit| hit.action == *action)?.area;
        let (origin_x, origin_y) = self.scene_origin()?;
        let scale = scale_of(self.shown_at?.dpi);
        Some((
            whole_pixels(origin_x + (area.left + area.width / 2.0) * scale),
            whole_pixels(origin_y + (area.top + area.height / 2.0) * scale),
        ))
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

    pub(crate) fn scene_point(&self, (x, y): (i32, i32)) -> Option<Point> {
        let placement = self.shown_at?;
        let scene = self.visual.scene()?;
        let scale = scale_of(placement.dpi);
        let width = to_f32(placement.rect.width()) / scale;
        let height = to_f32(placement.rect.height()) / scale;
        Some(Point {
            x: to_f32(x) / scale - ((width - scene.size.width) / 2.0).round(),
            y: to_f32(y) / scale - ((height - scene.size.height) / 2.0).round(),
        })
    }

    pub(crate) fn scene_origin(&self) -> Option<(f32, f32)> {
        let placement = self.shown_at?;
        let scene = self.visual.scene()?;
        let scale = scale_of(placement.dpi);
        let width = to_f32(placement.rect.width()) / scale;
        let height = to_f32(placement.rect.height()) / scale;
        Some((
            ((width - scene.size.width) / 2.0).round() * scale,
            ((height - scene.size.height) / 2.0).round() * scale,
        ))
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
        self.visible = false;
        self.pointer = None;
        self.visual.highlight(None);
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

fn left_button_down(keys: WPARAM) -> bool {
    u32::try_from(keys.0).is_ok_and(|keys| keys & MK_LBUTTON.0 != 0)
}

fn highlight_radius(area: Area) -> f32 {
    if area.height <= CAPSULE_MAX_HEIGHT_DIPS {
        area.height.min(area.width) / 2.0
    } else {
        HIGHLIGHT_RADIUS_DIPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_sized_areas_get_a_capsule() {
        let icon = Area::new(0.0, 0.0, 44.0, 40.0);
        assert!((highlight_radius(icon) - 20.0).abs() < 0.01);
    }

    #[test]
    fn larger_areas_keep_small_corners() {
        let card = Area::new(0.0, 0.0, 208.0, 150.0);
        assert!((highlight_radius(card) - HIGHLIGHT_RADIUS_DIPS).abs() < 0.01);
    }
}
