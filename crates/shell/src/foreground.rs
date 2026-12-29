use std::mem::size_of;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RETURN,
    VK_RWIN, VK_SHIFT, VK_SPACE, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
};

use crate::win32::class_of;

const FLYOUT_CLASSES: [&str; 2] = ["ControlCenterWindow", "Windows.UI.Core.CoreWindow"];
const MEANINGLESS_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Whether Start, quick settings, notifications or another panel of Windows has the foreground.
pub(crate) fn windows_flyout_in_front() -> bool {
    // SAFETY: GetForegroundWindow has no preconditions.
    let front = unsafe { GetForegroundWindow() };
    FLYOUT_CLASSES.contains(&class_of(front).as_str())
}

/// The window of another program that has the keyboard, to give it back later.
pub(crate) fn program_in_front() -> Option<HWND> {
    // SAFETY: GetForegroundWindow has no preconditions.
    let front = unsafe { GetForegroundWindow() };
    let is_program = !front.is_invalid()
        && !FLYOUT_CLASSES.contains(&class_of(front).as_str())
        && process_of(front) != std::process::id();
    is_program.then_some(front)
}

pub(crate) fn give_keyboard_to(window: HWND) {
    // SAFETY: IsWindowVisible and IsIconic only read from the handle; a stale one answers false.
    let can_have_it = unsafe { IsWindowVisible(window) }.as_bool()
        // SAFETY: as above.
        && !unsafe { IsIconic(window) }.as_bool();
    if can_have_it {
        // SAFETY: this only acts on the handle, and Windows may refuse.
        let _given = unsafe { SetForegroundWindow(window) };
    }
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer; a stale handle leaves it at zero.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    process
}

/// Windows refuses the foreground to other programs while one of its panels has it, so the panel
/// is asked to close as the user would. Answers whether one is closing.
pub(crate) fn close_windows_flyout() -> bool {
    windows_flyout_in_front() && !modifier_held() && press_escape()
}

/// Presses a key without meaning. While the Windows key is held it makes a shortcut of it, so
/// releasing it does not open the Start of Windows. It answers false when the key did not arrive,
/// as with a program that runs as administrator in front.
pub(crate) fn press_nothing() -> bool {
    let pressed = send_key(MEANINGLESS_KEY, KEYBD_EVENT_FLAGS(0)) && is_held(MEANINGLESS_KEY);
    send_key(MEANINGLESS_KEY, KEYEVENTF_KEYUP);
    pressed
}

pub(crate) fn is_held(key: VIRTUAL_KEY) -> bool {
    key_state(key) < 0
}

/// Whether the key is held or was pressed since the last time it was asked for.
pub(crate) fn was_pressed(key: VIRTUAL_KEY) -> bool {
    key_state(key) != 0
}

fn key_state(key: VIRTUAL_KEY) -> i16 {
    // SAFETY: GetAsyncKeyState only reads the state of the keyboard.
    unsafe { GetAsyncKeyState(i32::from(key.0)) }
}

/// Escape with a modifier is a shortcut of Windows, such as Ctrl + Esc for Start.
fn modifier_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(is_held)
}

fn press_escape() -> bool {
    send_key(VK_ESCAPE, KEYBD_EVENT_FLAGS(0)) && send_key(VK_ESCAPE, KEYEVENTF_KEYUP)
}

/// Whether nothing the user still holds would change what `press_paste` does.
pub(crate) fn can_press_keys() -> bool {
    !modifier_held() && !is_held(VK_RETURN) && !is_held(VK_SPACE)
}

/// Windows leaves it out when the program in front runs as administrator.
pub(crate) fn press_paste() -> bool {
    let down = KEYBD_EVENT_FLAGS(0);
    send_keys(&[
        key_input(VK_CONTROL, down),
        key_input(VK_V, down),
        key_input(VK_V, KEYEVENTF_KEYUP),
        key_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ])
}

fn send_key(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> bool {
    send_keys(&[key_input(key, flags)])
}

fn key_input(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    }
}

fn send_keys(inputs: &[INPUT]) -> bool {
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or_default();
    // SAFETY: every input is a fully initialised keyboard input and `size` is the size of one.
    unsafe { SendInput(inputs, size) != 0 }
}
