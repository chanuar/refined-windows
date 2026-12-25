use std::cell::RefCell;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowW, KillTimer, PostMessageW, PostQuitMessage,
    RegisterWindowMessageW, SetTimer, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_SETTINGCHANGE, WM_TIMER, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::layout::{BandSpacing, PillRequest, place_pills};

use crate::notifier::{Labels, Notifier, WM_WAKE};
use crate::pill_window::PillWindow;
use crate::taskbar;
use crate::win32::{module_instance, register_class, run_message_loop};

const CONTROL_CLASS: PCWSTR = w!("RefinedWindows.Control");
const RELAYOUT_TIMER: usize = 1;
const RELAYOUT_DELAY_MS: u32 = 300;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    instance: HINSTANCE,
    requests: Vec<PillRequest>,
    owner: Option<HWND>,
    pills: Vec<PillWindow>,
    taskbar_created: u32,
    labels: Vec<String>,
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
        let placed = place_pills(band.rect, band.dpi, BandSpacing::DEFAULT, &self.requests);
        for (pill, rect) in self.pills.iter_mut().zip(placed) {
            match rect {
                Some(rect) => pill.show_at(rect),
                None => pill.hide(),
            }
        }
    }

    fn attach_to(&mut self, taskbar: HWND) {
        self.pills.clear();
        self.owner = None;
        let created: Result<Vec<_>> = self
            .requests
            .iter()
            .map(|_| PillWindow::create(self.instance, taskbar))
            .collect();
        if let Ok(pills) = created {
            self.pills = pills;
            self.owner = Some(taskbar);
            self.apply_labels();
        }
    }

    fn wake(&mut self) {
        let mut labels = Labels::new(&mut self.labels);
        (self.on_wake)(&mut labels);
        if labels.changed() {
            self.apply_labels();
        }
    }

    fn apply_labels(&self) {
        for (pill, label) in self.pills.iter().zip(&self.labels) {
            pill.set_label(label);
        }
    }
}

pub struct Shell {
    control: HWND,
}

impl Shell {
    pub fn create(
        requests: Vec<PillRequest>,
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
        // SAFETY: the message name is a static string.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };

        let labels = vec![String::new(); requests.len()];
        let mut state = State {
            instance,
            requests,
            labels,
            on_wake,
            owner: None,
            pills: Vec::new(),
            taskbar_created,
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
        WM_WAKE => {
            with_state(State::wake);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        _ if is_taskbar_created(message) => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        // SAFETY: the arguments are passed through unchanged from the system.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
