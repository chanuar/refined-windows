use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

use refined_windows_core::hotkey::{Hotkey, Modifiers, Shortcut};

use super::State;

const FIRST_PANEL_ID: i32 = 1;
const CLIPBOARD_ID: i32 = 5;
const CLAUDE_TASK_ID: i32 = 7;

const fn id_of(shortcut: Shortcut) -> i32 {
    match shortcut {
        Shortcut::FirstPanel => FIRST_PANEL_ID,
        Shortcut::Clipboard => CLIPBOARD_ID,
        Shortcut::ClaudeTask => CLAUDE_TASK_ID,
    }
}

pub(super) fn shortcut_of(hotkey: usize) -> Option<Shortcut> {
    Shortcut::ALL
        .into_iter()
        .find(|shortcut| usize::try_from(id_of(*shortcut)) == Ok(hotkey))
}

#[derive(Default)]
pub(super) struct Shortcuts {
    used: Vec<(Shortcut, Hotkey)>,
    recording: Option<Shortcut>,
}

impl Shortcuts {
    fn of(&self, shortcut: Shortcut) -> Option<Hotkey> {
        self.used
            .iter()
            .find_map(|(used, hotkey)| (*used == shortcut).then_some(*hotkey))
    }

    fn is_taken_from(&self, shortcut: Shortcut, hotkey: Hotkey) -> bool {
        self.used
            .iter()
            .any(|(used, taken)| *used != shortcut && *taken == hotkey)
    }

    fn set(&mut self, shortcut: Shortcut, hotkey: Hotkey) {
        self.used.retain(|(used, _)| *used != shortcut);
        self.used.push((shortcut, hotkey));
    }

    pub(super) const fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
}

impl State {
    fn register_all(&self) {
        for (shortcut, hotkey) in &self.shortcuts.used {
            if self.presenter.uses_shortcut(*shortcut) {
                let _registered = register(self.control, *shortcut, *hotkey);
            }
        }
    }

    pub(super) fn sync_claude_shortcut(&mut self) {
        let shortcut = Shortcut::ClaudeTask;
        if !self.presenter.uses_shortcut(shortcut) {
            unregister(self.control, shortcut);
        } else if let Some(hotkey) = self.shortcuts.of(shortcut) {
            self.use_hotkey(shortcut, hotkey);
        }
    }

    pub(super) fn use_hotkey(&mut self, shortcut: Shortcut, hotkey: Hotkey) -> bool {
        let registered = !self.shortcuts.is_taken_from(shortcut, hotkey)
            && (!self.presenter.uses_shortcut(shortcut)
                || register(self.control, shortcut, hotkey));
        if registered {
            self.shortcuts.set(shortcut, hotkey);
        } else if let Some(previous) = self.shortcuts.of(shortcut) {
            let _restored = register(self.control, shortcut, previous);
        }
        self.presenter.hotkey_changed(shortcut, hotkey, registered);
        registered
    }

    /// None of them acts meanwhile, so the keys reach the panel.
    pub(super) fn start_recording(&mut self, shortcut: Shortcut) {
        for shortcut in Shortcut::ALL {
            unregister(self.control, shortcut);
        }
        self.shortcuts.recording = Some(shortcut);
        self.presenter.hotkey_recording(Some(shortcut));
        self.refresh_panel();
    }

    pub(super) fn stop_recording(&mut self) {
        if self.shortcuts.recording.take().is_some() {
            self.register_all();
            self.presenter.hotkey_recording(None);
        }
    }

    pub(super) fn record_key(&mut self, modifiers: Modifiers, key: u16) {
        let Ok(hotkey) = Hotkey::from_virtual_key(modifiers, key) else {
            return;
        };
        if let Some(shortcut) = self.shortcuts.recording.take() {
            self.register_all();
            self.use_hotkey(shortcut, hotkey);
            self.refresh_panel();
        }
    }
}

fn register(control: HWND, shortcut: Shortcut, hotkey: Hotkey) -> bool {
    unregister(control, shortcut);
    let modifiers = HOT_KEY_MODIFIERS(u32::from(hotkey.modifiers.bits())) | MOD_NOREPEAT;
    let key = u32::from(hotkey.virtual_key());
    // SAFETY: `control` is this thread's window and the id is private to it.
    unsafe { RegisterHotKey(Some(control), id_of(shortcut), modifiers, key) }.is_ok()
}

fn unregister(control: HWND, shortcut: Shortcut) {
    // SAFETY: `control` is this thread's window; unregistering an unused id only fails.
    let _unregistered = unsafe { UnregisterHotKey(Some(control), id_of(shortcut)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_known_by_its_own_id() {
        for shortcut in Shortcut::ALL {
            let id = usize::try_from(id_of(shortcut)).expect("a positive id");
            assert_eq!(shortcut_of(id), Some(shortcut));
        }
        assert_eq!(shortcut_of(super::super::dragging::ESCAPE_HOTKEY), None);
    }

    #[test]
    fn two_shortcuts_never_share_their_keys() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.set(Shortcut::FirstPanel, Hotkey::DEFAULT);
        assert!(shortcuts.is_taken_from(Shortcut::Clipboard, Hotkey::DEFAULT));
        assert!(!shortcuts.is_taken_from(Shortcut::FirstPanel, Hotkey::DEFAULT));
        let other = Shortcut::Clipboard.default_hotkey();
        shortcuts.set(Shortcut::FirstPanel, other);
        assert_eq!(shortcuts.of(Shortcut::FirstPanel), Some(other));
        assert!(!shortcuts.is_taken_from(Shortcut::Clipboard, Hotkey::DEFAULT));
    }
}
