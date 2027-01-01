use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub(crate) const WM_FOREGROUND_CHANGED: u32 = WM_APP + 3;
pub(crate) const WM_PANEL_CLOSE: u32 = WM_APP + 4;
pub(crate) const WM_PANEL_HOVER: u32 = WM_APP + 5;
pub(crate) const WM_PANEL_CLICK: u32 = WM_APP + 6;
pub(crate) const WM_PILL_CLICK: u32 = WM_APP + 7;
pub(crate) const WM_PANEL_KEY: u32 = WM_APP + 8;
pub(crate) const WM_PILL_MENU: u32 = WM_APP + 9;
pub(crate) const WM_TASKBAR_SHOWN: u32 = WM_APP + 10;
pub(crate) const WM_DOCK_CHANGED: u32 = WM_APP + 11;
pub(crate) const WM_PILL_HOVER: u32 = WM_APP + 12;
pub(crate) const WM_WINDOW_MOVED: u32 = WM_APP + 13;
pub(crate) const WM_PILL_MIDDLE: u32 = WM_APP + 14;
pub(crate) const WM_BAND_CLICK: u32 = WM_APP + 15;
pub(crate) const WM_EDGE_TOUCHED: u32 = WM_APP + 16;
pub(crate) const WM_TASKBAR_MOVED: u32 = WM_APP + 17;
pub(crate) const WM_BAND_MENU: u32 = WM_APP + 18;
pub(crate) const WM_OPEN_SETTINGS: u32 = WM_APP + 19;
pub(crate) const WM_PILL_PRESS: u32 = WM_APP + 20;
pub(crate) const WM_PILL_CAPTURE_LOST: u32 = WM_APP + 21;
pub(crate) const WM_PANEL_MENU: u32 = WM_APP + 22;
pub(crate) const WM_ACCESSIBLE_PRESS: u32 = WM_APP + 23;
pub(crate) const WM_ACCESSIBLE_FOCUS: u32 = WM_APP + 24;
pub(crate) const WM_PANEL_PRESS: u32 = WM_APP + 25;
pub(crate) const WM_PANEL_CAPTURE_LOST: u32 = WM_APP + 26;
pub(crate) const WM_PANEL_WHEEL: u32 = WM_APP + 27;
pub(crate) const WM_PILL_WHEEL: u32 = WM_APP + 28;
pub(crate) const WM_PANEL_CHARACTER: u32 = WM_APP + 29;
pub(crate) const WM_CLOCK_CHANGED: u32 = WM_APP + 30;
pub(crate) const WM_PASTED: u32 = WM_APP + 31;
pub(crate) const WM_FRAME: u32 = WM_APP + 32;
pub(crate) const WM_CARET_ANSWER: u32 = WM_APP + 33;
pub(crate) const WM_EXPLORER_ANSWER: u32 = WM_APP + 34;

thread_local! {
    static CONTROL: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(crate) fn remember(control: HWND) {
    CONTROL.with(|cell| cell.set(Some(control)));
}

pub(crate) fn post(message: u32, wparam: WPARAM, lparam: LPARAM) {
    let Some(control) = CONTROL.with(Cell::get) else {
        return;
    };
    // SAFETY: these messages carry window handles or packed coordinates by value, never pointers.
    let _posted = unsafe { PostMessageW(Some(control), message, wparam, lparam) };
}
