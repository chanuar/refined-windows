use windows::Win32::Foundation::{COLORREF, HANDLE, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GetPropW, GetWindowLongPtrW, IsWindowVisible, LWA_ALPHA, RemovePropW,
    SetLayeredWindowAttributes, SetPropW, SetWindowLongPtrW, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};
use windows::core::{PCWSTR, w};

use crate::taskbar::windows_taskbar_comes_back;

const WINDOW_CLASS: PCWSTR = w!("TopLevelWindowForOverflowXamlIsland");
const VEILED: PCWSTR = w!("RefinedWindows.Veiled");
const VEIL_STYLES: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0).cast_signed() as isize;
const INVISIBLE: u8 = 0;
const OPAQUE: u8 = u8::MAX;

/// The window where Windows keeps the tray icons that are not on its taskbar.
pub fn hidden_icons_window() -> Option<HWND> {
    // SAFETY: the class name is static and no window name is given.
    unsafe { FindWindowW(WINDOW_CLASS, None) }.ok()
}

/// Its icons only answer while it is open, so it opens without being seen. The mark on the
/// window lets any process undo this, also after the one that did it has ended. The Windows
/// taskbar may come back meanwhile on another thread, so that is checked before and after.
pub fn veil_hidden_icons() {
    if windows_taskbar_comes_back() {
        return;
    }
    if let Some(window) = hidden_icons_window() {
        veil(window);
        if windows_taskbar_comes_back() {
            unveil(window);
        }
    }
}

pub(crate) fn hidden_icons_open() -> bool {
    // SAFETY: IsWindowVisible only reads from the handle.
    hidden_icons_window().is_some_and(|window| unsafe { IsWindowVisible(window) }.as_bool())
}

pub(crate) fn reveal_hidden_icons() {
    if let Some(window) = hidden_icons_window() {
        reveal(window);
    }
}

fn veil(window: HWND) {
    let styles = styles_of(window);
    if styles & VEIL_STYLES != 0 {
        return;
    }
    // SAFETY: the name is static and the value is only a flag; a stale handle makes it fail.
    if unsafe { SetPropW(window, VEILED, Some(HANDLE(std::ptr::dangling_mut()))) }.is_err() {
        return;
    }
    set_styles(window, styles | VEIL_STYLES);
    set_opacity(window, INVISIBLE);
}

fn reveal(window: HWND) {
    // SAFETY: the name is static; a stale handle returns nothing.
    if unsafe { GetPropW(window, VEILED) }.is_invalid() {
        return;
    }
    unveil(window);
}

fn unveil(window: HWND) {
    set_opacity(window, OPAQUE);
    set_styles(window, styles_of(window) & !VEIL_STYLES);
    // SAFETY: the name is static; a stale handle makes it fail.
    let _mark = unsafe { RemovePropW(window, VEILED) };
}

fn styles_of(window: HWND) -> isize {
    // SAFETY: GetWindowLongPtrW only reads from the handle.
    unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) }
}

fn set_styles(window: HWND, styles: isize) {
    // SAFETY: extended styles hold no pointers; a stale handle makes the call fail.
    unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, styles) };
}

fn set_opacity(window: HWND, opacity: u8) {
    // SAFETY: this only changes how the window is composed; a stale handle makes it fail.
    let _set = unsafe { SetLayeredWindowAttributes(window, COLORREF(0), opacity, LWA_ALPHA) };
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetLayeredWindowAttributes,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, WINDOW_EX_STYLE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::*;

    struct TestWindow(HWND);

    impl TestWindow {
        fn new(style: WINDOW_EX_STYLE) -> Self {
            // SAFETY: the class belongs to Windows and the window is never shown.
            let window = unsafe {
                CreateWindowExW(
                    style,
                    w!("Static"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None,
                    None,
                    None,
                )
            };
            Self(window.expect("a window for the test"))
        }

        fn opacity(&self) -> Option<u8> {
            let mut opacity = 0;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
            // SAFETY: both pointers are valid for the call.
            unsafe {
                GetLayeredWindowAttributes(
                    self.0,
                    None,
                    Some(&raw mut opacity),
                    Some(&raw mut flags),
                )
            }
            .ok()?;
            Some(opacity)
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: the window belongs to this thread and is not used afterwards.
            let _destroyed = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn a_veiled_window_is_invisible_and_comes_back_as_it_was() {
        let window = TestWindow::new(WS_EX_TOOLWINDOW);
        let before = styles_of(window.0);
        veil(window.0);
        assert_eq!(window.opacity(), Some(INVISIBLE));
        assert_eq!(styles_of(window.0), before | VEIL_STYLES);
        veil(window.0);
        reveal(window.0);
        assert_eq!(styles_of(window.0), before);
        assert_eq!(window.opacity(), None);
    }

    #[test]
    fn a_window_that_was_already_layered_is_left_alone() {
        let window = TestWindow::new(WS_EX_LAYERED);
        let before = styles_of(window.0);
        veil(window.0);
        reveal(window.0);
        assert_eq!(styles_of(window.0), before);
    }
}
