use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_A, VK_LWIN, VK_N, VK_S, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

pub(crate) fn open_start() {
    press(&[VK_LWIN]);
}

pub(crate) fn open_search() {
    press(&[VK_LWIN, VK_S]);
}

pub(crate) fn open_start_tools() {
    press(&[VK_LWIN, VK_X]);
}

pub(crate) fn open_quick_settings() {
    press(&[VK_LWIN, VK_A]);
}

pub(crate) fn open_notifications() {
    press(&[VK_LWIN, VK_N]);
}

fn press(keys: &[VIRTUAL_KEY]) {
    let downs = keys.iter().map(|&key| key_input(key, KEYBD_EVENT_FLAGS(0)));
    let ups = keys
        .iter()
        .rev()
        .map(|&key| key_input(key, KEYEVENTF_KEYUP));
    let inputs: Vec<INPUT> = downs.chain(ups).collect();
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or_default();
    // SAFETY: `inputs` holds fully initialised keyboard inputs and `size` is the size of one.
    let _sent = unsafe { SendInput(&inputs, size) };
}

/// Windows drops simulated keys while a window of an administrator program has the focus.
pub(crate) fn front_window_ignores_our_keys() -> bool {
    // SAFETY: GetForegroundWindow has no preconditions and may return a null handle.
    let front = unsafe { GetForegroundWindow() };
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a null window leaves it at zero.
    unsafe { GetWindowThreadProcessId(front, Some(&raw mut process)) };
    process != 0 && is_elevated(process).unwrap_or(true)
}

fn is_elevated(process: u32) -> windows::core::Result<bool> {
    // SAFETY: only query access is asked for, and the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }?;
    let mut token = HANDLE::default();
    // SAFETY: `handle` is open and `token` is a valid out pointer.
    let opened = unsafe { OpenProcessToken(handle, TOKEN_QUERY, &raw mut token) };
    // SAFETY: `handle` was opened above and is not used afterwards.
    let _closed = unsafe { CloseHandle(handle) };
    opened?;
    let mut elevation = TOKEN_ELEVATION::default();
    let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or_default();
    let mut written = 0;
    // SAFETY: `elevation` is a buffer of the announced size and `written` is a valid out pointer.
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size,
            &raw mut written,
        )
    };
    // SAFETY: `token` was opened above and is not used afterwards.
    let _closed = unsafe { CloseHandle(token) };
    read.map(|()| elevation.TokenIsElevated != 0)
}

fn key_input(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_does_not_exist_cannot_be_asked() {
        assert!(is_elevated(u32::MAX).is_err());
        assert!(is_elevated(std::process::id()).is_ok());
    }
}
