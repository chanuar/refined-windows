use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::SystemServices::{
    GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE,
};

const DISPLAY_OFF: u8 = 0;

/// Kept apart from the state of the bar, so a message that finds it in use is not lost.
static DISPLAY_IS_ON: AtomicBool = AtomicBool::new(true);

pub(crate) fn display_is_on() -> bool {
    DISPLAY_IS_ON.load(Ordering::Relaxed)
}

pub(crate) fn listen(control: HWND) {
    for setting in [GUID_POWER_SAVING_STATUS, GUID_CONSOLE_DISPLAY_STATE] {
        // SAFETY: `control` is this thread's window and lives until the process exits, so the
        // registration never outlives its recipient.
        let _registration = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(control.0),
                &raw const setting,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        };
    }
}

pub(crate) fn received(event: WPARAM, setting: LPARAM) {
    if u32::try_from(event.0) != Ok(PBT_POWERSETTINGCHANGE) {
        return;
    }
    // SAFETY: with this event Windows passes a pointer to the setting, valid during the message.
    let Some(setting) = (unsafe { (setting.0 as *const POWERBROADCAST_SETTING).as_ref() }) else {
        return;
    };
    if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
        DISPLAY_IS_ON.store(setting.Data[0] != DISPLAY_OFF, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receive(event: u32, setting: &POWERBROADCAST_SETTING) {
        received(WPARAM(event as usize), LPARAM(&raw const *setting as isize));
    }

    #[test]
    fn only_the_state_of_the_display_turns_the_bar_off_and_on() {
        let display = |state| POWERBROADCAST_SETTING {
            PowerSetting: GUID_CONSOLE_DISPLAY_STATE,
            DataLength: 4,
            Data: [state],
        };
        let saver = POWERBROADCAST_SETTING {
            PowerSetting: GUID_POWER_SAVING_STATUS,
            ..display(0)
        };
        receive(PBT_POWERSETTINGCHANGE, &saver);
        received(WPARAM(0), LPARAM(0));
        assert!(display_is_on());
        receive(PBT_POWERSETTINGCHANGE, &display(DISPLAY_OFF));
        assert!(!display_is_on());
        receive(PBT_POWERSETTINGCHANGE, &display(1));
        assert!(display_is_on());
    }
}
