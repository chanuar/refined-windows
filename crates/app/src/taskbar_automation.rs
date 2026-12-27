use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::dock::AppSpread;
use refined_windows_core::time::{Clock, SystemClock};
use refined_windows_core::tray::TrayGesture;
use refined_windows_shell::{hidden_icons_window, veil_hidden_icons};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{
    AutomationElementMode, AutomationElementMode_Full, AutomationElementMode_None, CUIAutomation8,
    IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationElement3,
    IUIAutomationInvokePattern, IUIAutomationTogglePattern, TreeScope_Subtree,
    UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_E_TIMEOUT, UIA_HelpTextPropertyId,
    UIA_InvokePatternId, UIA_NamePropertyId, UIA_TogglePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowExW, FindWindowW, IsHungAppWindow,
    IsWindowVisible,
};
use windows::core::{BSTR, HRESULT, Interface, PCWSTR, Result, w};

use crate::local_time::{LocalDateTime, to_local};
use crate::tray_items::ScreenArea;

const PRIMARY_TASKBAR: PCWSTR = w!("Shell_TrayWnd");
const SECONDARY_TASKBAR: PCWSTR = w!("Shell_SecondaryTrayWnd");
const XAML_BRIDGE: PCWSTR = w!("Windows.UI.Composition.DesktopWindowContentBridge");
const TASKBAR_SETTINGS: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");
const OVERLAY_ID: &str = "OverlayIcon";
const SYSTEM_BUTTON_ID: &str = "SystemTrayIcon";
const START_ID: &str = "StartButton";
const MINUTES_PER_DAY: u32 = 24 * 60;
const NUMBERS_IN_A_DATED_CLOCK: usize = 4;
const TOOK_TOO_LONG: HRESULT = HRESULT(UIA_E_TIMEOUT.cast_signed());
const STATUS_CLASS_PREFIX: &str = "SystemTray.OmniButton";
const CONNECTION_TIMEOUT_MS: u32 = 500;
const TRANSACTION_TIMEOUT_MS: u32 = 1000;
const HIDDEN_ICONS_WAIT: Duration = Duration::from_millis(1500);
const HIDDEN_ICONS_STEP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskbarButton {
    pub(crate) automation_id: String,
    pub(crate) name: String,
    pub(crate) help_text: String,
    pub(crate) has_overlay: bool,
    pub(crate) area: ScreenArea,
}

impl TaskbarButton {
    pub(crate) fn is_system(&self) -> bool {
        self.automation_id == SYSTEM_BUTTON_ID
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemButton {
    Start,
    StartTools,
    QuickSettings,
    Clock,
}

struct StatusButton<T> {
    name: String,
    element: T,
}

impl SystemButton {
    /// Windows can hide its clock, so a place in the row does not tell which button it is.
    /// Quick settings cannot be hidden and is always the first of the status buttons.
    fn choose<T>(
        self,
        start: Option<T>,
        status_from_the_left: Vec<StatusButton<T>>,
        now: LocalDateTime,
    ) -> Option<T> {
        let mut status = status_from_the_left.into_iter();
        let chosen = match self {
            Self::Start | Self::StartTools => return start,
            Self::Clock => status.rfind(|button| tells_the_time(&button.name, now)),
            Self::QuickSettings => status
                .next()
                .filter(|button| !tells_the_time(&button.name, now)),
        };
        chosen.map(|button| button.element)
    }

    fn press(self, element: &IUIAutomationElement) -> Result<()> {
        match self {
            Self::Start => toggle(element),
            Self::StartTools => show_menu(element),
            Self::QuickSettings | Self::Clock => invoke(element),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionOutcome {
    Done,
    IconNotFound,
    HiddenIconsDidNotOpen,
    Refused,
}

impl ActionOutcome {
    /// A program that opens a menu or a dialog may not answer until it closes.
    fn of(answer: &Result<()>) -> Self {
        match answer {
            Ok(()) => Self::Done,
            Err(error) if error.code() == TOOK_TOO_LONG => Self::Done,
            Err(_) => Self::Refused,
        }
    }
}

pub(crate) struct TaskbarAutomation {
    automation: IUIAutomation2,
    reading: IUIAutomationCacheRequest,
    acting: IUIAutomationCacheRequest,
}

impl TaskbarAutomation {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: COM is initialized on this thread and the class is an in-process server.
        let automation: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
        // SAFETY: `automation` is live; this only stores a number.
        unsafe { automation.SetConnectionTimeout(CONNECTION_TIMEOUT_MS) }?;
        // SAFETY: as above.
        unsafe { automation.SetTransactionTimeout(TRANSACTION_TIMEOUT_MS) }?;
        Ok(Self {
            reading: cache_request(&automation, AutomationElementMode_None)?,
            acting: cache_request(&automation, AutomationElementMode_Full)?,
            automation,
        })
    }

    pub(crate) fn buttons(&self) -> Option<Vec<TaskbarButton>> {
        let primary = responsive_taskbar()?;
        let mut buttons = Vec::new();
        for bridge in xaml_bridge(primary).into_iter().chain(split_taskbars()) {
            let root = self.root(bridge, &self.reading).ok()?;
            for_each_element(&root, &mut |element| buttons.extend(button_of(element)));
        }
        (!buttons.is_empty()).then_some(buttons)
    }

    pub(crate) fn act(
        &self,
        action: TrayGesture,
        icon_area: impl Fn() -> Option<ScreenArea>,
    ) -> ActionOutcome {
        let Some((button, element)) = icon_area().and_then(|area| self.button_at(area)) else {
            return ActionOutcome::IconNotFound;
        };
        let element = if button.is_system() {
            veil_hidden_icons();
            let opened = ActionOutcome::of(&invoke(&element));
            if opened != ActionOutcome::Done {
                return opened;
            }
            match self.wait_for_hidden_icon(icon_area) {
                Some(element) => element,
                None => return ActionOutcome::HiddenIconsDidNotOpen,
            }
        } else {
            element
        };
        let_others_come_to_the_front();
        ActionOutcome::of(&match action {
            TrayGesture::Press => invoke(&element),
            TrayGesture::ShowMenu => show_menu(&element),
        })
    }

    pub(crate) fn press(&self, button: SystemButton) -> ActionOutcome {
        let Some(root) = responsive_taskbar()
            .and_then(xaml_bridge)
            .and_then(|taskbar| self.root(taskbar, &self.acting).ok())
        else {
            return ActionOutcome::IconNotFound;
        };
        let mut start = None;
        let mut status = Vec::new();
        for_each_element(&root, &mut |element| {
            if automation_id(element) == START_ID {
                start = Some(element.clone());
            } else if class_name(element).starts_with(STATUS_CLASS_PREFIX) {
                // SAFETY: the bounds were requested in the cache.
                let bounds = unsafe { element.CachedBoundingRectangle() }.unwrap_or_default();
                let button = StatusButton {
                    // SAFETY: the name was requested in the cache.
                    name: text_of(unsafe { element.CachedName() }),
                    element: element.clone(),
                };
                status.push((bounds.left, button));
            }
        });
        status.sort_by_key(|&(left, _)| left);
        let status = status.into_iter().map(|(_, button)| button).collect();
        let Some(element) =
            to_local(SystemClock.now()).and_then(|now| button.choose(start, status, now))
        else {
            return ActionOutcome::IconNotFound;
        };
        let_others_come_to_the_front();
        ActionOutcome::of(&button.press(&element))
    }

    fn wait_for_hidden_icon(
        &self,
        icon_area: impl Fn() -> Option<ScreenArea>,
    ) -> Option<IUIAutomationElement> {
        let started = Instant::now();
        while started.elapsed() < HIDDEN_ICONS_WAIT {
            veil_hidden_icons();
            thread::sleep(HIDDEN_ICONS_STEP);
            let found = icon_area().and_then(|area| self.button_at(area));
            if let Some((_, element)) = found.filter(|(button, _)| !button.is_system()) {
                return Some(element);
            }
        }
        None
    }

    fn button_at(&self, area: ScreenArea) -> Option<(TaskbarButton, IUIAutomationElement)> {
        let taskbar = responsive_taskbar().and_then(xaml_bridge);
        [open_hidden_icons(), taskbar]
            .into_iter()
            .flatten()
            .filter_map(|window| self.root(window, &self.acting).ok())
            .find_map(|root| {
                let mut found = None;
                for_each_element(&root, &mut |element| {
                    if found.is_none() {
                        found = button_of(element)
                            .filter(|button| button.area.contains_center_of(area))
                            .map(|button| (button, element.clone()));
                    }
                });
                found
            })
    }

    fn root(
        &self,
        window: HWND,
        cache: &IUIAutomationCacheRequest,
    ) -> Result<IUIAutomationElement> {
        // SAFETY: both interfaces are live; a closed window makes the call fail.
        unsafe { self.automation.ElementFromHandleBuildCache(window, cache) }
    }
}

fn cache_request(
    automation: &IUIAutomation2,
    mode: AutomationElementMode,
) -> Result<IUIAutomationCacheRequest> {
    // SAFETY: `automation` is live.
    let request = unsafe { automation.CreateCacheRequest() }?;
    for property in [
        UIA_AutomationIdPropertyId,
        UIA_NamePropertyId,
        UIA_ClassNamePropertyId,
        UIA_HelpTextPropertyId,
        UIA_BoundingRectanglePropertyId,
        UIA_ControlTypePropertyId,
    ] {
        // SAFETY: `request` is live and the property id is a constant.
        unsafe { request.AddProperty(property) }?;
    }
    // SAFETY: `automation` is live.
    let every_element = unsafe { automation.RawViewCondition() }?;
    // SAFETY: both interfaces are live.
    unsafe { request.SetTreeFilter(&every_element) }?;
    // SAFETY: `request` is live.
    unsafe { request.SetTreeScope(TreeScope_Subtree) }?;
    // SAFETY: as above.
    unsafe { request.SetAutomationElementMode(mode) }?;
    Ok(request)
}

fn for_each_element(root: &IUIAutomationElement, visit: &mut impl FnMut(&IUIAutomationElement)) {
    for child in cached_children(root) {
        visit(&child);
        for_each_element(&child, visit);
    }
}

fn cached_children(element: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
    // SAFETY: the element was read with its subtree; one without children returns an error.
    let Ok(children) = (unsafe { element.GetCachedChildren() }) else {
        return Vec::new();
    };
    // SAFETY: `children` is a live array.
    let length = unsafe { children.Length() }.unwrap_or_default();
    (0..length)
        // SAFETY: `index` is below the length of the array.
        .filter_map(|index| unsafe { children.GetElement(index) }.ok())
        .collect()
}

fn button_of(element: &IUIAutomationElement) -> Option<TaskbarButton> {
    // SAFETY: the control type was requested in the cache.
    let kind = unsafe { element.CachedControlType() }.ok()?;
    if kind != UIA_ButtonControlTypeId {
        return None;
    }
    // SAFETY: the bounds were requested in the cache.
    let bounds = unsafe { element.CachedBoundingRectangle() }.unwrap_or_default();
    Some(TaskbarButton {
        automation_id: automation_id(element),
        // SAFETY: the name was requested in the cache.
        name: text_of(unsafe { element.CachedName() }),
        // SAFETY: the help text was requested in the cache.
        help_text: text_of(unsafe { element.CachedHelpText() }),
        has_overlay: cached_children(element)
            .iter()
            .any(|child| automation_id(child) == OVERLAY_ID),
        area: area_of(bounds),
    })
}

fn automation_id(element: &IUIAutomationElement) -> String {
    // SAFETY: the automation id was requested in the cache.
    text_of(unsafe { element.CachedAutomationId() })
}

/// The day may come from another calendar, so a whole date next to the time is enough.
fn tells_the_time(name: &str, now: LocalDateTime) -> bool {
    let numbers: Vec<u32> = name
        .split(|character: char| !character.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
        .collect();
    let minute_of_day = u32::from(now.hour()) * 60 + u32::from(now.minute());
    let a_minute_ago = (minute_of_day + MINUTES_PER_DAY - 1) % MINUTES_PER_DAY;
    let has_time = [minute_of_day, a_minute_ago].into_iter().any(|time| {
        let (hour, minute) = (time / 60, time % 60);
        let hour_of_twelve = (hour + 11) % 12 + 1;
        numbers
            .windows(2)
            .any(|pair| pair[1] == minute && (pair[0] == hour || pair[0] == hour_of_twelve))
    });
    has_time
        && (numbers.contains(&u32::from(now.day())) || numbers.len() >= NUMBERS_IN_A_DATED_CLOCK)
}

fn class_name(element: &IUIAutomationElement) -> String {
    // SAFETY: the class name was requested in the cache.
    text_of(unsafe { element.CachedClassName() })
}

fn text_of(text: Result<BSTR>) -> String {
    text.map_or_else(|_| String::new(), |text| String::from_utf16_lossy(&text))
}

pub(crate) const fn area_of(bounds: RECT) -> ScreenArea {
    ScreenArea {
        left: bounds.left,
        top: bounds.top,
        right: bounds.right,
        bottom: bounds.bottom,
    }
}

fn let_others_come_to_the_front() {
    // SAFETY: this only lets the pressed button bring its window to the front; it fails
    // harmlessly when this process may not grant it.
    let _allowed = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

fn invoke(element: &IUIAutomationElement) -> Result<()> {
    // SAFETY: `element` is a live reference to a taskbar button.
    let pattern: IUIAutomationInvokePattern =
        unsafe { element.GetCurrentPatternAs(UIA_InvokePatternId) }?;
    // SAFETY: `pattern` is live.
    unsafe { pattern.Invoke() }
}

fn toggle(element: &IUIAutomationElement) -> Result<()> {
    // SAFETY: `element` is a live reference to a taskbar button.
    let pattern: IUIAutomationTogglePattern =
        unsafe { element.GetCurrentPatternAs(UIA_TogglePatternId) }?;
    // SAFETY: `pattern` is live.
    unsafe { pattern.Toggle() }
}

fn show_menu(element: &IUIAutomationElement) -> Result<()> {
    let element: IUIAutomationElement3 = element.cast()?;
    // SAFETY: `element` is a live reference to a tray icon.
    unsafe { element.ShowContextMenu() }
}

pub(crate) fn responsive_taskbar() -> Option<HWND> {
    // SAFETY: the class name is static.
    let taskbar = unsafe { FindWindowW(PRIMARY_TASKBAR, None) }.ok()?;
    // SAFETY: IsHungAppWindow only reads from the handle.
    let hung = unsafe { IsHungAppWindow(taskbar) }.as_bool();
    (!hung).then_some(taskbar)
}

fn split_taskbars() -> Vec<HWND> {
    if app_spread() != AppSpread::OnlyItsOwn {
        return Vec::new();
    }
    secondary_taskbars().filter_map(xaml_bridge).collect()
}

pub(crate) fn app_spread() -> AppSpread {
    let mut mode = 0u32;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or_default();
    // SAFETY: the names are static and `mode` is writable for `size` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            TASKBAR_SETTINGS,
            w!("MMTaskbarMode"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut mode).cast()),
            Some(&raw mut size),
        )
    };
    AppSpread::from_windows_setting((read == ERROR_SUCCESS).then_some(mode))
}

fn secondary_taskbars() -> impl Iterator<Item = HWND> {
    std::iter::successors(next_secondary(None), |&previous| {
        next_secondary(Some(previous))
    })
}

fn next_secondary(previous: Option<HWND>) -> Option<HWND> {
    // SAFETY: the class name is static and a closed `previous` makes the call fail.
    unsafe { FindWindowExW(None, previous, SECONDARY_TASKBAR, None) }.ok()
}

fn open_hidden_icons() -> Option<HWND> {
    let window = hidden_icons_window()?;
    // SAFETY: IsWindowVisible only reads from the handle.
    let open = unsafe { IsWindowVisible(window) }.as_bool();
    open.then(|| xaml_bridge(window).unwrap_or(window))
}

fn xaml_bridge(window: HWND) -> Option<HWND> {
    // SAFETY: the class name is static and a closed window makes the call fail.
    unsafe { FindWindowExW(Some(window), None, XAML_BRIDGE, None) }.ok()
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::E_FAIL;
    use windows::core::Error;

    use super::*;

    fn status(names: &[&'static str]) -> Vec<StatusButton<&'static str>> {
        names
            .iter()
            .map(|&name| StatusButton {
                name: name.to_owned(),
                element: name,
            })
            .collect()
    }

    fn now() -> LocalDateTime {
        LocalDateTime::at(2026, 12, 27, 22, 5)
    }

    const VOLUME: &str = "Volumen Altavoces: 27%";
    const CLOCK: &str = "Reloj 22:05\r\n\u{200e}27/\u{200e}12/\u{200e}2026";
    const BELL: &str = "Notificaciones: 5 nuevas";

    #[test]
    fn the_status_buttons_are_told_apart_by_their_names() {
        let chosen = |button: SystemButton, names: &[&'static str]| {
            button.choose(Some("start"), status(names), now())
        };
        assert_eq!(chosen(SystemButton::Start, &[]), Some("start"));
        assert_eq!(chosen(SystemButton::StartTools, &[]), Some("start"));
        assert_eq!(chosen(SystemButton::Clock, &[VOLUME, CLOCK]), Some(CLOCK));
        assert_eq!(
            chosen(SystemButton::QuickSettings, &[VOLUME, CLOCK]),
            Some(VOLUME)
        );
    }

    #[test]
    fn without_the_windows_clock_no_other_button_takes_its_place() {
        for names in [&[VOLUME][..], &[VOLUME, BELL], &[]] {
            assert_eq!(
                SystemButton::Clock.choose(None, status(names), now()),
                None,
                "{names:?}"
            );
        }
        for names in [&[VOLUME][..], &[VOLUME, BELL]] {
            assert_eq!(
                SystemButton::QuickSettings.choose(None, status(names), now()),
                Some(VOLUME)
            );
        }
        assert_eq!(
            SystemButton::QuickSettings.choose(None, status(&[CLOCK]), now()),
            None
        );
    }

    #[test]
    fn the_clock_is_read_in_both_hour_formats_and_a_minute_late() {
        for name in [
            "Clock 10:05 PM 12/27/2026",
            "Clock 10:05:31 PM 12/27/2026",
            "Reloj 22:04 27/12/2026",
            "Uhr 22.05 27.12.2026",
            "Clock 10:05 PM 18/07/1448",
            "Clock 10:05 PM 18 Rajab 1448",
        ] {
            assert!(tells_the_time(name, now()), "{name}");
        }
        for name in ["Clock 22:03 12/27/2026", "Battery 22:05", "27%", ""] {
            assert!(!tells_the_time(name, now()), "{name}");
        }
        let midnight = LocalDateTime::at(2026, 12, 27, 0, 0);
        assert!(tells_the_time("Clock 12:00 AM 12/27/2026", midnight));
    }

    #[test]
    fn an_answer_that_takes_too_long_is_not_a_failure() {
        let late = Err(Error::from_hresult(TOOK_TOO_LONG));
        assert_eq!(ActionOutcome::of(&late), ActionOutcome::Done);
        assert_eq!(
            ActionOutcome::of(&Err(Error::from_hresult(E_FAIL))),
            ActionOutcome::Refused
        );
    }
}
