mod providers;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, StructureChangeType_ChildrenInvalidated,
    UIA_AutomationFocusChangedEventId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_RangeValueValuePropertyId, UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
    UiaClientsAreListening, UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent,
    UiaRaiseStructureChangedEvent, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_GETOBJECT};
use windows::core::BSTR;

use refined_windows_core::accessibility::{Element, Role, elements};
use refined_windows_core::scene::{Action, Scene};

use crate::control::{self, WM_ACCESSIBLE_FOCUS, WM_ACCESSIBLE_PRESS};
use providers::{ElementProvider, WindowProvider, toggle_state};

thread_local! {
    static WINDOWS: RefCell<HashMap<isize, Arc<Described>>> = RefCell::default();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Panel,
    Pill,
    Group,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Press {
    Window,
    Action(Action),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Focus {
    pub(crate) hit: usize,
    pub(crate) action: Action,
}

#[derive(Default)]
struct Snapshot {
    name: String,
    switch_name: &'static str,
    elements: Vec<Element>,
    origin: (f32, f32),
    scale: f32,
    focused: Option<Focus>,
}

struct Described {
    hwnd: isize,
    kind: Kind,
    snapshot: Mutex<Snapshot>,
    pressed: Mutex<VecDeque<Press>>,
    focus_wanted: Mutex<Option<Focus>>,
}

impl Described {
    const fn window(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn snapshot(&self) -> MutexGuard<'_, Snapshot> {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn press(&self, press: Press) {
        self.pressed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(press);
        self.post(WM_ACCESSIBLE_PRESS);
    }

    fn focus(&self, wanted: Focus) {
        *self
            .focus_wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(wanted);
        self.post(WM_ACCESSIBLE_FOCUS);
    }

    fn post(&self, message: u32) {
        // SAFETY: the message carries no data and posting to a closed window only fails.
        let _posted = unsafe { PostMessageW(Some(self.window()), message, WPARAM(0), LPARAM(0)) };
    }
}

pub(crate) struct Accessible(Arc<Described>);

impl Accessible {
    pub(crate) fn new(hwnd: HWND, kind: Kind) -> Self {
        let described = Arc::new(Described {
            hwnd: hwnd.0 as isize,
            kind,
            snapshot: Mutex::default(),
            pressed: Mutex::default(),
            focus_wanted: Mutex::default(),
        });
        WINDOWS.with_borrow_mut(|windows| {
            windows.insert(described.hwnd, Arc::clone(&described));
        });
        Self(described)
    }

    pub(crate) fn set_name(&self, name: &str) -> bool {
        let mut snapshot = self.0.snapshot();
        let changed = snapshot.name != name;
        name.clone_into(&mut snapshot.name);
        changed
    }

    pub(crate) fn set_switch_name(&self, name: &'static str) {
        self.0.snapshot().switch_name = name;
    }

    pub(crate) fn place(&self, origin: (f32, f32), scale: f32) {
        let mut snapshot = self.0.snapshot();
        snapshot.origin = origin;
        snapshot.scale = scale;
    }

    pub(crate) fn describe(&self, scene: Option<&Scene>) {
        let mut described = scene.map_or_default(elements);
        if self.0.kind != Kind::Panel {
            described.retain(|element| element.action.is_some());
        }
        let before = std::mem::replace(&mut self.0.snapshot().elements, described.clone());
        if before != described && is_someone_listening() {
            self.announce_changes(&before, &described);
        }
    }

    pub(crate) fn set_focused(&self, focused: Option<Focus>) {
        if self.0.snapshot().focused == focused {
            return;
        }
        self.0.snapshot().focused = focused;
        if let Some(provider) = ElementProvider::focused(&self.0)
            && is_someone_listening()
        {
            // SAFETY: `provider` is a live provider of this process.
            let _raised =
                unsafe { UiaRaiseAutomationEvent(&provider, UIA_AutomationFocusChangedEventId) };
        }
    }

    pub(crate) fn take_press(&self) -> Option<Press> {
        self.0
            .pressed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    pub(crate) fn take_wanted_focus(&self) -> Option<Focus> {
        self.0
            .focus_wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn announce_changes(&self, before: &[Element], after: &[Element]) {
        let same_rows = before.len() == after.len()
            && before
                .iter()
                .zip(after)
                .all(|(before, after)| before.is_same_control(after));
        if !same_rows {
            let root = WindowProvider::simple(&self.0);
            // SAFETY: `root` is a live provider and a null id of length zero stands for itself.
            let _raised = unsafe {
                UiaRaiseStructureChangedEvent(
                    &root,
                    StructureChangeType_ChildrenInvalidated,
                    std::ptr::null_mut(),
                    0,
                )
            };
            return;
        }
        for (index, (before, after)) in before.iter().zip(after).enumerate() {
            let changes = changed_value(before.role, after.role)
                .into_iter()
                .chain(changed_name(&before.name, &after.name))
                .chain(changed_text(
                    before.value.as_deref(),
                    after.value.as_deref(),
                ));
            for (property, old, new) in changes {
                let Some(element) = ElementProvider::at(&self.0, index) else {
                    continue;
                };
                // SAFETY: `element` is a live provider and the values outlive the call.
                let _raised = unsafe {
                    UiaRaiseAutomationPropertyChangedEvent(&element, property, &old, &new)
                };
            }
        }
    }
}

fn changed_name(before: &str, after: &str) -> Option<(UIA_PROPERTY_ID, VARIANT, VARIANT)> {
    (before != after).then(|| {
        (
            UIA_NamePropertyId,
            BSTR::from(before).into(),
            BSTR::from(after).into(),
        )
    })
}

fn changed_text(
    before: Option<&str>,
    after: Option<&str>,
) -> Option<(UIA_PROPERTY_ID, VARIANT, VARIANT)> {
    let (before, after) = before.zip(after)?;
    (before != after).then(|| {
        (
            UIA_ValueValuePropertyId,
            BSTR::from(before).into(),
            BSTR::from(after).into(),
        )
    })
}

fn changed_value(before: Role, after: Role) -> Option<(UIA_PROPERTY_ID, VARIANT, VARIANT)> {
    match (before, after) {
        (Role::Switch { on: was_on }, Role::Switch { on }) if was_on != on => Some((
            UIA_ToggleToggleStatePropertyId,
            toggle_state(was_on).0.into(),
            toggle_state(on).0.into(),
        )),
        (Role::Slider { percent: old }, Role::Slider { percent: new }) if old != new => Some((
            UIA_RangeValueValuePropertyId,
            f64::from(old).into(),
            f64::from(new).into(),
        )),
        _ => None,
    }
}

impl Drop for Accessible {
    fn drop(&mut self) {
        WINDOWS.with_borrow_mut(|windows| windows.remove(&self.0.hwnd));
        let no_provider: Option<&IRawElementProviderSimple> = None;
        // SAFETY: with no provider this only tells the system to let go of the ones it holds.
        let _released = unsafe {
            UiaReturnRawElementProvider(self.0.window(), WPARAM(0), LPARAM(0), no_provider)
        };
    }
}

pub(crate) fn answer(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match message {
        WM_ACCESSIBLE_PRESS | WM_ACCESSIBLE_FOCUS => {
            control::post(message, WPARAM(hwnd.0 as usize), LPARAM(0));
            Some(LRESULT(0))
        }
        WM_GETOBJECT if is_provider_request(lparam) => {
            let described =
                WINDOWS.with_borrow(|windows| windows.get(&(hwnd.0 as isize)).cloned())?;
            let provider = WindowProvider::simple(&described);
            // SAFETY: the arguments come from the system and `provider` is a live provider.
            Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) })
        }
        _ => None,
    }
}

const fn is_provider_request(lparam: LPARAM) -> bool {
    let bytes = lparam.0.to_le_bytes();
    i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == UiaRootObjectId
}

fn is_someone_listening() -> bool {
    // SAFETY: this only reads whether another program asked for events.
    unsafe { UiaClientsAreListening() }.as_bool()
}
