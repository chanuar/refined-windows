use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_A, VK_LWIN, VK_N, VK_X,
};

pub(crate) fn open_start() {
    press(&[VK_LWIN]);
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
