use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Power::RegisterPowerSettingNotification;
use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ABN_FULLSCREENAPP;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, FindWindowW, KillTimer,
    PostMessageW, PostQuitMessage, RegisterWindowMessageW, SetTimer, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMER,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::layout::{BandSpacing, Dpi, PillRequest, Rect, place_pills};

use crate::appearance::{Look, Material};
use crate::fullscreen::{self, Appbar, ForegroundHook, WM_APPBAR};
use crate::glass::Glass;
use crate::notifier::{Labels, Notifier, WM_WAKE};
use crate::pill_window::PillWindow;
use crate::taskbar;
use crate::win32::{module_instance, register_class, run_message_loop};

const CONTROL_CLASS: PCWSTR = w!("RefinedWindows.Control");
const RELAYOUT_TIMER: usize = 1;
const RELAYOUT_DELAY_MS: u32 = 300;
const WM_FOREGROUND_CHANGED: u32 = WM_APP + 3;
const LABEL_PADDING_DIPS: f32 = 14.0;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static CONTROL: Cell<Option<HWND>> = const { Cell::new(None) };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PillContent {
    pub label: String,
    pub priority: u8,
}

struct State {
    pills: Vec<PillWindow>,
    glass: Glass,
    instance: HINSTANCE,
    contents: Vec<PillContent>,
    requests: Vec<PillRequest>,
    material: Material,
    look: Option<Look>,
    owner: Option<HWND>,
    taskbar_created: u32,
    control: HWND,
    appbar: Option<Appbar>,
    _foreground_hook: Option<ForegroundHook>,
    fullscreen: bool,
    on_wake: Box<dyn FnMut(&mut Labels<'_>)>,
}

impl State {
    fn relayout(&mut self) {
        let Some(band) = taskbar::primary_band() else {
            self.pills.iter_mut().for_each(PillWindow::hide);
            return;
        };
        if self.owner != Some(band.window) || !self.pills.iter().all(PillWindow::is_alive) {
            self.attach_to(band.window);
        }
        self.fullscreen = fullscreen::foreground_hides_pills(band.window);
        if self.fullscreen {
            self.pills.iter_mut().for_each(PillWindow::hide);
            return;
        }
        self.refresh_look();
        let placements = self.placements(band.rect, band.dpi);
        for (pill, rect) in self.pills.iter_mut().zip(placements) {
            match rect {
                Some(rect) => pill.show_at(&self.glass, rect, band.dpi),
                None => pill.hide(),
            }
        }
    }

    fn placements(&self, band: Rect, dpi: Dpi) -> Vec<Option<Rect>> {
        let shown: Vec<usize> = (0..self.contents.len())
            .filter(|&index| !self.contents[index].label.is_empty())
            .collect();
        let requests: Vec<PillRequest> = shown.iter().map(|&index| self.requests[index]).collect();
        let mut placements = vec![None; self.contents.len()];
        for (index, rect) in
            shown
                .into_iter()
                .zip(place_pills(band, dpi, BandSpacing::DEFAULT, &requests))
        {
            placements[index] = rect;
        }
        placements
    }

    fn refresh_fullscreen(&mut self) {
        let Some(owner) = self.owner else {
            return;
        };
        if fullscreen::foreground_hides_pills(owner) != self.fullscreen {
            self.relayout();
        }
    }

    fn wake(&mut self) {
        let mut texts: Vec<String> = self
            .contents
            .iter()
            .map(|content| content.label.clone())
            .collect();
        let mut labels = Labels::new(&mut texts);
        (self.on_wake)(&mut labels);
        if !labels.changed() {
            return;
        }
        for (index, text) in texts.into_iter().enumerate() {
            if self.contents[index].label == text {
                continue;
            }
            if let Ok(width) = measure_one(&self.glass, &text, self.contents[index].priority) {
                self.requests[index] = width;
            }
            if let Some(pill) = self.pills.get_mut(index) {
                pill.set_label(&text);
            }
            self.contents[index].label = text;
        }
        self.relayout();
    }

    fn refresh_look(&mut self) {
        let look = self.material.current_look();
        if self.look == Some(look) {
            return;
        }
        let applied = self
            .pills
            .iter()
            .all(|pill| pill.apply_look(&self.glass, look).is_ok());
        self.look = applied.then_some(look);
    }

    fn attach_to(&mut self, taskbar: HWND) {
        self.pills.clear();
        self.appbar = None;
        self.appbar = Appbar::register(self.control);
        self.owner = None;
        self.look = None;
        let created: Result<Vec<_>> = self
            .contents
            .iter()
            .map(|content| PillWindow::create(self.instance, taskbar, &self.glass, &content.label))
            .collect();
        if let Ok(pills) = created {
            self.pills = pills;
            self.owner = Some(taskbar);
        }
    }
}

pub struct Shell {
    control: HWND,
}

impl Shell {
    pub fn create(
        contents: Vec<PillContent>,
        material: Material,
        on_wake: Box<dyn FnMut(&mut Labels<'_>)>,
    ) -> Result<Self> {
        // SAFETY: called once at startup, before any window exists.
        let _aware =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let instance = module_instance()?;
        register_class(
            instance,
            CONTROL_CLASS,
            Some(control_proc),
            HBRUSH::default(),
        )?;
        PillWindow::register(instance)?;
        let control = create_control_window(instance)?;
        listen_for_energy_saver(control);
        CONTROL.with(|cell| cell.set(Some(control)));
        // SAFETY: the message name is a static string.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let glass = Glass::new()?;
        let requests = measure(&glass, &contents)?;

        let mut state = State {
            pills: Vec::new(),
            glass,
            instance,
            contents,
            requests,
            material,
            look: None,
            owner: None,
            taskbar_created,
            control,
            appbar: None,
            _foreground_hook: ForegroundHook::install(Some(on_foreground_changed)),
            fullscreen: false,
            on_wake,
        };
        state.relayout();
        STATE.with(|cell| cell.replace(Some(state)));
        Ok(Self { control })
    }

    pub fn notifier(&self) -> Notifier {
        Notifier::new(self.control)
    }

    pub fn run(&self) -> Result<()> {
        run_message_loop()
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        drop(STATE.with(RefCell::take));
    }
}

pub fn ask_running_instance_to_quit() -> bool {
    // SAFETY: the class name is a static string and no window name is given.
    let Ok(control) = (unsafe { FindWindowW(CONTROL_CLASS, PCWSTR::null()) }) else {
        return false;
    };
    // SAFETY: WM_CLOSE carries no pointers, so posting it to another process is sound.
    unsafe { PostMessageW(Some(control), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

fn measure(glass: &Glass, contents: &[PillContent]) -> Result<Vec<PillRequest>> {
    contents
        .iter()
        .map(|content| measure_one(glass, &content.label, content.priority))
        .collect()
}

fn measure_one(glass: &Glass, label: &str, priority: u8) -> Result<PillRequest> {
    let width = glass.label_width_in_dips(label)?;
    Ok(PillRequest {
        width: dips_to_whole(width + 2.0 * LABEL_PADDING_DIPS),
        priority,
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pill widths are small positive numbers of device independent pixels"
)]
fn dips_to_whole(dips: f32) -> u32 {
    dips.ceil().max(0.0) as u32
}

fn create_control_window(instance: HINSTANCE) -> Result<HWND> {
    // SAFETY: the class is registered above and every pointer argument is null or static.
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROL_CLASS,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn listen_for_energy_saver(control: HWND) {
    let setting = GUID_POWER_SAVING_STATUS;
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

extern "system" fn on_foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let Some(control) = CONTROL.with(Cell::get) else {
        return;
    };
    // SAFETY: the message carries no pointers and `control` belongs to this thread.
    let _posted =
        unsafe { PostMessageW(Some(control), WM_FOREGROUND_CHANGED, WPARAM(0), LPARAM(0)) };
}

fn with_state(action: impl FnOnce(&mut State)) {
    STATE.with(|cell| {
        if let Ok(mut state) = cell.try_borrow_mut()
            && let Some(state) = state.as_mut()
        {
            action(state);
        }
    });
}

fn is_taskbar_created(message: u32) -> bool {
    let mut matches = false;
    with_state(|state| matches = message == state.taskbar_created);
    matches
}

fn schedule_relayout(control: HWND) {
    // SAFETY: `control` is this thread's window; a repeated call just restarts the timer.
    unsafe { SetTimer(Some(control), RELAYOUT_TIMER, RELAYOUT_DELAY_MS, None) };
}

extern "system" fn control_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_DESTROY => {
            // SAFETY: window procedures run on the thread that owns the message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RELAYOUT_TIMER => {
            // SAFETY: the timer was set on this window by `schedule_relayout`.
            let _killed = unsafe { KillTimer(Some(hwnd), RELAYOUT_TIMER) };
            with_state(State::relayout);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_APPBAR if wparam.0 == usize::try_from(ABN_FULLSCREENAPP).unwrap_or(usize::MAX) => {
            with_state(State::refresh_fullscreen);
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_FOREGROUND_CHANGED => {
            with_state(State::refresh_fullscreen);
            LRESULT(0)
        }
        WM_WAKE => {
            with_state(State::wake);
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            schedule_relayout(hwnd);
            LRESULT(1)
        }
        _ if is_taskbar_created(message) => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        // SAFETY: the arguments are passed through unchanged from the system.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
