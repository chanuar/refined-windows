use std::cell::Cell;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EVENT_OBJECT_LOCATIONCHANGE, GetCursorPos,
    GetWindowThreadProcessId, HWND_TOPMOST, MA_NOACTIVATE, OBJID_WINDOW, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::autohide::{AutoHide, Check, Reveal, Surroundings, edge_trigger};
use refined_windows_core::layout::Rect;

use crate::control::{self, WM_EDGE_TOUCHED, WM_TASKBAR_MOVED};
use crate::event_hook::EventHook;
use crate::win32::register_class;

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Edge");
const EDGE_THICKNESS_PX: i32 = 2;

pub(crate) struct BandAutoHide {
    rule: AutoHide,
    trigger: Option<EdgeTrigger>,
}

impl BandAutoHide {
    pub(crate) fn shown(instance: HINSTANCE) -> Self {
        Self {
            rule: AutoHide::shown(),
            trigger: EdgeTrigger::create(instance).ok(),
        }
    }

    pub(crate) fn tucked_away(&self) -> bool {
        self.rule.reveal() == Reveal::Hidden
    }

    pub(crate) fn sliding_out(&self) -> bool {
        self.rule.reveal() == Reveal::Hiding
    }

    pub(crate) fn sent(&self, sender: WPARAM) -> bool {
        self.trigger
            .as_ref()
            .is_some_and(|trigger| trigger.hwnd.0 as usize == sender.0)
    }

    pub(crate) fn wait_at_edge(&mut self, band: Rect) {
        if let Some(trigger) = &mut self.trigger {
            trigger.show_at(edge_trigger(band, EDGE_THICKNESS_PX));
        }
    }

    pub(crate) fn hide_for_fullscreen(&mut self) -> bool {
        let was_in_view = !self.tucked_away();
        self.rule.hide_now();
        self.stop_waiting_at_edge();
        was_in_view
    }

    pub(crate) fn reveal(&mut self, fullscreen: bool) -> bool {
        let revealed = self.rule.pointer_arrived(fullscreen);
        if revealed {
            self.stop_waiting_at_edge();
        }
        revealed
    }

    pub(crate) fn check(&mut self, surroundings: Surroundings) -> Check {
        self.rule.check(surroundings)
    }

    pub(crate) fn slide_finished(&mut self) -> bool {
        self.rule.slide_finished()
    }

    fn stop_waiting_at_edge(&mut self) {
        if let Some(trigger) = &mut self.trigger {
            trigger.hide();
        }
    }
}

pub(crate) fn windows_autohides_taskbar() -> bool {
    let Ok(size) = u32::try_from(size_of::<APPBARDATA>()) else {
        return false;
    };
    let mut data = APPBARDATA {
        cbSize: size,
        ..APPBARDATA::default()
    };
    // SAFETY: `data` is a fully initialised APPBARDATA whose size is in `cbSize`; ABM_GETSTATE
    // only reads it.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut data) };
    u32::try_from(state).is_ok_and(|state| state & ABS_AUTOHIDE == ABS_AUTOHIDE)
}

pub(crate) fn pointer_inside(rect: Rect) -> bool {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer owned by this frame.
    if unsafe { GetCursorPos(&raw mut point) }.is_err() {
        return false;
    }
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}

struct EdgeTrigger {
    hwnd: HWND,
    shown_at: Option<Rect>,
}

pub(crate) fn register_edge_trigger(instance: HINSTANCE) -> Result<()> {
    register_class(instance, CLASS_NAME, Some(edge_proc), HBRUSH::default())
}

impl EdgeTrigger {
    fn create(instance: HINSTANCE) -> Result<Self> {
        // SAFETY: the class is registered by `register_edge_trigger` and every pointer argument is null or
        // static. The window has no composition target, so it draws nothing.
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
        Ok(Self {
            hwnd,
            shown_at: None,
        })
    }

    fn show_at(&mut self, rect: Rect) {
        if self.shown_at == Some(rect) {
            return;
        }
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
        self.shown_at = moved.is_ok().then_some(rect);
    }

    fn hide(&mut self) {
        if self.shown_at.take().is_none() {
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
    }
}

impl Drop for EdgeTrigger {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread; destroying a dead handle only fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}

extern "system" fn edge_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default());
    }
    if message == WM_MOUSEMOVE {
        control::post(WM_EDGE_TOUCHED, WPARAM(hwnd.0 as usize), LPARAM(0));
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed through unchanged from the system.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

thread_local! {
    static FOLLOWED: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(crate) struct TaskbarFollower {
    _hook: EventHook,
}

impl TaskbarFollower {
    pub(crate) fn follow(taskbar: HWND) -> Option<Self> {
        let mut process = 0;
        // SAFETY: `process` is a valid out pointer; a stale handle leaves it at zero.
        unsafe { GetWindowThreadProcessId(taskbar, Some(&raw mut process)) };
        if process == 0 {
            return None;
        }
        let hook =
            EventHook::install(EVENT_OBJECT_LOCATIONCHANGE, process, Some(on_taskbar_moved))?;
        FOLLOWED.with(|followed| followed.set(Some(taskbar)));
        Some(Self { _hook: hook })
    }
}

impl Drop for TaskbarFollower {
    fn drop(&mut self) {
        FOLLOWED.with(|followed| followed.set(None));
    }
}

extern "system" fn on_taskbar_moved(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    let followed = FOLLOWED.with(Cell::get);
    if object == OBJID_WINDOW.0 && child == 0 && followed == Some(window) {
        control::post(WM_TASKBAR_MOVED, WPARAM(0), LPARAM(0));
    }
}
