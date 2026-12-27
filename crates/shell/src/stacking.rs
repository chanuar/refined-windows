use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
};

thread_local! {
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// Raising any window of the bar raises the rest with it, over the menu of another program.
pub(crate) fn hold(held: bool) {
    HELD.set(held);
}

pub(crate) fn show_in_front() -> (Option<HWND>, SET_WINDOW_POS_FLAGS) {
    let show = SWP_SHOWWINDOW | SWP_NOACTIVATE;
    if HELD.get() {
        (None, show | SWP_NOZORDER)
    } else {
        (Some(HWND_TOPMOST), show)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_the_windows_is_left_alone_only_while_held() {
        assert_eq!(show_in_front().0, Some(HWND_TOPMOST));
        hold(true);
        let (after, flags) = show_in_front();
        assert_eq!(after, None);
        assert!(flags.contains(SWP_NOZORDER));
        hold(false);
        assert!(!show_in_front().1.contains(SWP_NOZORDER));
    }
}
