use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_TIMECHANGE, WM_USER,
};

use crate::control::WM_CLOCK_CHANGED;

struct Message {
    window: HWND,
    id: u32,
    wparam: WPARAM,
    lparam: LPARAM,
}

thread_local! {
    static WAITING: RefCell<Vec<Message>> = const { RefCell::new(Vec::new()) };
}

/// Windows delivers sent messages in the middle of calls to other processes, while the state is
/// in use. The ones that need it wait here until `post_again`.
pub(crate) fn keep(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let kept = match message {
        // WM_DPICHANGED points to a rectangle that is gone later, and both mean the same here.
        WM_DISPLAYCHANGE | WM_DPICHANGED => Message {
            window,
            id: WM_DISPLAYCHANGE,
            wparam: WPARAM(0),
            lparam: LPARAM(0),
        },
        WM_TIMECHANGE => Message {
            window,
            id: WM_CLOCK_CHANGED,
            wparam: WPARAM(0),
            lparam: LPARAM(0),
        },
        WM_HOTKEY | WM_USER.. => Message {
            window,
            id: message,
            wparam,
            lparam,
        },
        _ => return false,
    };
    WAITING.with_borrow_mut(|waiting| waiting.push(kept));
    true
}

pub(crate) fn post_again() {
    for kept in WAITING.take() {
        // SAFETY: only messages that carry handles and numbers by value are kept.
        let _posted = unsafe { PostMessageW(Some(kept.window), kept.id, kept.wparam, kept.lparam) };
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        MSG, PM_REMOVE, PeekMessageW, WM_SETTINGCHANGE, WM_TIMER,
    };

    use super::*;

    const THREAD_QUEUE: HWND = HWND(std::ptr::null_mut());
    const REGISTERED: u32 = 0xC123;

    fn next_message() -> Option<(u32, usize, isize)> {
        let mut message = MSG::default();
        // SAFETY: `message` is a valid out pointer and the queue belongs to this thread.
        unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }
            .as_bool()
            .then_some((message.message, message.wParam.0, message.lParam.0))
    }

    #[test]
    fn kept_messages_come_back_once_and_in_order() {
        assert!(keep(THREAD_QUEUE, REGISTERED, WPARAM(1), LPARAM(2)));
        assert!(keep(THREAD_QUEUE, WM_DPICHANGED, WPARAM(96), LPARAM(3)));
        assert!(keep(THREAD_QUEUE, WM_USER + 5, WPARAM(4), LPARAM(5)));
        assert!(keep(THREAD_QUEUE, WM_TIMECHANGE, WPARAM(0), LPARAM(0)));
        post_again();
        post_again();
        assert_eq!(next_message(), Some((REGISTERED, 1, 2)));
        assert_eq!(next_message(), Some((WM_DISPLAYCHANGE, 0, 0)));
        assert_eq!(next_message(), Some((WM_USER + 5, 4, 5)));
        assert_eq!(next_message(), Some((WM_CLOCK_CHANGED, 0, 0)));
        assert_eq!(next_message(), None);
    }

    #[test]
    fn messages_that_do_not_need_the_state_are_not_kept() {
        for message in [WM_SETTINGCHANGE, WM_TIMER] {
            assert!(!keep(THREAD_QUEUE, message, WPARAM(0), LPARAM(0)));
        }
    }
}
