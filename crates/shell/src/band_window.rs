use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, Compositor, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, MA_NOACTIVATE, SWP_HIDEWINDOW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, Interface, PCWSTR, Result, w};

use refined_windows_core::layout::{Dpi, Rect};

use crate::appearance::Look;
use crate::control::{self, WM_BAND_CLICK, WM_BAND_MENU, WM_PILL_HOVER};
use crate::fade::Fade;
use crate::glass::{Glass, STANDARD_DPI, filling_sprite, to_f32};
use crate::pill_window::{PillWindow, set_window_attribute};
use crate::pointer_light::PointerLight;
use crate::slide::{Slide, slide};
use crate::stacking;
use crate::win32::{WM_MOUSELEAVE, register_class, track_leave};

pub(crate) const CLASS_NAME: PCWSTR = w!("RefinedWindows.Band");
const DIVIDER_HEIGHT: f32 = 24.0;

#[derive(Clone, PartialEq, Eq)]
struct Layout {
    rect: Rect,
    dpi: Dpi,
    dividers: Vec<i32>,
}

pub(crate) struct BandWindow {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    edge: SpriteVisual,
    edge_shadow: SpriteVisual,
    light: PointerLight,
    dividers: ContainerVisual,
    shown: Option<Layout>,
    fade: Option<Fade>,
}

impl BandWindow {
    pub(crate) fn register(instance: HINSTANCE) -> Result<()> {
        register_class(instance, CLASS_NAME, Some(band_proc), HBRUSH::default())
    }

    pub(crate) fn create(instance: HINSTANCE, glass: &Glass) -> Result<Self> {
        // SAFETY: the class is registered by `register` and every pointer argument is null or
        // static.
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
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        let created = Self::prepare(hwnd, glass);
        if created.is_err() {
            // SAFETY: the window was just created by this thread and nothing else refers to it.
            let _destroyed = unsafe { DestroyWindow(hwnd) };
        }
        created
    }

    fn prepare(hwnd: HWND, glass: &Glass) -> Result<Self> {
        set_window_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND)?;
        set_window_attribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &BOOL::from(true))?;
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: `hwnd` is a live window owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true) }?;
        let compositor = &glass.compositor;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        target.SetRoot(&root)?;

        let backdrop = filling_sprite(compositor)?;
        let tint = filling_sprite(compositor)?;
        tint.SetBrush(&glass.tint)?;
        let edge = line_across(compositor, &glass.edge)?;
        let edge_shadow = line_across(compositor, &glass.edge_shadow)?;
        let light = PointerLight::along_edges(glass)?;
        let dividers = compositor.CreateContainerVisual()?;
        dividers.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;

        let children = root.Children()?;
        children.InsertAtTop(&backdrop)?;
        children.InsertAtTop(&tint)?;
        children.InsertAtTop(&edge_shadow)?;
        children.InsertAtTop(&edge)?;
        children.InsertAtTop(light.visual())?;
        children.InsertAtTop(&dividers)?;
        Ok(Self {
            hwnd,
            _target: target,
            root,
            backdrop,
            tint,
            edge,
            edge_shadow,
            light,
            dividers,
            shown: None,
            fade: None,
        })
    }

    pub(crate) const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn sent(&self, sender: WPARAM) -> bool {
        self.hwnd.0 as usize == sender.0
    }

    pub(crate) fn placement(&self) -> Option<(Rect, Dpi)> {
        self.shown.as_ref().map(|layout| (layout.rect, layout.dpi))
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        match look {
            Look::Glass => self.backdrop.SetBrush(&glass.blurred_backdrop)?,
            Look::Solid => self.backdrop.SetBrush(&glass.solid_fill)?,
        }
        self.tint.SetIsVisible(look == Look::Glass)
    }

    pub(crate) fn point_under(&self, pill: &PillWindow, client: (i32, i32)) -> Option<Vector2> {
        let band = self.shown.as_ref()?.rect;
        let pill = pill.shown_rect()?;
        Some(Vector2::new(
            to_f32(pill.left - band.left + client.0),
            to_f32(pill.top - band.top + client.1),
        ))
    }

    pub(crate) fn aim_light(&mut self, glass: &Glass, target: Option<Vector2>) {
        let _aimed = self.light.aim(glass, target);
    }

    pub(crate) fn fade(&mut self, shown: bool, animate: bool) {
        if animate {
            let fade = if shown {
                Fade::entering()
            } else {
                Fade::leaving()
            };
            self.fade = Some(match self.fade {
                Some(current) => fade.starting_at(current.opacity_now().0),
                None => fade,
            });
            return;
        }
        self.fade = None;
        let _set = self.root.SetOpacity(if shown { 1.0 } else { 0.0 });
    }

    pub(crate) fn step_fade(&mut self) -> bool {
        let Some(fade) = self.fade else {
            return false;
        };
        let (opacity, finished) = fade.opacity_now();
        let _set = self.root.SetOpacity(opacity);
        if finished {
            self.fade = None;
        }
        !finished
    }

    pub(crate) fn slide(&self, glass: &Glass, distance: f32, direction: Slide, animate: bool) {
        if let Ok(visual) = self.root.cast() {
            let _slid = slide(glass, &visual, distance, direction, animate);
        }
    }

    pub(crate) fn show_at(&mut self, glass: &Glass, rect: Rect, dpi: Dpi, dividers: Vec<i32>) {
        let layout = Layout {
            rect,
            dpi,
            dividers,
        };
        if self.shown.as_ref() == Some(&layout) {
            return;
        }
        if self.draw(glass, &layout).is_err() {
            return;
        }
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
        self.shown = moved.is_ok().then_some(layout);
    }

    fn draw(&mut self, glass: &Glass, layout: &Layout) -> Result<()> {
        let scale = f32::from(u16::try_from(layout.dpi.value()).unwrap_or(u16::MAX)) / STANDARD_DPI;
        let line = scale.round().max(1.0);
        for edge in [&self.edge_shadow, &self.edge] {
            edge.SetSize(Vector2::new(0.0, line))?;
        }
        self.edge.SetOffset(Vector3::new(0.0, line, 0.0))?;
        let height = to_f32(layout.rect.height());
        let size = Vector2::new(to_f32(layout.rect.width()), height);
        self.light.resize(glass, size, scale)?;
        let divider_height = (DIVIDER_HEIGHT * scale).round();
        let top = ((height - divider_height) / 2.0).round();
        let children = self.dividers.Children()?;
        children.RemoveAll()?;
        for &x in &layout.dividers {
            let divider = glass.compositor.CreateSpriteVisual()?;
            divider.SetBrush(&glass.divider)?;
            divider.SetSize(Vector2::new(line, divider_height))?;
            divider.SetOffset(Vector3::new(to_f32(x - layout.rect.left), top, 0.0))?;
            children.InsertAtTop(&divider)?;
        }
        Ok(())
    }

    pub(crate) fn hide(&mut self) {
        if self.shown.is_none() {
            return;
        }
        let _darkened = self.light.darken();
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
        self.shown = None;
    }
}

impl Drop for BandWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread; destroying a dead handle only fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn line_across(compositor: &Compositor, brush: &CompositionColorBrush) -> Result<SpriteVisual> {
    let line = compositor.CreateSpriteVisual()?;
    line.SetRelativeSizeAdjustment(Vector2::new(1.0, 0.0))?;
    line.SetBrush(brush)?;
    Ok(line)
}

extern "system" fn band_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default());
    }
    if message == WM_MOUSEMOVE {
        track_leave(hwnd);
        control::post(WM_PILL_HOVER, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    if message == WM_MOUSELEAVE {
        control::post(WM_PILL_HOVER, WPARAM(hwnd.0 as usize), LPARAM(-1));
        return LRESULT(0);
    }
    if message == WM_LBUTTONDOWN || message == WM_RBUTTONDOWN {
        control::post(WM_BAND_CLICK, WPARAM(0), LPARAM(0));
        return LRESULT(0);
    }
    if message == WM_RBUTTONUP {
        control::post(WM_BAND_MENU, WPARAM(hwnd.0 as usize), lparam);
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
