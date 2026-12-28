use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, MOD_WIN, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_LWIN, VK_RWIN,
};

use refined_windows_core::dock::DockCommand;
use refined_windows_core::scene::Action;

use super::{MAIN_DOCK, START_KEY_TIMER, State};
use crate::foreground::{is_held, press_nothing, was_pressed};

const LOOK_EVERY_MS: u32 = 10;
const WINDOWS_KEYS: [(i32, VIRTUAL_KEY); 2] = [(3, VK_LWIN), (4, VK_RWIN)];
const EVERY_KEY: std::ops::Range<u16> = 1..255;

/// The Windows keys as shortcuts of the app. If it ends or does not answer in time, Windows opens
/// its own Start again by itself. Ctrl + Esc belongs to Windows and always opens that one.
pub(super) struct StartKeys {
    control: HWND,
    registered: Vec<i32>,
}

impl StartKeys {
    fn register(control: HWND) -> Option<Self> {
        let registered: Vec<i32> = WINDOWS_KEYS
            .into_iter()
            .filter(|(id, key)| {
                let modifiers = MOD_WIN | MOD_NOREPEAT;
                // SAFETY: `control` is this thread's window and the ids are private to it.
                unsafe { RegisterHotKey(Some(control), *id, modifiers, u32::from(key.0)) }.is_ok()
            })
            .map(|(id, _)| id)
            .collect();
        (!registered.is_empty()).then_some(Self {
            control,
            registered,
        })
    }
}

impl Drop for StartKeys {
    fn drop(&mut self) {
        for id in &self.registered {
            // SAFETY: the id was registered on this window by `register`.
            let _unregistered = unsafe { UnregisterHotKey(Some(self.control), *id) };
        }
    }
}

pub(super) fn windows_key(hotkey: usize) -> Option<VIRTUAL_KEY> {
    WINDOWS_KEYS
        .into_iter()
        .find_map(|(id, key)| (usize::try_from(id) == Ok(hotkey)).then_some(key))
}

/// The Windows key while it is held, which only opens Start when it is pressed on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct KeyTap {
    key: VIRTUAL_KEY,
    in_a_shortcut: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum TapStep {
    Wait(KeyTap),
    OpenStart,
    Ignore,
}

impl KeyTap {
    const fn step(self, held: bool, another_key: bool) -> TapStep {
        let in_a_shortcut = self.in_a_shortcut || another_key;
        match (held, in_a_shortcut) {
            (true, _) => TapStep::Wait(Self {
                in_a_shortcut,
                ..self
            }),
            (false, true) => TapStep::Ignore,
            (false, false) => TapStep::OpenStart,
        }
    }
}

impl State {
    pub(super) fn sync_start_keys(&mut self) {
        let wanted = self.hidden_taskbar.is_some()
            && !self.fullscreen
            && self.presenter.start_opens_with_windows_key();
        if wanted == self.start_keys.is_some() {
            return;
        }
        self.start_keys = if wanted {
            StartKeys::register(self.control)
        } else {
            None
        };
    }

    /// A key that is already up was pressed by a program, this one included when it asks Windows
    /// for one of its panels, so Windows has dealt with it.
    pub(super) fn windows_key_pressed(&mut self, key: VIRTUAL_KEY) {
        if !is_held(key) {
            return;
        }
        let shortcut_already = another_key(key, is_held);
        let _pressed_before = another_key(key, was_pressed);
        if press_nothing() {
            self.start_tap = Some(KeyTap {
                key,
                in_a_shortcut: shortcut_already,
            });
            self.schedule(START_KEY_TIMER, LOOK_EVERY_MS);
        }
    }

    pub(super) fn follow_start_tap(&mut self) {
        let Some(tap) = self.start_tap.take() else {
            return;
        };
        match tap.step(is_held(tap.key), another_key(tap.key, was_pressed)) {
            TapStep::Wait(tap) => {
                self.start_tap = Some(tap);
                self.schedule(START_KEY_TIMER, LOOK_EVERY_MS);
            }
            TapStep::OpenStart => self.open_start_from_keyboard(),
            TapStep::Ignore => {}
        }
    }

    /// Windows gives the keyboard only to the program behind the last key.
    fn open_start_from_keyboard(&mut self) {
        press_nothing();
        if self.presenter.has_start_menu() {
            self.reveal_band();
            self.toggle_start(MAIN_DOCK);
        } else {
            self.perform(&Action::Dock(DockCommand::OpenStart));
        }
    }
}

/// Reads every key, because each answer covers only what was pressed since the last one.
fn another_key(tapped: VIRTUAL_KEY, answers: impl Fn(VIRTUAL_KEY) -> bool) -> bool {
    EVERY_KEY
        .map(VIRTUAL_KEY)
        .filter(|key| *key != tapped && answers(*key))
        .count()
        > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAP: KeyTap = KeyTap {
        key: VK_LWIN,
        in_a_shortcut: false,
    };

    #[test]
    fn the_key_on_its_own_opens_start_when_it_is_released() {
        assert_eq!(TAP.step(true, false), TapStep::Wait(TAP));
        assert_eq!(TAP.step(false, false), TapStep::OpenStart);
    }

    #[test]
    fn a_shortcut_with_the_key_never_opens_start() {
        let TapStep::Wait(shortcut) = TAP.step(true, true) else {
            panic!("the key is still held");
        };
        assert_eq!(shortcut.step(false, false), TapStep::Ignore);
        assert_eq!(TAP.step(false, true), TapStep::Ignore);
    }

    #[test]
    fn the_other_shortcuts_of_the_app_are_not_the_windows_key() {
        assert_eq!(windows_key(3), Some(VK_LWIN));
        assert_eq!(windows_key(4), Some(VK_RWIN));
        assert_eq!(windows_key(super::super::HOTKEY_ID), None);
        assert_eq!(windows_key(super::super::dragging::ESCAPE_HOTKEY), None);
    }
}
