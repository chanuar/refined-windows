use std::mem::size_of;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::win32::class_of;

const FLYOUT_CLASSES: [&str; 2] = ["ControlCenterWindow", "Windows.UI.Core.CoreWindow"];

/// Whether Start, quick settings, notifications or another panel of Windows has the foreground.
pub(crate) fn windows_flyout_in_front() -> bool {
    // SAFETY: GetForegroundWindow has no preconditions.
    let front = unsafe { GetForegroundWindow() };
    FLYOUT_CLASSES.contains(&class_of(front).as_str())
}

/// Windows refuses the foreground to other programs while one of its panels has it, so the panel
/// is asked to close as the user would. Answers whether one is closing.
pub(crate) fn close_windows_flyout() -> bool {
    windows_flyout_in_front() && !modifier_held() && press_escape()
}

/// Escape with a modifier is a shortcut of Windows, such as Ctrl + Esc for Start.
fn modifier_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        // SAFETY: GetAsyncKeyState only reads the state of the keyboard.
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn press_escape() -> bool {
    let inputs = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_ESCAPE,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    });
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or_default();
    // SAFETY: `inputs` holds fully initialised keyboard inputs and `size` is the size of one.
    unsafe { SendInput(&inputs, size) != 0 }
}
