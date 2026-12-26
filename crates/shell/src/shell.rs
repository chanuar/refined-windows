use std::cell::RefCell;
use std::time::{Duration, Instant};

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
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_FOREGROUND, FindWindowW, KillTimer, OBJID_WINDOW, PostMessageW, PostQuitMessage,
    RegisterWindowMessageW, SetTimer, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_HOTKEY, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMER, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::hotkey::{Hotkey, Modifiers};
use refined_windows_core::layout::{
    BandSpacing, Dpi, PillRequest, Rect, dividers_between, place_pills,
};
use refined_windows_core::scene::{Action, Scene};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_ESCAPE,
    VK_LEFT, VK_RIGHT, VK_SPACE,
};

use crate::appearance::{Look, Material};
use crate::band_window::BandWindow;
use crate::control::{
    self, WM_FOREGROUND_CHANGED, WM_PANEL_CLICK, WM_PANEL_CLOSE, WM_PANEL_HOVER, WM_PANEL_KEY,
    WM_PILL_CLICK, WM_PILL_MENU, WM_TASKBAR_SHOWN,
};
use crate::event_hook::EventHook;
use crate::fullscreen::{self, Appbar, WM_APPBAR};
use crate::glass::Glass;
use crate::notifier::{Notifier, WM_WAKE};
use crate::panel_window::{Anchor, Click, PanelContent, PanelWindow, client_point};
use crate::pill_window::PillWindow;
use crate::presenter::{PillView, Pills, Presenter};
use crate::taskbar::{self, HiddenTaskbar};
use crate::win32::{module_instance, open_in_browser, register_class, run_message_loop};

const CONTROL_CLASS: PCWSTR = w!("RefinedWindows.Control");
const RELAYOUT_TIMER: usize = 1;
const RELAYOUT_DELAY_MS: u32 = 300;
const TICK_TIMER: usize = 2;
const MIN_TICK_MS: u32 = 250;
const REOPEN_GUARD: Duration = Duration::from_millis(300);
const HOTKEY_ID_I32: i32 = 1;
const SETTINGS_NAME: &str = "Ajustes de Refined Windows";
const HOTKEY_ID: usize = 1;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    pills: Vec<PillWindow>,
    glass: Glass,
    instance: HINSTANCE,
    priorities: Vec<u8>,
    views: Vec<Option<PillView>>,
    material: Material,
    look: Option<Look>,
    owner: Option<HWND>,
    taskbar_created: u32,
    control: HWND,
    appbar: Option<Appbar>,
    _foreground_hook: Option<EventHook>,
    own_taskbar: bool,
    band_window: Option<BandWindow>,
    hidden_taskbar: Option<HiddenTaskbar>,
    taskbar_show_hook: Option<EventHook>,
    fullscreen: bool,
    presenter: Box<dyn Presenter>,
    panel: Option<PanelWindow>,
    panel_closed: Option<(PanelContent, Instant)>,
    hotkey: Option<Hotkey>,
    recording_hotkey: bool,
}

impl State {
    fn relayout(&mut self) {
        self.lay_out_pills();
        self.schedule_tick();
    }

    fn schedule_tick(&self) {
        let visible = self.pills.iter().any(|pill| pill.shown_rect().is_some());
        match self
            .presenter
            .tick()
            .filter(|_| visible && !self.fullscreen)
        {
            Some(every) => {
                let milliseconds = u32::try_from(every.as_millis())
                    .unwrap_or(u32::MAX)
                    .max(MIN_TICK_MS);
                // SAFETY: `control` is this thread's window; a repeated call restarts the timer.
                unsafe { SetTimer(Some(self.control), TICK_TIMER, milliseconds, None) };
            }
            None => {
                // SAFETY: `control` is this thread's window; killing an unset timer only fails.
                let _killed = unsafe { KillTimer(Some(self.control), TICK_TIMER) };
            }
        }
    }

    fn tick(&mut self) {
        self.wake();
        self.refresh_panel();
        self.schedule_tick();
    }

    fn lay_out_pills(&mut self) {
        let Some(band) = taskbar::primary_band() else {
            self.hide_everything();
            return;
        };
        let own_taskbar = self.presenter.own_taskbar();
        let reopen = (self.owner != Some(band.window)
            || self.own_taskbar != own_taskbar
            || !self.pills.iter().all(PillWindow::is_alive))
        .then(|| self.attach_to(band.window, own_taskbar))
        .flatten();
        self.fullscreen = fullscreen::foreground_hides_pills(band.window);
        if self.fullscreen {
            self.close_panel();
            self.hide_everything();
            return;
        }
        self.refresh_look();
        let placements = self.placements(band.rect, band.dpi);
        if let Some(band_window) = self.band_window.as_mut() {
            band_window.show_at(
                &self.glass,
                band.rect,
                band.dpi,
                dividers_between(&placements),
            );
        }
        for (pill, rect) in self.pills.iter_mut().zip(placements) {
            match rect {
                Some(rect) => pill.show_at(&self.glass, rect, band.dpi),
                None => pill.hide(),
            }
        }
        if let Some(content) = reopen {
            self.open_panel(content);
        }
    }

    fn hide_everything(&mut self) {
        self.pills.iter_mut().for_each(PillWindow::hide);
        if let Some(band_window) = self.band_window.as_mut() {
            band_window.hide();
        }
    }

    fn taskbar_shown(&self, sender: WPARAM) {
        if let Some(hidden) = self
            .hidden_taskbar
            .as_ref()
            .filter(|hidden| hidden.sent(sender))
        {
            hidden.hide_again();
        }
    }

    fn placements(&self, band: Rect, dpi: Dpi) -> Vec<Option<Rect>> {
        let shown: Vec<(usize, PillRequest)> = self
            .views
            .iter()
            .zip(&self.priorities)
            .enumerate()
            .filter_map(|(index, (view, &priority))| {
                view.as_ref().map(|view| {
                    (
                        index,
                        PillRequest {
                            width: dips_to_whole(view.scene.size.width),
                            priority,
                        },
                    )
                })
            })
            .collect();
        let requests: Vec<PillRequest> = shown.iter().map(|&(_, request)| request).collect();
        let mut placements = vec![None; self.views.len()];
        for ((index, _), rect) in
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
        let mut pills = Pills::new(&mut self.views, self.glass.text());
        self.presenter.refresh(&mut pills);
        let changed = pills.into_changed();
        if changed.is_empty() {
            return;
        }
        for index in changed {
            if let (Some(pill), Some(view)) = (self.pills.get_mut(index), self.views.get(index)) {
                pill.set_view(view.as_ref());
            }
        }
        self.relayout();
        self.refresh_panel();
    }

    fn pill_clicked(&mut self, sender: WPARAM, lparam: LPARAM) {
        let Some(pill) = self.pills.iter().position(|window| window.sent(sender)) else {
            return;
        };
        match self
            .pills
            .get(pill)
            .and_then(|window| window.action_at(client_point(lparam)))
        {
            Some(action) => self.perform(&action),
            None => self.toggle(PanelContent::Pill(pill)),
        }
    }

    fn pill_menu(&mut self, sender: WPARAM) {
        let Some(pill) = self.pills.iter().position(|window| window.sent(sender)) else {
            return;
        };
        self.toggle(PanelContent::Settings { above: pill });
    }

    fn perform(&mut self, action: &Action) {
        match action {
            Action::OpenUrl(url) => {
                self.close_panel();
                open_in_browser(url);
            }
            Action::Toggle(_) => {
                self.presenter.act(action);
                self.wake();
                self.relayout();
                self.refresh_panel();
            }
            Action::RecordHotkey => self.start_recording(),
            Action::Media(_) => {
                self.presenter.act(action);
                self.refresh_panel();
            }
            Action::Quit => {
                // SAFETY: `control` is this thread's window; closing it ends the message loop.
                let _closed =
                    unsafe { PostMessageW(Some(self.control), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }

    fn use_hotkey(&mut self, hotkey: Hotkey) -> bool {
        let registered = register_hotkey(self.control, hotkey).is_ok();
        if registered {
            self.hotkey = Some(hotkey);
        } else if let Some(previous) = self.hotkey {
            let _restored = register_hotkey(self.control, previous);
        }
        self.presenter.hotkey_changed(hotkey, registered);
        registered
    }

    fn start_recording(&mut self) {
        unregister_hotkey(self.control);
        self.recording_hotkey = true;
        self.presenter.hotkey_recording(true);
        self.refresh_panel();
    }

    fn stop_recording(&mut self) {
        if !self.recording_hotkey {
            return;
        }
        self.recording_hotkey = false;
        if let Some(hotkey) = self.hotkey {
            let _restored = register_hotkey(self.control, hotkey);
        }
        self.presenter.hotkey_recording(false);
    }

    fn record_key(&mut self, modifiers: Modifiers, key: u16) {
        if key == VK_ESCAPE.0 {
            self.stop_recording();
            self.refresh_panel();
            return;
        }
        let Ok(hotkey) = Hotkey::from_virtual_key(modifiers, key) else {
            return;
        };
        self.recording_hotkey = false;
        self.presenter.hotkey_recording(false);
        self.use_hotkey(hotkey);
        self.refresh_panel();
    }

    fn hotkey_pressed(&mut self) {
        if self.panel.is_some() {
            self.close_panel();
            return;
        }
        if let Some(pill) = self.panel_pills().first().copied() {
            self.open_panel(PanelContent::Pill(pill));
        }
    }

    fn panel_key(&mut self, sender: WPARAM, pressed: LPARAM) {
        let Some(content) = self
            .panel
            .as_ref()
            .filter(|panel| panel.sent(sender))
            .map(|panel| panel.content)
        else {
            return;
        };
        let key = u16::try_from(pressed.0 & 0xFFFF).unwrap_or_default();
        let modifiers =
            Modifiers::from_bits(u8::try_from((pressed.0 >> 16) & 0xFF).unwrap_or_default());
        if self.recording_hotkey {
            self.record_key(modifiers, key);
            return;
        }
        if key == VK_ESCAPE.0 {
            self.close_panel();
            return;
        }
        let PanelContent::Pill(current) = content else {
            return;
        };
        let step = match VIRTUAL_KEY(key) {
            VK_LEFT => -1,
            VK_RIGHT => 1,
            VK_SPACE => {
                if let Some(action) = self.presenter.space_action(current) {
                    self.presenter.act(&action);
                }
                return;
            }
            _ => return,
        };
        let pills = self.panel_pills();
        let Some(position) = pills.iter().position(|pill| *pill == current) else {
            return;
        };
        let count = isize::try_from(pills.len()).unwrap_or(1);
        let next = (isize::try_from(position).unwrap_or(0) + step).rem_euclid(count);
        if let Some(&pill) = usize::try_from(next)
            .ok()
            .and_then(|index| pills.get(index))
            && pill != current
        {
            self.close_panel();
            self.open_panel(PanelContent::Pill(pill));
        }
    }

    fn panel_pills(&mut self) -> Vec<usize> {
        let shown: Vec<usize> = (0..self.pills.len())
            .filter(|index| {
                self.pills
                    .get(*index)
                    .is_some_and(|pill| pill.shown_rect().is_some())
            })
            .collect();
        shown
            .into_iter()
            .filter(|pill| self.presenter.panel(*pill, self.glass.text()).is_some())
            .collect()
    }

    fn toggle(&mut self, content: PanelContent) {
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.content == content)
        {
            self.close_panel();
            return;
        }
        if self
            .panel_closed
            .is_some_and(|(closed, at)| closed == content && at.elapsed() < REOPEN_GUARD)
        {
            return;
        }
        self.close_panel();
        self.open_panel(content);
    }

    fn panel_scene(&mut self, content: PanelContent) -> Option<Scene> {
        match content {
            PanelContent::Pill(pill) => self.presenter.panel(pill, self.glass.text()),
            PanelContent::Settings { .. } => self.presenter.settings(self.glass.text()),
        }
    }

    fn open_panel(&mut self, content: PanelContent) {
        let started = Instant::now();
        let pill = content.anchor_pill();
        let (Some(anchor), Some(taskbar)) = (self.anchor(pill), self.owner) else {
            return;
        };
        let owner = self.band_window.as_ref().map_or(taskbar, BandWindow::hwnd);
        let Some(scene) = self.panel_scene(content) else {
            return;
        };
        let look = self.material.current_look();
        if let Ok(panel) = PanelWindow::open(
            self.instance,
            owner,
            &self.glass,
            look,
            content,
            scene,
            &anchor,
        ) {
            match content {
                PanelContent::Pill(pill) => {
                    if let Some(Some(view)) = self.views.get(pill) {
                        panel.set_accessible_name(&view.name);
                    }
                }
                PanelContent::Settings { .. } => panel.set_accessible_name(SETTINGS_NAME),
            }
            let opened = match content {
                PanelContent::Pill(pill) => Some(pill),
                PanelContent::Settings { .. } => None,
            };
            self.presenter.panel_opened(opened, started.elapsed());
            self.panel = Some(panel);
        }
    }

    fn refresh_panel(&mut self) {
        let Some(content) = self.panel.as_ref().map(|panel| panel.content) else {
            return;
        };
        let (Some(anchor), Some(scene)) = (
            self.anchor(content.anchor_pill()),
            self.panel_scene(content),
        ) else {
            self.close_panel();
            return;
        };
        if let Some(panel) = self.panel.as_mut()
            && panel.update(&self.glass, scene, &anchor).is_err()
        {
            self.close_panel();
        }
    }

    fn close_panel(&mut self) {
        self.stop_recording();
        if let Some(panel) = self.panel.take() {
            self.panel_closed = Some((panel.content, Instant::now()));
        }
    }

    fn close_panel_from(&mut self, sender: WPARAM) {
        if self.panel.as_ref().is_some_and(|panel| panel.sent(sender)) {
            self.close_panel();
        }
    }

    fn hover_panel(&mut self, sender: WPARAM, lparam: LPARAM) {
        let point = (lparam.0 >= 0).then(|| client_point(lparam));
        if let Some(panel) = self.panel.as_mut().filter(|panel| panel.sent(sender)) {
            panel.hover(&self.glass, point);
        }
    }

    fn click_panel(&mut self, sender: WPARAM, lparam: LPARAM) {
        let Some(panel) = self.panel.as_ref().filter(|panel| panel.sent(sender)) else {
            return;
        };
        match panel.click(client_point(lparam)) {
            Click::Action(action) => self.perform(&action),
            Click::Outside => self.close_panel(),
            Click::Nothing => {}
        }
    }

    fn anchor(&self, pill: usize) -> Option<Anchor> {
        let band = taskbar::primary_band()?;
        Some(Anchor {
            pill: self.pills.get(pill)?.shown_rect()?,
            band: band.rect,
            dpi: band.dpi.value(),
        })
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
        let band_applied = self
            .band_window
            .as_ref()
            .is_none_or(|band| band.apply_look(&self.glass, look).is_ok());
        if let Some(panel) = &self.panel {
            let _applied = panel.apply_look(&self.glass, look);
        }
        self.look = (applied && band_applied).then_some(look);
    }

    fn attach_to(&mut self, taskbar: HWND, own_taskbar: bool) -> Option<PanelContent> {
        let open = self.panel.as_ref().map(|panel| panel.content);
        self.close_panel();
        self.pills.clear();
        self.taskbar_show_hook = None;
        self.hidden_taskbar = None;
        self.band_window = None;
        self.appbar = None;
        self.appbar = Appbar::register(self.control);
        self.owner = None;
        self.look = None;
        self.own_taskbar = own_taskbar;
        let pill_owner = if own_taskbar {
            self.take_over(taskbar)
        } else {
            taskbar
        };
        let flat = self.band_window.is_some();
        let created: Result<Vec<_>> = self
            .views
            .iter()
            .map(|_| PillWindow::create(self.instance, pill_owner, &self.glass))
            .collect();
        if let Ok(mut pills) = created {
            for (pill, view) in pills.iter_mut().zip(&self.views) {
                let _flat = pill.set_flat(flat);
                pill.set_view(view.as_ref());
            }
            self.pills = pills;
            self.owner = Some(taskbar);
        }
        open
    }

    fn take_over(&mut self, taskbar: HWND) -> HWND {
        let Ok(band_window) = BandWindow::create(self.instance, &self.glass) else {
            return taskbar;
        };
        let pill_owner = band_window.hwnd();
        self.band_window = Some(band_window);
        let hidden = HiddenTaskbar::hide(taskbar);
        self.taskbar_show_hook =
            EventHook::install(EVENT_OBJECT_SHOW, hidden.process(), Some(on_window_shown));
        self.hidden_taskbar = Some(hidden);
        pill_owner
    }
}

pub struct Shell {
    control: HWND,
}

impl Shell {
    pub fn create(
        priorities: Vec<u8>,
        material: Material,
        presenter: Box<dyn Presenter>,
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
        PanelWindow::register(instance)?;
        BandWindow::register(instance)?;
        let control = create_control_window(instance)?;
        listen_for_energy_saver(control);
        control::remember(control);
        // SAFETY: the message name is a static string.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let glass = Glass::new()?;
        let views = vec![None; priorities.len()];

        let mut state = State {
            pills: Vec::new(),
            glass,
            instance,
            priorities,
            views,
            material,
            look: None,
            owner: None,
            taskbar_created,
            control,
            appbar: None,
            _foreground_hook: EventHook::install(
                EVENT_SYSTEM_FOREGROUND,
                0,
                Some(on_foreground_changed),
            ),
            own_taskbar: false,
            band_window: None,
            hidden_taskbar: None,
            taskbar_show_hook: None,
            fullscreen: false,
            presenter,
            panel: None,
            panel_closed: None,
            hotkey: None,
            recording_hotkey: false,
        };
        state.relayout();
        STATE.with(|cell| cell.replace(Some(state)));
        Ok(Self { control })
    }

    pub fn use_hotkey(&self, hotkey: Hotkey) -> bool {
        let mut registered = false;
        with_state(|state| registered = state.use_hotkey(hotkey));
        registered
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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pill widths are small positive numbers of device independent pixels"
)]
fn dips_to_whole(dips: f32) -> u32 {
    dips.ceil().max(0.0) as u32
}

fn register_hotkey(control: HWND, hotkey: Hotkey) -> Result<()> {
    unregister_hotkey(control);
    let modifiers = HOT_KEY_MODIFIERS(u32::from(hotkey.modifiers.bits())) | MOD_NOREPEAT;
    // SAFETY: `control` is this thread's window and the id is private to it.
    unsafe {
        RegisterHotKey(
            Some(control),
            HOTKEY_ID_I32,
            modifiers,
            u32::from(hotkey.virtual_key()),
        )
    }
}

fn unregister_hotkey(control: HWND) {
    // SAFETY: `control` is this thread's window; unregistering an unused id only fails.
    let _unregistered = unsafe { UnregisterHotKey(Some(control), HOTKEY_ID_I32) };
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
    control::post(WM_FOREGROUND_CHANGED, WPARAM(0), LPARAM(0));
}

extern "system" fn on_window_shown(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && child == 0 {
        control::post(WM_TASKBAR_SHOWN, WPARAM(window.0 as usize), LPARAM(0));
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
        WM_TIMER if wparam.0 == TICK_TIMER => {
            with_state(State::tick);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RELAYOUT_TIMER => {
            // SAFETY: the timer was set on this window by `schedule_relayout`.
            let _killed = unsafe { KillTimer(Some(hwnd), RELAYOUT_TIMER) };
            with_state(State::relayout);
            LRESULT(0)
        }
        WM_PILL_CLICK => {
            with_state(|state| state.pill_clicked(wparam, lparam));
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 == HOTKEY_ID => {
            with_state(State::hotkey_pressed);
            LRESULT(0)
        }
        WM_PILL_MENU => {
            with_state(|state| state.pill_menu(wparam));
            LRESULT(0)
        }
        WM_PANEL_KEY => {
            with_state(|state| state.panel_key(wparam, lparam));
            LRESULT(0)
        }
        WM_PANEL_CLOSE => {
            with_state(|state| state.close_panel_from(wparam));
            LRESULT(0)
        }
        WM_PANEL_HOVER => {
            with_state(|state| state.hover_panel(wparam, lparam));
            LRESULT(0)
        }
        WM_PANEL_CLICK => {
            with_state(|state| state.click_panel(wparam, lparam));
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_state(State::close_panel);
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_APPBAR if wparam.0 == usize::try_from(ABN_FULLSCREENAPP).unwrap_or(usize::MAX) => {
            with_state(State::refresh_fullscreen);
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_TASKBAR_SHOWN => {
            with_state(|state| state.taskbar_shown(wparam));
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
