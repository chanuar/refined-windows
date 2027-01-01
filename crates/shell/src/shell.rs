mod autohiding;
mod cards;
mod clipboard_panel;
mod dragging;
mod flyouts;
mod keyboard;
mod previews;
mod requests;
mod screen_reader;
mod shortcuts;
mod sliding;
mod start;
mod start_keys;
mod tray_menu;
mod typing;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_STATECHANGE};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow,
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, FindWindowW, GetWindowThreadProcessId, KillTimer, OBJID_WINDOW,
    PostMessageW, PostQuitMessage, RegisterShellHookWindow, RegisterWindowMessageW, SetTimer,
    WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_POWERBROADCAST,
    WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use refined_windows_core::debounce::Patience;
use refined_windows_core::dock::{DockCommand, DockSpace, on_right_click};
use refined_windows_core::hotkey::{Hotkey, Shortcut};
use refined_windows_core::layout::{
    BandSpacing, Dpi, PillRequest, Rect, at_band_end, centered_in_band, dividers_between,
    place_pills, room_in_center,
};
use refined_windows_core::notifications::NotificationCommand;
use refined_windows_core::preferences::Preference;
use refined_windows_core::scene::{Action, Area, ColorMode, Point, Scene};
use refined_windows_core::slider::WheelTurns;

use crate::accessibility::Kind;
use crate::appearance::{self, Look, Material};
use crate::autohide::register_edge_trigger;
use crate::band_window::BandWindow;
use crate::card_windows::CardWindows;
use crate::control::{
    self, WM_ACCESSIBLE_FOCUS, WM_ACCESSIBLE_PRESS, WM_BAND_CLICK, WM_BAND_MENU, WM_CARET_ANSWER,
    WM_CLOCK_CHANGED, WM_DOCK_CHANGED, WM_EDGE_TOUCHED, WM_EXPLORER_ANSWER, WM_FOREGROUND_CHANGED,
    WM_FRAME, WM_OPEN_SETTINGS, WM_PANEL_CAPTURE_LOST, WM_PANEL_CHARACTER, WM_PANEL_CLICK,
    WM_PANEL_CLOSE, WM_PANEL_HOVER, WM_PANEL_KEY, WM_PANEL_MENU, WM_PANEL_PRESS, WM_PANEL_WHEEL,
    WM_PASTED, WM_PILL_CAPTURE_LOST, WM_PILL_CLICK, WM_PILL_HOVER, WM_PILL_MENU, WM_PILL_MIDDLE,
    WM_PILL_PRESS, WM_PILL_WHEEL, WM_TASKBAR_MOVED, WM_TASKBAR_SHOWN, WM_WINDOW_MOVED,
};
use crate::deferred;
use crate::event_hook::EventHook;
use crate::explorer_answers;
use crate::foreground::{give_keyboard_to, program_in_front};
use crate::frames::Frames;
use crate::fullscreen::{self, Appbar, WM_APPBAR};
use crate::glass::{Glass, PillShape};
use crate::launch::launch_in_browser;
use crate::notifier::{self, Notifier, WM_WAKE};
use crate::panel_visual::animations_enabled;
use crate::panel_window::{Anchor, Click, PanelContent, PanelSpot, PanelWindow, room_for_panels};
use crate::picture_window::PictureWindow;
use crate::pill_window::{PillWindow, scale_of};
use crate::power_events;
use crate::presenter::{PillView, Pills, Presenter};
use crate::preview_window::PreviewWindow;
use crate::secondary_band::{self, BandStyle, DockSpot, SecondaryBand};
use crate::settle_timer;
use crate::taskbar::{self, Band, HiddenTaskbar};
use crate::watched_app::mark_taskbar_replaced;
use crate::win32::{
    client_point, is_foreground, module_instance, register_class, run_message_loop, window_title,
};
use crate::window_contact::any_window_touches;

pub(crate) const CONTROL_CLASS: PCWSTR = w!("RefinedWindows.Control");
const RELAYOUT_TIMER: usize = 1;
const RELAYOUT_PATIENCE: Patience = Patience {
    quiet: Duration::from_millis(300),
    longest: Duration::from_millis(1500),
};
const TICK_TIMER: usize = 2;
const DOCK_TIMER: usize = 3;
const DOCK_PATIENCE: Patience = Patience {
    quiet: Duration::from_millis(40),
    longest: Duration::from_millis(400),
};
const PREVIEW_SHOW_TIMER: usize = 4;
const PREVIEW_HIDE_TIMER: usize = 5;
const ISLANDS_TIMER: usize = 6;
const ISLANDS_PATIENCE: Patience = Patience {
    quiet: Duration::from_millis(40),
    longest: Duration::from_millis(200),
};
const AUTOHIDE_TIMER: usize = 7;
const SLIDE_TIMER: usize = 8;
const DISPLAY_SETTLE_TIMER: usize = 9;
const DISPLAY_SETTLE_MS: u32 = 2000;
const PANEL_CLOSE_TIMER: usize = 11;
const PANEL_CLOSE_MS: u32 = 150;
const CARD_TIMER: usize = 12;
const BAND_FADE_TIMER: usize = 13;
const BAND_FADE_FRAME_MS: u32 = 15;
const TRAY_MENU_TIMER: usize = 14;
const FLYOUT_TIMER: usize = 15;
const PANEL_TURN_TIMER: usize = 16;
const SPARE_MEMORY_TIMER: usize = 17;
const SPARE_MEMORY_MS: u32 = 3_000;
const START_KEY_TIMER: usize = 18;
const PASTE_TIMER: usize = 19;
const CARET_TIMER: usize = 20;
const DOCK_SETTLE_TIMER: usize = 21;
const REEL_TIMER: usize = 22;
const CARD_TURN_TIMER: usize = 23;
const CARD_LEAVES_TIMER: usize = 24;
const FIGURE_LANDS_TIMER: usize = 25;
const AFTER_FULLSCREEN_TIMER: usize = 26;
/// By then Windows has put another window in front.
const AFTER_FULLSCREEN_MS: u32 = 300;
const PANEL_TURN_MS: u32 = 260;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BandMode {
    Merged,
    Islands,
}

impl BandMode {
    const fn from_merged(merged: bool) -> Self {
        if merged { Self::Merged } else { Self::Islands }
    }

    const fn merged(self) -> bool {
        matches!(self, Self::Merged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BandClick {
    x: i32,
    band: Rect,
    dpi: Dpi,
}

impl BandClick {
    const fn on_band(band: Rect, dpi: Dpi, client_x: i32) -> Self {
        Self {
            x: band.left + client_x,
            band,
            dpi,
        }
    }

    const fn anchor(self) -> Anchor {
        Anchor {
            pill: Rect {
                left: self.x,
                top: self.band.top,
                right: self.x,
                bottom: self.band.bottom,
            },
            band: self.band,
            dpi: self.dpi.value(),
            beside_text: None,
        }
    }
}

const SHELL_WINDOW_CREATED: usize = 1;
const SHELL_WINDOW_DESTROYED: usize = 2;
const SHELL_WINDOW_ACTIVATED: usize = 4;
const SHELL_REDRAW: usize = 6;
const SHELL_RUDE_APP_ACTIVATED: usize = 0x8004;
const SHELL_FLASH: usize = 0x8006;
const MIN_TICK_MS: u32 = 250;
const FULL_CHECK_EVERY: Duration = Duration::from_secs(10);
/// So that a tick that comes a little early does not leave the check for the next one.
const TICK_SLACK: Duration = Duration::from_millis(250);
const MAIN_DOCK: usize = 0;
const REOPEN_GUARD: Duration = Duration::from_millis(300);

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
    color_mode: Option<ColorMode>,
    owner: Option<HWND>,
    taskbar_created: u32,
    control: HWND,
    appbar: Option<Appbar>,
    _foreground_hook: Option<EventHook>,
    own_taskbar: bool,
    band_window: Option<BandWindow>,
    hidden_taskbar: Option<HiddenTaskbar>,
    taskbar_show_hook: Option<EventHook>,
    dock: Option<PillWindow>,
    dock_view: Option<PillView>,
    preview: Option<PreviewWindow>,
    frames: Frames,
    hover_point: Option<Point>,
    preview_source: Option<(usize, Point)>,
    /// Where a click opened the preview.
    chosen_from: Option<(usize, Area)>,
    /// Where a click closed it. It stays closed until the pointer goes to another app.
    dismissed_from: Option<(usize, Area)>,
    dock_menu_point: Option<Point>,
    band_click: Option<BandClick>,
    status: Option<PillWindow>,
    status_view: Option<PillView>,
    secondaries: Vec<SecondaryBand>,
    hover_dock: usize,
    menu_dock: usize,
    band_mode: BandMode,
    islands_hook: Option<EventHook>,
    flashing: Vec<u64>,
    titles: HashMap<u64, String>,
    dock_hooks: Vec<EventHook>,
    shell_hook_message: u32,
    fullscreen: bool,
    last_full_check: Instant,
    ticks_every: Option<Duration>,
    presenter: Box<dyn Presenter>,
    panel: Option<PanelWindow>,
    closing_panel: Option<PanelWindow>,
    panel_closed: Option<(PanelContent, Instant)>,
    program_before: Option<HWND>,
    wheel: WheelTurns,
    tray_menu: Option<tray_menu::OpenMenu>,
    closing_flyout: Option<flyouts::ClosingFlyout>,
    start: start::StartState,
    start_keys: Option<start_keys::StartKeys>,
    start_tap: Option<start_keys::KeyTap>,
    typing: typing::TypingState,
    clipboard: clipboard_panel::ClipboardState,
    shortcuts: shortcuts::Shortcuts,
    autohide: Option<autohiding::AutoHiding>,
    cards: CardWindows,
    requests: requests::RequestState,
    clicked_status: Option<HWND>,
    icon_drag: dragging::IconDrag,
}

impl State {
    fn relayout(&mut self) {
        self.glass.set_text_percent(appearance::text_percent());
        let recolored = self.refresh_color_mode();
        self.lay_out_pills();
        if recolored {
            self.refresh_panel();
        }
        self.keep_drag_in_step();
        self.sync_start_keys();
        self.sync_request_card();
    }

    fn schedule_tick(&mut self) {
        let any_bar_shown = self
            .pills
            .iter()
            .chain(&self.status)
            .any(|pill| pill.shown_rect().is_some())
            || self.secondaries.iter().any(SecondaryBand::shows_status);
        let display_is_on = power_events::display_is_on();
        self.presenter.shown_changed(any_bar_shown && display_is_on);
        let in_sight = any_bar_shown || self.requests.shows_a_card();
        let every = self.presenter.tick();
        let every = every.filter(|_| in_sight && display_is_on);
        if std::mem::replace(&mut self.ticks_every, every) == every {
            return;
        }
        match every {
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

    fn follow_own_taskbar(&mut self) {
        if self.presenter.own_taskbar() != self.own_taskbar {
            self.relayout();
        }
    }

    /// Windows does not tell every change of its windows, so now and then all is looked at again.
    fn full_check_due(&mut self) -> bool {
        let is_due = self.last_full_check.elapsed() + TICK_SLACK >= FULL_CHECK_EVERY;
        if is_due {
            self.last_full_check = Instant::now();
        }
        is_due
    }

    fn tick(&mut self) {
        if self.fullscreen {
            self.follow_own_taskbar();
            self.refresh_status();
            self.refresh_fullscreen();
        } else {
            if self.full_check_due() {
                self.hide_taskbars_again();
                if self.band_window.is_some() && self.presenter.dock_outdated() {
                    self.refresh_dock();
                }
                self.relayout();
            }
            self.wake();
            self.refresh_fullscreen();
        }
        self.schedule_tick();
    }

    fn lay_out_pills(&mut self) {
        let placed = self
            .place_everything()
            .filter(|_| power_events::display_is_on());
        let in_sight: Vec<bool> = self
            .views
            .iter()
            .enumerate()
            .map(|(pill, view)| {
                placed.as_ref().is_some_and(|rects| {
                    view.is_none() || rects.get(pill).is_some_and(Option::is_some)
                })
            })
            .collect();
        self.presenter.pills_in_sight(placed.is_some(), &in_sight);
    }

    fn place_everything(&mut self) -> Option<Vec<Option<Rect>>> {
        let Some(band) = self.band() else {
            self.hide_preview();
            self.hide_main_bar();
            self.secondaries.iter_mut().for_each(SecondaryBand::hide);
            return None;
        };
        let own_taskbar = self.presenter.own_taskbar();
        let attach = self.owner != Some(band.window)
            || self.own_taskbar != own_taskbar
            || !self.pills.iter().all(PillWindow::is_alive);
        let reopen = attach
            .then(|| self.attach_to(band.window, own_taskbar))
            .flatten();
        let band = if attach {
            self.band().unwrap_or(band)
        } else {
            band
        };
        let was_fullscreen = self.fullscreen;
        self.fullscreen = fullscreen::hides_pills(band.monitor);
        if was_fullscreen && !self.fullscreen {
            self.schedule(AFTER_FULLSCREEN_TIMER, AFTER_FULLSCREEN_MS);
        }
        self.refresh_look();
        self.lay_out_secondaries();
        if self.fullscreen {
            if self.panel_is_on(band.monitor) {
                self.close_panel();
            }
            self.cards.clear();
            self.hide_main_preview();
            self.hide_main_bar();
            self.hide_for_fullscreen();
            self.follow_moving_windows();
            return None;
        }
        if self.out_of_sight(band) {
            self.hide_main_preview();
            self.hide_main_bar();
            self.place_edge_trigger(band);
            return None;
        }
        let placements = self.placements(band.rect, band.dpi);
        if let Some(band_window) = self.band_window.as_mut() {
            band_window.show_at(
                &self.glass,
                band.rect,
                band.dpi,
                dividers_between(&placements),
            );
        }
        for (pill, rect) in self.pills.iter_mut().zip(&placements) {
            match rect {
                Some(rect) => pill.show_at(&self.glass, *rect, band.dpi),
                None => pill.hide(),
            }
        }
        self.sync_islands();
        self.place_dock();
        self.place_status();
        if let Some(content) = reopen {
            self.open_panel(content);
        }
        Some(placements)
    }

    fn panel_is_on(&self, monitor: Rect) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.anchor.band.overlaps(monitor))
    }

    fn lay_out_secondaries(&mut self) {
        if self.band_window.is_none() {
            self.secondaries.clear();
            return;
        }
        let islands = self.presenter.taskbar_islands();
        let bands = self.secondary_bands();
        let (instance, glass, look) = (self.instance, &self.glass, self.look);
        let status_view = self.status_view.as_ref();
        let changed = secondary_band::sync(&mut self.secondaries, &bands, |band| {
            let style = BandStyle {
                merged: !islands || any_window_touches(band.rect),
                look,
            };
            SecondaryBand::create(instance, glass, band, &style, status_view)
        });
        self.sync_secondary_autohide();
        for secondary in &mut self.secondaries {
            secondary.lay_out(&self.glass);
        }
        if changed {
            schedule_dock_refresh(self.control);
        }
    }

    fn refresh_dock(&mut self) {
        let mut views = if self.band_window.is_some() {
            let spaces = self.dock_spaces();
            self.presenter
                .docks(self.glass.text(), &self.flashing, &spaces)
        } else {
            Vec::new()
        }
        .into_iter();
        let view = views.next();
        for secondary in &mut self.secondaries {
            secondary.set_dock_view(&self.glass, views.next());
        }
        if view != self.dock_view {
            let spacing = self.pill_spacing();
            self.dock_view = view;
            if let Some(dock) = self.dock.as_mut() {
                dock.set_view(self.dock_view.as_ref());
            }
            if self.owner.is_some() && self.pill_spacing() != spacing {
                self.lay_out_pills();
            }
            self.place_dock();
            self.refresh_merge();
        }
        if self.preview_anchor().is_some() {
            self.refresh_open_preview();
        }
        self.keep_drag_in_step();
        self.settle_docks_later();
    }

    fn settle_docks_later(&self) {
        let docks = self
            .dock
            .iter()
            .chain(self.secondaries.iter().map(SecondaryBand::dock));
        if let Some(wait) = docks.filter_map(PillWindow::settles_in).max() {
            self.schedule(DOCK_SETTLE_TIMER, autohiding::milliseconds(wait));
        }
    }

    fn settle_docks(&mut self) {
        self.place_dock();
        for secondary in &mut self.secondaries {
            secondary.place_dock(&self.glass);
        }
    }

    fn dock_spaces(&self) -> Vec<DockSpace> {
        let status_width = self
            .status_view
            .as_ref()
            .map_or(0, |view| dips_to_whole(view.scene.size.width));
        let space = |monitor: Rect, band: Rect, dpi: Dpi| DockSpace {
            monitor,
            width: room_in_center(band, dpi, BandSpacing::DEFAULT, status_width),
        };
        taskbar::primary_band()
            .map(|band| space(band.monitor, band.rect, band.dpi))
            .into_iter()
            .chain(
                self.secondaries
                    .iter()
                    .map(|secondary| space(secondary.monitor(), secondary.rect(), secondary.dpi())),
            )
            .collect()
    }

    fn pill_spacing(&self) -> BandSpacing {
        self.dock_view
            .as_ref()
            .map_or(BandSpacing::DEFAULT, |view| {
                BandSpacing::DEFAULT.leaving_center(dips_to_whole(view.scene.size.width))
            })
    }

    fn dock_sent(&self, sender: WPARAM) -> Option<usize> {
        if self.dock.as_ref().is_some_and(|dock| dock.sent(sender)) {
            return Some(0);
        }
        self.secondaries
            .iter()
            .position(|secondary| secondary.dock().sent(sender))
            .map(|index| index + 1)
    }

    fn dock_window(&self, dock: usize) -> Option<&PillWindow> {
        match dock.checked_sub(1) {
            None => self.dock.as_ref(),
            Some(index) => self.secondaries.get(index).map(SecondaryBand::dock),
        }
    }

    fn dock_spot(&self, dock: usize) -> Option<DockSpot<'_>> {
        let Some(index) = dock.checked_sub(1) else {
            let band = self.band().filter(|_| !self.fullscreen)?;
            return Some(DockSpot {
                window: self.dock.as_ref()?,
                band: band.rect,
                dpi: band.dpi,
            });
        };
        self.secondaries.get(index)?.dock_spot()
    }

    fn status_sent(&self, sender: WPARAM) -> Option<&PillWindow> {
        self.status
            .iter()
            .chain(self.secondaries.iter().map(SecondaryBand::status))
            .find(|status| status.sent(sender))
    }

    fn band_shape(&self) -> PillShape {
        if self.band_mode.merged() {
            PillShape::Flat
        } else {
            PillShape::Round
        }
    }

    fn wants_merged(&self) -> bool {
        !self.presenter.taskbar_islands()
            || self.band().is_none_or(|band| any_window_touches(band.rect))
    }

    fn sync_islands(&mut self) {
        self.follow_moving_windows();
        self.refresh_merge();
    }

    /// Windows also runs this hook each time the pointer moves, so there is none while a game is in
    /// front.
    fn follow_moving_windows(&mut self) {
        let islands = self.band_window.is_some() && self.presenter.taskbar_islands();
        let in_a_game = self.fullscreen
            && self
                .band()
                .is_some_and(|band| fullscreen::is_front_window_on(band.monitor));
        if !islands || in_a_game {
            self.islands_hook = None;
        } else if self.islands_hook.is_none() {
            self.islands_hook =
                EventHook::install(EVENT_OBJECT_LOCATIONCHANGE, 0, Some(on_window_moved));
            settle_timer::request(self.control, ISLANDS_TIMER, ISLANDS_PATIENCE);
        }
    }

    fn refresh_merge(&mut self) {
        if self.band_window.is_none() {
            return;
        }
        self.refresh_secondary_merge();
        let merged = self.wants_merged();
        if merged == self.band_mode.merged() {
            return;
        }
        self.band_mode = BandMode::from_merged(merged);
        if let Some(band_window) = &mut self.band_window {
            band_window.aim_light(&self.glass, None);
            band_window.fade(merged, animations_enabled());
        }
        self.step_band_fades();
        let shape = self.band_shape();
        for pill in self
            .pills
            .iter_mut()
            .chain(self.dock.as_mut())
            .chain(self.status.as_mut())
        {
            let _shaped = pill.set_shape(shape);
        }
        if let Some(look) = self.look {
            for pill in self.pills.iter().chain(&self.dock).chain(&self.status) {
                let _applied = pill.apply_look(&self.glass, look);
            }
        }
        self.lay_out_pills();
    }

    fn refresh_secondary_merge(&mut self) {
        let islands = self.presenter.taskbar_islands();
        let animate = animations_enabled();
        for secondary in &mut self.secondaries {
            let merged = !islands || any_window_touches(secondary.rect());
            secondary.set_merged(&self.glass, merged, self.look, animate);
        }
        self.step_band_fades();
    }

    fn step_band_fades(&mut self) {
        let mut running = self.band_window.as_mut().is_some_and(BandWindow::step_fade);
        for secondary in &mut self.secondaries {
            running |= secondary.step_fade();
        }
        if running {
            self.schedule(BAND_FADE_TIMER, BAND_FADE_FRAME_MS);
        }
    }

    fn refresh_status(&mut self) {
        let view = if self.band_window.is_some() {
            self.presenter.status(self.glass.text())
        } else {
            None
        };
        if view == self.status_view {
            return;
        }
        self.status_view = view;
        if let Some(status) = self.status.as_mut() {
            status.set_view(self.status_view.as_ref());
        }
        for secondary in &mut self.secondaries {
            secondary.set_status_view(&self.glass, self.status_view.as_ref());
        }
        self.place_status();
    }

    fn place_status(&mut self) {
        let band = self.band();
        let out_of_sight = self.fullscreen || self.tucked_away();
        let Some(status) = self.status.as_mut() else {
            return;
        };
        let (Some(band), Some(view), false) = (band, self.status_view.as_ref(), out_of_sight)
        else {
            status.hide();
            return;
        };
        let width = dips_to_whole(view.scene.size.width);
        let rect = at_band_end(band.rect, band.dpi, BandSpacing::DEFAULT, width);
        status.show_at(&self.glass, rect, band.dpi);
    }

    fn highlight_hovered(&mut self, sender: WPARAM, lparam: LPARAM) {
        let client = (lparam.0 != -1).then(|| client_point(lparam));
        if self.hover_card(sender, client) || self.hover_request_card(sender, client) {
            return;
        }
        if let Some(preview) = self.preview.as_mut().filter(|preview| preview.sent(sender)) {
            preview.hover(&self.glass, client);
            return;
        }
        let window = self
            .pills
            .iter_mut()
            .chain(self.dock.iter_mut())
            .chain(self.status.iter_mut())
            .chain(
                self.secondaries
                    .iter_mut()
                    .flat_map(SecondaryBand::pills_mut),
            )
            .find(|window| window.sent(sender));
        if let Some(window) = window {
            window.hover(&self.glass, client);
        }
        self.light_band(sender, client);
    }

    fn light_band(&mut self, sender: WPARAM, client: Option<(i32, i32)>) {
        if let Some(secondary) = self
            .secondaries
            .iter_mut()
            .find(|secondary| secondary.dock().sent(sender))
        {
            secondary.light_band(&self.glass, client);
            return;
        }
        let Some(dock) = self.dock.as_ref().filter(|dock| dock.sent(sender)) else {
            return;
        };
        if let Some(band_window) = self.band_window.as_mut() {
            let target = client
                .filter(|_| self.band_mode.merged())
                .and_then(|client| band_window.point_under(dock, client));
            band_window.aim_light(&self.glass, target);
        }
    }

    fn menu_open(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| {
            matches!(
                panel.content,
                PanelContent::DockMenu | PanelContent::BandMenu
            )
        })
    }

    fn schedule(&self, timer: usize, milliseconds: u32) {
        // SAFETY: `control` is this thread's window; setting a timer again only restarts it.
        let _set = unsafe { SetTimer(Some(self.control), timer, milliseconds, None) };
    }

    fn cancel(&self, timer: usize) {
        // SAFETY: `control` is this thread's window; killing a timer that is not set only fails.
        let _killed = unsafe { KillTimer(Some(self.control), timer) };
    }

    fn place_dock(&mut self) {
        let band = self.band();
        let out_of_sight = self.fullscreen || self.tucked_away();
        let Some(dock) = self.dock.as_mut() else {
            return;
        };
        let (Some(band), Some(view), false) = (band, self.dock_view.as_ref(), out_of_sight) else {
            dock.hide();
            return;
        };
        let width = dips_to_whole(view.scene.size.width);
        let rect = centered_in_band(band.rect, band.dpi, BandSpacing::DEFAULT, width);
        dock.show_at(&self.glass, rect, band.dpi);
    }

    fn shell_event(&mut self, code: WPARAM, window: LPARAM) {
        let handle = HWND(window.0 as *mut c_void);
        let window = window.0.cast_unsigned() as u64;
        match code.0 {
            SHELL_FLASH => self.mark_flashing(window),
            SHELL_REDRAW => {
                let title = window_title(handle);
                let unchanged = self.titles.insert(window, title.clone()) == Some(title);
                let flashes = unchanged && !is_foreground(handle);
                if flashes {
                    self.mark_flashing(window);
                } else if self.preview_anchor().is_none() {
                    return;
                }
            }
            SHELL_WINDOW_CREATED | SHELL_WINDOW_ACTIVATED | SHELL_RUDE_APP_ACTIVATED => {
                self.flashing.retain(|flashing| *flashing != window);
                self.titles.insert(window, window_title(handle));
            }
            SHELL_WINDOW_DESTROYED => {
                self.flashing.retain(|flashing| *flashing != window);
                self.titles.remove(&window);
            }
            _ => {}
        }
        schedule_dock_refresh(self.control);
    }

    fn window_moved(&mut self) {
        if !self.secondaries.is_empty() {
            schedule_dock_refresh(self.control);
        }
    }

    fn mark_flashing(&mut self, window: u64) {
        if !self.flashing.contains(&window) {
            self.flashing.push(window);
        }
    }

    fn hide_main_bar(&mut self) {
        if let Some(status) = self.status.as_mut() {
            status.hide();
        }
        if let Some(dock) = self.dock.as_mut() {
            dock.hide();
        }
        self.pills.iter_mut().for_each(PillWindow::hide);
        if let Some(band_window) = self.band_window.as_mut() {
            band_window.hide();
        }
    }

    fn hide_taskbars_again(&self) {
        self.hidden_taskbar
            .iter()
            .for_each(HiddenTaskbar::hide_again);
        self.secondaries
            .iter()
            .for_each(SecondaryBand::hide_taskbar_again);
    }

    fn taskbar_shown(&self, sender: WPARAM) {
        if let Some(hidden) = self
            .hidden_taskbar
            .as_ref()
            .filter(|hidden| hidden.sent(sender))
        {
            hidden.hide_again();
            return;
        }
        if let Some(secondary) = self
            .secondaries
            .iter()
            .find(|secondary| secondary.is_hiding(sender))
        {
            secondary.hide_taskbar_again();
            return;
        }
        if self.band_window.is_some()
            && taskbar::is_secondary_taskbar(HWND(sender.0 as *mut c_void))
        {
            schedule_relayout(self.control);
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
                .zip(place_pills(band, dpi, self.pill_spacing(), &requests))
        {
            placements[index] = rect;
        }
        placements
    }

    fn refresh_fullscreen(&mut self) {
        let Some(band) = self.owner.and_then(|_| self.band()) else {
            return;
        };
        let primary_changed = fullscreen::hides_pills(band.monitor) != self.fullscreen;
        if primary_changed
            || self
                .secondaries
                .iter()
                .any(SecondaryBand::fullscreen_changed)
        {
            self.relayout();
            self.show_new_cards();
        }
    }

    fn foreground_changed(&mut self) {
        self.refresh_fullscreen();
        self.follow_moving_windows();
        self.close_panel_left_behind();
    }

    fn close_panel_left_behind(&mut self) {
        if self.tray_menu.is_some() || self.closing_flyout.is_some() {
            return;
        }
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| !panel.is_in_front())
        {
            self.close_panel();
        }
    }

    fn wake(&mut self) {
        self.follow_own_taskbar();
        if self.refresh_views() {
            self.relayout();
        }
        self.refresh_status();
        self.refresh_panel();
        self.follow_search();
        self.paste_if_ready();
        self.ask_for_a_folder();
        self.show_new_cards();
        self.sync_request_card();
    }

    /// Says whether a pill needs another place.
    fn refresh_views(&mut self) -> bool {
        let mut pills = Pills::new(&mut self.views, self.glass.text());
        self.presenter.refresh(&mut pills);
        let changed = pills.into_changed();
        let mut moves = false;
        for index in changed {
            if let (Some(pill), Some(view)) = (self.pills.get_mut(index), self.views.get(index)) {
                let stays = view
                    .as_ref()
                    .is_some_and(|view| pill.redraw_in_place(&self.glass, view));
                if !stays {
                    pill.set_view(view.as_ref());
                    moves = true;
                }
            }
        }
        moves
    }

    fn refresh_color_mode(&mut self) -> bool {
        let mode = appearance::color_mode();
        let previous = self.color_mode.replace(mode);
        if previous == Some(mode) {
            return false;
        }
        let _applied = self.glass.set_mode(mode);
        self.presenter.color_mode_changed(mode);
        if previous.is_some() {
            self.repaint_in_new_colors();
        }
        previous.is_some()
    }

    fn clock_changed(&mut self) {
        self.presenter.clock_changed();
        self.wake();
    }

    fn windows_settings_changed(&mut self) {
        if self.presenter.windows_settings_changed() {
            self.refresh_views();
            self.refresh_dock();
            self.refresh_status();
            self.refresh_panel();
        }
    }

    fn repaint_in_new_colors(&mut self) {
        self.hide_preview();
        for pill in self
            .pills
            .iter_mut()
            .chain(self.dock.as_mut())
            .chain(self.status.as_mut())
            .chain(
                self.secondaries
                    .iter_mut()
                    .flat_map(SecondaryBand::pills_mut),
            )
        {
            pill.invalidate();
        }
        self.refresh_views();
        self.refresh_dock();
        self.refresh_status();
        self.dress_request_card();
    }

    fn pill_clicked(&mut self, sender: WPARAM, lparam: LPARAM) {
        let client = client_point(lparam);
        if self.click_card(sender, client) || self.click_request_card(sender, client) {
            return;
        }
        if let Some(preview) = self.preview.as_ref().filter(|preview| preview.sent(sender)) {
            let action = preview.action_at(client_point(lparam));
            let closes_a_window = matches!(action, Some(Action::Dock(DockCommand::CloseWindow(_))));
            if !closes_a_window {
                self.hover_point = None;
                self.fade_away_preview();
            }
            if let Some(action) = action {
                self.perform(&action);
            }
            return;
        }
        if let Some(status) = self.status_sent(sender) {
            let action = status.action_at(client_point(lparam));
            self.clicked_status = Some(status.hwnd());
            if let Some(action) = action {
                self.perform(&action);
            }
            return;
        }
        if let Some(dock) = self.dock_sent(sender) {
            let client = client_point(lparam);
            let action = self
                .dock_window(dock)
                .and_then(|window| window.action_at(client));
            if matches!(action, Some(Action::Dock(DockCommand::ChooseWindow(_)))) {
                self.choose_window(dock, client);
                return;
            }
            self.hide_preview();
            self.dismissed_from = self
                .dock_window(dock)
                .and_then(|window| window.slot_at(window.scene_point(client)?))
                .map(|slot| (dock, slot));
            if action == Some(Action::Dock(DockCommand::OpenStart))
                && self.presenter.has_start_menu()
            {
                self.toggle_start(dock);
            } else if let Some(action) = action {
                if let Action::Dock(DockCommand::Launch(app)) = &action {
                    self.launch_from(dock, app);
                }
                self.perform(&action);
            }
            return;
        }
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

    fn pill_menu(&mut self, sender: WPARAM, lparam: LPARAM) {
        if let Some(dock) = self.dock_sent(sender) {
            let client = client_point(lparam);
            let window = self.dock_window(dock);
            let point = window.and_then(|window| window.scene_point(client));
            let command = match window.and_then(|window| window.action_at(client)) {
                Some(Action::Dock(command)) => on_right_click(&command),
                _ => None,
            };
            self.menu_dock = dock;
            self.dock_menu_point = point;
            self.hover_point = None;
            self.cancel(PREVIEW_SHOW_TIMER);
            self.hide_preview();
            self.close_panel();
            if let Some(command) = command {
                self.perform(&Action::Dock(command));
                return;
            }
            self.open_panel(PanelContent::DockMenu);
            return;
        }
        let Some(pill) = self.pills.iter().position(|window| window.sent(sender)) else {
            return;
        };
        self.toggle(PanelContent::Settings {
            above: PanelSpot::Pill(pill),
        });
    }

    fn band_menu(&mut self, sender: WPARAM, lparam: LPARAM) {
        let Some(click) = self.band_click_at(sender, client_point(lparam).0) else {
            return;
        };
        self.band_click = Some(click);
        self.hover_point = None;
        self.cancel(PREVIEW_SHOW_TIMER);
        self.hide_preview();
        self.close_panel();
        self.open_panel(PanelContent::BandMenu);
    }

    fn thread_answered(&mut self, message: u32) {
        match message {
            WM_FRAME => self.step_preview(),
            WM_CARET_ANSWER => self.caret_answered(),
            WM_EXPLORER_ANSWER => {
                self.sync_autohide();
                self.relayout();
                self.show_new_cards();
            }
            _ => self.text_pasted(),
        }
    }

    fn display_changed(&mut self) {
        self.close_panel();
        self.band_click = None;
    }

    fn band_click_at(&self, sender: WPARAM, client_x: i32) -> Option<BandClick> {
        let window = self
            .band_window
            .iter()
            .chain(self.secondaries.iter().map(SecondaryBand::band_window))
            .find(|window| window.sent(sender))?;
        let (band, dpi) = window.placement()?;
        Some(BandClick::on_band(band, dpi, client_x))
    }

    fn open_settings_at_band_start(&mut self) {
        let Some(band) = self.band().map(Band::docked) else {
            return;
        };
        self.reveal_band();
        self.band_click = Some(BandClick::on_band(band.rect, band.dpi, 0));
        self.open_settings_at_band_click();
    }

    fn open_settings_at_band_click(&mut self) {
        self.close_panel();
        self.open_panel(PanelContent::Settings {
            above: PanelSpot::BandClick,
        });
    }

    fn pill_middle_clicked(&mut self, sender: WPARAM, lparam: LPARAM) {
        if let Some(status) = self.status_sent(sender) {
            let action = status.action_at(client_point(lparam));
            if let Some(action) = action.and_then(|action| action.on_middle_click()) {
                self.perform(&action);
            }
            return;
        }
        let Some(dock) = self.dock_sent(sender) else {
            return;
        };
        let point = self
            .dock_window(dock)
            .and_then(|window| window.scene_point(client_point(lparam)));
        self.hide_preview();
        if let Some(action) = point.and_then(|point| self.presenter.dock_new_window(dock, point)) {
            self.perform(&action);
        }
    }

    fn perform(&mut self, action: &Action) {
        if !action.is_field() {
            self.forget_pasted_text();
        }
        match action {
            Action::OpenUrl(url) => {
                self.close_panel();
                launch_in_browser(url);
            }
            Action::Toggle(preference) => {
                self.presenter.act(action);
                self.turn_panel(action);
                self.refresh_views();
                self.relayout();
                self.refresh_dock();
                if *preference == Preference::ClaudeSessions {
                    self.sync_claude_shortcut();
                }
                self.refresh_panel();
                self.name_panel();
            }
            Action::RecordHotkey(shortcut) => self.start_recording(*shortcut),
            Action::OpenSettings => self.open_settings_at_band_click(),
            Action::ShowPill(pill) => self.show_pill_panel(*pill),
            Action::DismissCard | Action::Slide(_) => {}
            Action::ShowNotifications | Action::ShowCalendar => self.toggle(PanelContent::Clock),
            Action::ShowTray => self.toggle(PanelContent::Tray),
            Action::ShowSound => self.toggle(PanelContent::Sound),
            Action::ShowConnections => self.toggle(PanelContent::Connections),
            Action::ShowClipboard => self.toggle_clipboard_at_band_click(),
            Action::Clipboard(command) => self.act_on_clipboard(command),
            Action::SetLevel(..) | Action::StepLevel(..) | Action::Sound(_) => {
                self.presenter.act(action);
                self.turn_panel(action);
                self.refresh_status();
                self.refresh_panel();
            }
            Action::Tray(_) => self.act_on_tray(action),
            Action::Notifications(command) => {
                if matches!(command, NotificationCommand::Open(_)) {
                    self.close_panel();
                }
                self.presenter.act(action);
                self.turn_panel(action);
                self.refresh_panel();
                self.refresh_status();
            }
            Action::Dock(_) => self.act_on_dock(action),
            Action::Media(_)
            | Action::Connections(_)
            | Action::ClockPanel(_)
            | Action::CheckForUpdates
            | Action::Scroll(..) => {
                self.presenter.act(action);
                self.turn_panel(action);
                self.refresh_panel();
            }
            Action::Start(command) => self.act_on_start(command),
            Action::Claude(command) => self.act_on_claude(command),
            Action::Quit => {
                // SAFETY: `control` is this thread's window; closing it ends the message loop.
                let _closed =
                    unsafe { PostMessageW(Some(self.control), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }

    fn shortcut_pressed(&mut self, shortcut: Shortcut) {
        match shortcut {
            Shortcut::FirstPanel => self.hotkey_pressed(),
            Shortcut::Clipboard => self.clipboard_hotkey_pressed(),
            Shortcut::ClaudeTask => self.claude_hotkey_pressed(),
        }
    }

    fn hotkey_pressed(&mut self) {
        if self.panel.is_some() {
            self.dismiss_panel();
            return;
        }
        self.reveal_band();
        match self.panel_pills().first().copied() {
            Some(pill) => self.open_panel(PanelContent::Pill(pill)),
            None if !self.fullscreen => self.open_settings_at_band_start(),
            None => {}
        }
    }

    fn toggle(&mut self, content: PanelContent) {
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.content == content)
        {
            self.dismiss_panel();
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

    /// The next panel takes its place, so the program from before is still the same.
    fn just_closed_a_panel(&self) -> bool {
        self.panel_closed
            .is_some_and(|(_, at)| at.elapsed() < REOPEN_GUARD)
    }

    fn panel_parts(&mut self, content: PanelContent) -> Option<(Anchor, Scene)> {
        match content {
            PanelContent::Pill(pill) => Some((
                self.anchor(pill)?,
                self.presenter.panel(pill, self.glass.text())?,
            )),
            PanelContent::Settings { above } => Some((
                self.spot_anchor(above)
                    .or_else(|| self.panel.as_ref().map(|panel| panel.anchor))?,
                self.presenter.settings(self.glass.text())?,
            )),
            PanelContent::Clock => {
                let anchor = self.status_anchor()?;
                let room = room_for_panels(&self.glass, &anchor);
                Some((anchor, self.presenter.clock_panel(self.glass.text(), room)?))
            }
            PanelContent::Tray => Some((
                self.status_anchor()?,
                self.presenter.tray(self.glass.text())?,
            )),
            PanelContent::Sound => Some((
                self.status_anchor()?,
                self.presenter.sound(self.glass.text())?,
            )),
            PanelContent::Connections => Some((
                self.status_anchor()?,
                self.presenter.connections(self.glass.text())?,
            )),
            PanelContent::Start => self.start_parts(),
            PanelContent::Clipboard => self.clipboard_parts(),
            PanelContent::BandMenu => Some((
                self.band_click?.anchor(),
                self.presenter.band_menu(self.glass.text())?,
            )),
            PanelContent::DockMenu => {
                let menu = self
                    .presenter
                    .dock_menu(self.menu_dock, self.dock_menu_point?)?;
                Some((self.dock_anchor(menu.anchor)?, menu.scene))
            }
        }
    }

    fn spot_anchor(&self, spot: PanelSpot) -> Option<Anchor> {
        match spot {
            PanelSpot::Pill(pill) => self.anchor(pill),
            PanelSpot::BandClick => self.band_click.map(BandClick::anchor),
        }
    }

    fn dock_anchor(&self, slot: Area) -> Option<Anchor> {
        let placed = self.dock_spot(self.menu_dock)?;
        let rect = placed.window.shown_rect()?;
        let (origin_x, _) = placed.window.scene_origin()?;
        let scale = scale_of(placed.dpi);
        let left = rect.left + whole_pixels(origin_x + slot.left * scale);
        Some(Anchor {
            pill: Rect {
                left,
                top: rect.top,
                right: left + whole_pixels(slot.width * scale),
                bottom: rect.bottom,
            },
            band: placed.band,
            dpi: placed.dpi.value(),
            beside_text: None,
        })
    }

    fn source_of(&self, content: PanelContent, anchor: &Anchor) -> i32 {
        self.button_of(content).unwrap_or_else(|| anchor.middle())
    }

    /// The middle of the button that opens this panel, when it is one of many in its window.
    fn button_of(&self, content: PanelContent) -> Option<i32> {
        let (window, openers): (_, &[Action]) = match content {
            PanelContent::Tray => (self.clicked_status_window()?, &[Action::ShowTray]),
            PanelContent::Sound => (self.clicked_status_window()?, &[Action::ShowSound]),
            PanelContent::Connections => {
                (self.clicked_status_window()?, &[Action::ShowConnections])
            }
            PanelContent::Clock => (
                self.clicked_status_window()?,
                &[Action::ShowCalendar, Action::ShowNotifications],
            ),
            PanelContent::Start => (
                self.dock_window(self.start_dock())?,
                &[Action::Dock(DockCommand::OpenStart)],
            ),
            PanelContent::Pill(_)
            | PanelContent::Settings { .. }
            | PanelContent::DockMenu
            | PanelContent::BandMenu
            | PanelContent::Clipboard => return None,
        };
        let (middle, _) = openers.iter().find_map(|opener| window.center_of(opener))?;
        Some(window.shown_rect()?.left + middle)
    }

    fn clicked_status_window(&self) -> Option<&PillWindow> {
        let clicked = self.clicked_status?;
        self.status
            .iter()
            .chain(self.secondaries.iter().map(SecondaryBand::status))
            .find(|status| status.hwnd() == clicked)
    }

    fn panel_owner(&self) -> Option<HWND> {
        let taskbar = self.owner?;
        Some(self.band_window.as_ref().map_or(taskbar, BandWindow::hwnd))
    }

    /// The list and the preview of an item are too different in size to turn one into the other, so
    /// one fades under the other.
    fn replace_panel(&mut self, content: PanelContent, scene: Scene, anchor: &Anchor) {
        let look = self.material.current_look();
        let next = self.panel_owner().and_then(|owner| {
            let placed = (anchor, anchor.middle());
            let glass = &self.glass;
            PanelWindow::open(self.instance, owner, glass, look, content, scene, placed).ok()
        });
        let Some(next) = next else {
            self.close_panel();
            return;
        };
        if let Some(before) = self.panel.replace(next) {
            self.let_panel_fade(before);
        }
        self.name_panel();
    }

    fn open_panel(&mut self, content: PanelContent) {
        let started = Instant::now();
        let Some(owner) = self.panel_owner() else {
            return;
        };
        let Some((anchor, scene)) = self.panel_parts(content) else {
            return;
        };
        let source = self.source_of(content, &anchor);
        let look = self.material.current_look();
        self.program_before =
            program_in_front().or(self.program_before.filter(|_| self.just_closed_a_panel()));
        self.forget_paste();
        if let Ok(panel) = PanelWindow::open(
            self.instance,
            owner,
            &self.glass,
            look,
            content,
            scene,
            (&anchor, source),
        ) {
            let opened = match content {
                PanelContent::Pill(pill) => Some(pill),
                PanelContent::Settings { .. }
                | PanelContent::DockMenu
                | PanelContent::BandMenu
                | PanelContent::Clock
                | PanelContent::Tray
                | PanelContent::Sound
                | PanelContent::Connections
                | PanelContent::Start
                | PanelContent::Clipboard => None,
            };
            self.presenter.panel_opened(opened, started.elapsed());
            self.presenter
                .sound_panel_shown(content == PanelContent::Sound);
            self.presenter
                .connections_panel_shown(content == PanelContent::Connections);
            self.presenter
                .start_menu_shown(content == PanelContent::Start);
            self.presenter
                .clipboard_panel_shown(content == PanelContent::Clipboard);
            self.panel = Some(panel);
            self.schedule_tick();
            self.focus_search();
            self.focus_field_of_a_task();
            self.name_panel();
            self.focus_panel_over_flyout();
            self.refresh_request_card();
        }
    }

    fn name_panel(&self) {
        let Some(panel) = &self.panel else {
            return;
        };
        let names = self.presenter.window_names();
        let name = match panel.content {
            PanelContent::Pill(pill) => match self.views.get(pill) {
                Some(Some(view)) => &view.name,
                _ => return,
            },
            PanelContent::Settings { .. } => names.settings,
            PanelContent::DockMenu => names.dock_menu,
            PanelContent::BandMenu => names.band_menu,
            PanelContent::Clock => names.clock,
            PanelContent::Tray => names.tray,
            PanelContent::Sound => names.sound,
            PanelContent::Connections => names.connections,
            PanelContent::Start => names.start,
            PanelContent::Clipboard => names.clipboard,
        };
        panel.set_switch_name(names.switch);
        panel.set_accessible_name(name);
    }

    fn refresh_panel(&mut self) {
        let settled = self.panel.as_ref().filter(|panel| !panel.has_loose_tiles());
        let Some(content) = settled.map(|panel| panel.content) else {
            return;
        };
        let Some((anchor, scene)) = self.panel_parts(content) else {
            self.close_panel();
            return;
        };
        if content == PanelContent::DockMenu {
            return;
        }
        let shown = self.panel.as_ref().map(PanelWindow::is_preview);
        if shown != Some(scene.is_preview()) {
            self.replace_panel(content, scene, &anchor);
            return;
        }
        let had_field = self.panel.as_ref().is_some_and(PanelWindow::has_field);
        let updated = self
            .panel
            .as_mut()
            .map(|panel| panel.update(&self.glass, scene, &anchor));
        match updated {
            Some(Ok(true)) => self.settle_panel_soon(),
            Some(Err(_)) => self.close_panel(),
            Some(Ok(false)) | None => {}
        }
        if !had_field && self.panel.as_ref().is_some_and(PanelWindow::has_field) {
            self.focus_field();
        }
        self.name_panel();
    }

    fn turn_panel(&mut self, action: &Action) {
        if let Some(panel) = self.panel.as_mut() {
            panel.turn_next(action.turn());
        }
    }

    fn settle_panel_soon(&self) {
        self.schedule(PANEL_TURN_TIMER, PANEL_TURN_MS);
    }

    fn settle_panel(&mut self) {
        self.cancel(PANEL_TURN_TIMER);
        let had_loose_tiles = self
            .panel
            .as_ref()
            .is_some_and(PanelWindow::has_loose_tiles);
        if let Some(panel) = self.panel.as_mut()
            && panel.settle(&self.glass).is_err()
        {
            self.close_panel();
        }
        if had_loose_tiles {
            self.refresh_panel();
        }
    }

    /// Closes the panel and gives the keyboard back to the program that had it.
    fn dismiss_panel(&mut self) {
        let had_keyboard = self.panel.as_ref().is_some_and(PanelWindow::is_in_front);
        self.close_panel();
        if let Some(program) = self.program_before.take().filter(|_| had_keyboard) {
            give_keyboard_to(program);
        }
    }

    fn close_panel(&mut self) {
        self.stop_recording();
        self.forget_pasted_text();
        if let Some(panel) = self.panel.take() {
            self.presenter.panel_closed();
            self.presenter.sound_panel_shown(false);
            self.presenter.connections_panel_shown(false);
            self.presenter.start_menu_shown(false);
            self.presenter.clipboard_panel_shown(false);
            self.panel_closed = Some((panel.content, Instant::now()));
            self.schedule_tick();
            self.arm_hide_check();
            self.let_panel_fade(panel);
            self.schedule(SPARE_MEMORY_TIMER, SPARE_MEMORY_MS);
        }
        self.stop_following_tray_menu();
        self.keep_reels_moving();
    }

    fn let_panel_fade(&mut self, panel: PanelWindow) {
        if animations_enabled() && panel.fade_away(&self.glass).is_ok() {
            self.closing_panel = Some(panel);
        }
        self.schedule(PANEL_CLOSE_TIMER, PANEL_CLOSE_MS);
    }

    fn close_panel_from(&mut self, sender: WPARAM) {
        if self.tray_menu.is_none() && self.panel.as_ref().is_some_and(|panel| panel.sent(sender)) {
            self.close_panel();
        }
    }

    fn hover_panel(&mut self, sender: WPARAM, lparam: LPARAM) {
        if self.drag_slider(sender, lparam) {
            return;
        }
        let point = (lparam.0 >= 0).then(|| client_point(lparam));
        let panel = self.panel.as_mut().filter(|panel| panel.sent(sender));
        if panel.is_some_and(|panel| panel.hover(&self.glass, point)) {
            self.stop_following_search();
        }
    }

    fn panel_menu(&mut self, sender: WPARAM, lparam: LPARAM) {
        if self.is_dragging_tile() {
            return;
        }
        let Some(panel) = self.panel.as_ref().filter(|panel| panel.sent(sender)) else {
            return;
        };
        if let Some(action) = panel.right_click(client_point(lparam)) {
            self.perform(&action);
        }
    }

    fn click_panel(&mut self, sender: WPARAM, lparam: LPARAM) {
        if self.release_slider(sender, lparam) {
            return;
        }
        let Some(panel) = self.panel.as_ref().filter(|panel| panel.sent(sender)) else {
            return;
        };
        match panel.click(client_point(lparam)) {
            Click::Action(action) => self.perform(&action),
            Click::Outside => self.close_panel(),
            Click::Nothing => {}
        }
    }

    fn status_anchor(&self) -> Option<Anchor> {
        let clicked = self.clicked_status?;
        if let Some(secondary) = self
            .secondaries
            .iter()
            .find(|secondary| secondary.status().hwnd() == clicked)
        {
            return secondary.status_anchor();
        }
        let band = self.band()?;
        Some(Anchor {
            pill: self.status.as_ref()?.shown_rect()?,
            band: band.rect,
            dpi: band.dpi.value(),
            beside_text: None,
        })
    }

    fn anchor(&self, pill: usize) -> Option<Anchor> {
        let band = self.band()?;
        Some(Anchor {
            pill: self.pills.get(pill)?.shown_rect()?,
            band: band.rect,
            dpi: band.dpi.value(),
            beside_text: None,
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
            .chain(&self.dock)
            .chain(&self.status)
            .all(|pill| pill.apply_look(&self.glass, look).is_ok());
        let band_applied = self
            .band_window
            .as_ref()
            .is_none_or(|band| band.apply_look(&self.glass, look).is_ok());
        if let Some(panel) = &self.panel {
            let _applied = panel.apply_look(&self.glass, look);
        }
        self.cards.apply_look(&self.glass, look);
        self.dress_request_card();
        let secondaries_applied = self
            .secondaries
            .iter()
            .all(|secondary| secondary.apply_look(&self.glass, look));
        self.look = (applied && band_applied && secondaries_applied).then_some(look);
    }

    fn attach_to(&mut self, taskbar: HWND, own_taskbar: bool) -> Option<PanelContent> {
        let open = self.panel.as_ref().map(|panel| panel.content);
        self.close_panel();
        self.cards.clear();
        self.forget_request_card();
        self.reset_autohide();
        self.pills.clear();
        self.stop_watching_windows();
        self.hide_preview();
        self.preview = None;
        self.hover_point = None;
        self.dismissed_from = None;
        self.status = None;
        self.status_view = None;
        self.islands_hook = None;
        self.band_mode = BandMode::Merged;
        self.dock = None;
        self.dock_view = None;
        self.taskbar_show_hook = None;
        self.hidden_taskbar = None;
        self.secondaries.clear();
        mark_taskbar_replaced(self.control, false);
        self.band_window = None;
        self.appbar = None;
        self.appbar = Appbar::register(self.control);
        self.owner = None;
        self.look = None;
        self.own_taskbar = own_taskbar;
        let own_band = own_taskbar.then(|| self.create_band().ok()).flatten();
        let pill_owner = own_band.unwrap_or(taskbar);
        let flat = self.band_window.is_some() && self.band_mode.merged();
        let created: Result<Vec<_>> = self
            .views
            .iter()
            .map(|_| PillWindow::create(self.instance, pill_owner, &self.glass, Kind::Pill))
            .collect();
        if let Ok(mut pills) = created {
            for (pill, view) in pills.iter_mut().zip(&self.views) {
                let _shaped = pill.set_shape(if flat {
                    PillShape::Flat
                } else {
                    PillShape::Round
                });
                pill.set_view(view.as_ref());
            }
            if own_band.is_some() {
                self.take_over(taskbar);
            }
            self.pills = pills;
            self.owner = Some(taskbar);
        } else {
            self.status = None;
            self.dock = None;
            self.band_window = None;
        }
        self.sync_autohide();
        open
    }

    /// Everything the user needs in the bar, or nothing: then the Windows taskbar stays.
    fn create_band(&mut self) -> Result<HWND> {
        let mut band_window = BandWindow::create(self.instance, &self.glass)?;
        let pill_owner = band_window.hwnd();
        let create = || PillWindow::create(self.instance, pill_owner, &self.glass, Kind::Group);
        let (mut dock, mut status) = (create()?, create()?);
        self.band_mode = BandMode::from_merged(self.wants_merged());
        band_window.fade(self.band_mode.merged(), false);
        self.band_window = Some(band_window);
        let _shaped = dock.set_shape(self.band_shape());
        let _shaped = status.set_shape(self.band_shape());
        self.dock = Some(dock);
        self.status = Some(status);
        self.preview = PreviewWindow::create(self.instance, pill_owner, &self.glass).ok();
        Ok(pill_owner)
    }

    fn take_over(&mut self, taskbar: HWND) {
        mark_taskbar_replaced(self.control, true);
        let hidden = HiddenTaskbar::hide(taskbar);
        self.taskbar_show_hook =
            EventHook::install(EVENT_OBJECT_SHOW, hidden.process(), Some(on_window_shown));
        self.hidden_taskbar = Some(hidden);
        self.watch_windows();
        self.refresh_dock();
        self.refresh_status();
    }

    fn watch_windows(&mut self) {
        // SAFETY: `control` is this thread's window and is deregistered before it goes away.
        let _registered = unsafe { RegisterShellHookWindow(self.control) };
        self.dock_hooks = [
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .into_iter()
        .filter_map(|(first, last)| EventHook::install_range(first, last, 0, Some(on_dock_event)))
        .chain(EventHook::install(
            EVENT_SYSTEM_MOVESIZEEND,
            0,
            Some(on_dock_event),
        ))
        .collect();
    }

    fn stop_watching_windows(&mut self) {
        if self.dock_hooks.is_empty() {
            return;
        }
        self.dock_hooks.clear();
        self.flashing.clear();
        self.titles.clear();
        // SAFETY: `control` is this thread's window; deregistering twice only fails.
        let _deregistered = unsafe { DeregisterShellHookWindow(self.control) };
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
        PictureWindow::register(instance)?;
        PanelWindow::register(instance)?;
        BandWindow::register(instance)?;
        register_edge_trigger(instance)?;
        let control = create_control_window(instance)?;
        power_events::listen(control);
        control::remember(control);
        explorer_answers::start(Notifier::new(control));
        // SAFETY: the message name is a static string.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        // SAFETY: the message name is a static string.
        let shell_hook_message = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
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
            color_mode: None,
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
            dock: None,
            dock_view: None,
            preview: None,
            frames: Frames::for_window(control),
            hover_point: None,
            preview_source: None,
            chosen_from: None,
            dismissed_from: None,
            dock_menu_point: None,
            band_click: None,
            status: None,
            status_view: None,
            secondaries: Vec::new(),
            hover_dock: 0,
            menu_dock: 0,
            band_mode: BandMode::Merged,
            islands_hook: None,
            flashing: Vec::new(),
            titles: HashMap::new(),
            dock_hooks: Vec::new(),
            shell_hook_message,
            fullscreen: false,
            last_full_check: Instant::now(),
            ticks_every: None,
            presenter,
            panel: None,
            closing_panel: None,
            panel_closed: None,
            program_before: None,
            wheel: WheelTurns::default(),
            tray_menu: None,
            closing_flyout: None,
            start: start::StartState::default(),
            start_keys: None,
            start_tap: None,
            typing: typing::TypingState::default(),
            clipboard: clipboard_panel::ClipboardState::default(),
            shortcuts: shortcuts::Shortcuts::default(),
            autohide: None,
            cards: CardWindows::default(),
            requests: requests::RequestState::default(),
            clicked_status: None,
            icon_drag: dragging::IconDrag::default(),
        };
        state.relayout();
        STATE.with(|cell| cell.replace(Some(state)));
        Ok(Self { control })
    }

    pub fn use_hotkey(&self, shortcut: Shortcut, hotkey: Hotkey) -> bool {
        let mut registered = false;
        with_state(|state| registered = state.use_hotkey(shortcut, hotkey));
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
    running_instance().is_some_and(|control| ask(control, WM_CLOSE))
}

pub fn ask_running_instance_for_settings() -> bool {
    running_instance().is_some_and(|control| {
        let_take_foreground(control);
        ask(control, WM_OPEN_SETTINGS)
    })
}

fn running_instance() -> Option<HWND> {
    // SAFETY: the class name is a static string and no window name is given.
    unsafe { FindWindowW(CONTROL_CLASS, PCWSTR::null()) }.ok()
}

fn let_take_foreground(control: HWND) {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(control, Some(&raw mut process)) };
    // SAFETY: AllowSetForegroundWindow only reads the process id.
    let _allowed = unsafe { AllowSetForegroundWindow(process) };
}

fn ask(control: HWND, message: u32) -> bool {
    // SAFETY: these messages carry no pointers, so posting them to another process is sound.
    unsafe { PostMessageW(Some(control), message, WPARAM(0), LPARAM(0)) }.is_ok()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pill widths are small positive numbers of device independent pixels"
)]
pub(crate) fn dips_to_whole(dips: f32) -> u32 {
    dips.ceil().max(0.0) as u32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "offsets inside the band are a few thousand pixels at most"
)]
pub(crate) fn whole_pixels(pixels: f32) -> i32 {
    pixels.round() as i32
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

extern "system" fn on_dock_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && child == 0 {
        control::post(WM_DOCK_CHANGED, WPARAM(0), LPARAM(0));
    }
}

extern "system" fn on_window_moved(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && child == 0 {
        control::post(WM_WINDOW_MOVED, WPARAM(0), LPARAM(0));
    }
}

fn timer_fired(control: HWND, timer: usize) {
    if state_in_use() {
        return;
    }
    if timer != TICK_TIMER {
        // SAFETY: `control` is this thread's window; every other timer fires once.
        let _killed = unsafe { KillTimer(Some(control), timer) };
        settle_timer::finish(timer);
    }
    match timer {
        TICK_TIMER => with_state(State::tick),
        DOCK_TIMER => with_state(|state| {
            state.refresh_dock();
            state.refresh_fullscreen();
        }),
        RELAYOUT_TIMER | DISPLAY_SETTLE_TIMER => {
            with_state(|state| {
                state.windows_settings_changed();
                state.sync_autohide();
                state.relayout();
                state.show_new_cards();
            });
            schedule_dock_refresh(control);
        }
        AUTOHIDE_TIMER => with_state(State::hide_check_due),
        SLIDE_TIMER => with_state(State::slide_finished),
        PREVIEW_SHOW_TIMER | PREVIEW_HIDE_TIMER => {
            with_state(|state| state.preview_timer_fired(timer));
        }
        DOCK_SETTLE_TIMER => with_state(State::settle_docks),
        ISLANDS_TIMER => with_state(State::refresh_merge),
        PANEL_CLOSE_TIMER => with_state(|state| {
            state.closing_panel = None;
            state.refresh_request_card();
        }),
        PANEL_TURN_TIMER => with_state(State::settle_panel),
        SPARE_MEMORY_TIMER => with_state(|state| {
            if state.panel.is_none() {
                state.glass.strips.forget_unused();
                state.glass.spare_memory.give_back();
            }
        }),
        CARD_TIMER => with_state(State::step_cards),
        BAND_FADE_TIMER => with_state(State::step_band_fades),
        TRAY_MENU_TIMER => with_state(State::follow_tray_menu),
        START_KEY_TIMER => with_state(State::follow_start_tap),
        PASTE_TIMER => with_state(State::follow_paste),
        CARET_TIMER => with_state(State::stop_waiting_for_caret),
        FLYOUT_TIMER => with_state(State::follow_closing_flyout),
        REEL_TIMER => with_state(State::move_reels),
        CARD_TURN_TIMER => with_state(State::settle_request_card),
        CARD_LEAVES_TIMER => with_state(State::request_card_left),
        FIGURE_LANDS_TIMER => with_state(State::land_figure),
        AFTER_FULLSCREEN_TIMER => with_state(|state| {
            state.cancel(AFTER_FULLSCREEN_TIMER);
            state.wake();
        }),
        _ => {}
    }
}

fn schedule_dock_refresh(control: HWND) {
    settle_timer::request(control, DOCK_TIMER, DOCK_PATIENCE);
}

fn is_shell_hook(message: u32) -> bool {
    let mut matches = false;
    with_state(|state| matches = message != 0 && message == state.shell_hook_message);
    matches
}

fn with_state(action: impl FnOnce(&mut State)) {
    STATE.with(|cell| {
        if let Ok(mut state) = cell.try_borrow_mut()
            && let Some(state) = state.as_mut()
        {
            action(state);
        }
    });
    if !state_in_use() {
        deferred::post_again();
    }
}

fn state_in_use() -> bool {
    STATE.with(|cell| cell.try_borrow().is_err())
}

fn is_taskbar_created(message: u32) -> bool {
    let mut matches = false;
    with_state(|state| matches = message == state.taskbar_created);
    matches
}

fn schedule_relayout(control: HWND) {
    settle_timer::request(control, RELAYOUT_TIMER, RELAYOUT_PATIENCE);
}

fn is_dragging_icon() -> bool {
    let mut dragging = false;
    with_state(|state| dragging = state.is_dragging_icon());
    dragging
}

fn taskbar_notified(control: HWND, message: u32, wparam: WPARAM) {
    let appbar_notification = u32::try_from(wparam.0).unwrap_or(u32::MAX);
    match message {
        WM_EDGE_TOUCHED => with_state(|state| state.edge_touched(wparam)),
        WM_TASKBAR_MOVED => with_state(State::relayout),
        _ if appbar_notification == ABN_FULLSCREENAPP => {
            with_state(State::refresh_fullscreen);
            schedule_relayout(control);
        }
        _ if appbar_notification == ABN_STATECHANGE => schedule_relayout(control),
        _ => {}
    }
}

fn pointer_on_band(message: u32, wparam: WPARAM, lparam: LPARAM) {
    match message {
        WM_PILL_HOVER => with_state(|state| state.pointer_moved(wparam, lparam)),
        WM_PILL_PRESS => with_state(|state| state.button_pressed(wparam, lparam)),
        WM_PILL_CLICK => with_state(|state| state.button_released(wparam, lparam)),
        WM_PILL_CAPTURE_LOST => with_state(|state| state.capture_lost(wparam)),
        WM_PILL_MENU | WM_PILL_MIDDLE if is_dragging_icon() => {}
        WM_PILL_MENU => with_state(|state| state.pill_menu(wparam, lparam)),
        WM_PILL_MIDDLE => with_state(|state| state.pill_middle_clicked(wparam, lparam)),
        WM_PILL_WHEEL => with_state(|state| state.wheel_on_status(wparam, lparam)),
        WM_BAND_CLICK => with_state(State::empty_band_clicked),
        WM_BAND_MENU => with_state(|state| state.band_menu(wparam, lparam)),
        _ => {}
    }
}

const fn is_panel_input(message: u32) -> bool {
    matches!(
        message,
        WM_PANEL_KEY
            | WM_PANEL_CHARACTER
            | WM_PANEL_CLOSE
            | WM_PANEL_HOVER
            | WM_PANEL_MENU
            | WM_PANEL_CLICK
            | WM_PANEL_PRESS
            | WM_PANEL_CAPTURE_LOST
            | WM_PANEL_WHEEL
            | WM_ACCESSIBLE_PRESS
            | WM_ACCESSIBLE_FOCUS
    )
}

fn input_on_panel(message: u32, wparam: WPARAM, lparam: LPARAM) {
    with_state(|state| match message {
        WM_PANEL_KEY => state.panel_key(wparam, lparam),
        WM_PANEL_CHARACTER => state.panel_character(wparam, lparam),
        WM_PANEL_CLOSE => state.close_panel_from(wparam),
        WM_PANEL_HOVER => state.hover_panel(wparam, lparam),
        WM_PANEL_MENU => state.panel_menu(wparam, lparam),
        WM_PANEL_CLICK => state.click_panel(wparam, lparam),
        WM_PANEL_PRESS => state.hold_slider(wparam, lparam),
        WM_PANEL_CAPTURE_LOST => state.slider_capture_lost(wparam),
        WM_PANEL_WHEEL => state.wheel_on_panel(wparam, lparam),
        WM_ACCESSIBLE_PRESS => state.pressed_by_screen_reader(wparam),
        WM_ACCESSIBLE_FOCUS => state.focused_by_screen_reader(wparam),
        _ => {}
    });
}

extern "system" fn control_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if state_in_use() && deferred::keep(hwnd, message, wparam, lparam) {
        return LRESULT(0);
    }
    match message {
        WM_DESTROY => {
            // SAFETY: window procedures run on the thread that owns the message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_TIMER => {
            timer_fired(hwnd, wparam.0);
            LRESULT(0)
        }
        WM_WINDOW_MOVED => {
            settle_timer::request(hwnd, ISLANDS_TIMER, ISLANDS_PATIENCE);
            with_state(State::window_moved);
            LRESULT(0)
        }
        WM_PILL_HOVER | WM_PILL_PRESS | WM_PILL_CLICK | WM_PILL_CAPTURE_LOST | WM_PILL_MENU
        | WM_PILL_MIDDLE | WM_PILL_WHEEL | WM_BAND_CLICK | WM_BAND_MENU => {
            pointer_on_band(message, wparam, lparam);
            LRESULT(0)
        }
        WM_HOTKEY if let Some(shortcut) = shortcuts::shortcut_of(wparam.0) => {
            with_state(|state| state.shortcut_pressed(shortcut));
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 == dragging::ESCAPE_HOTKEY => {
            with_state(State::cancel_icon_drag);
            LRESULT(0)
        }
        WM_HOTKEY if let Some(key) = start_keys::windows_key(wparam.0) => {
            with_state(|state| state.windows_key_pressed(key));
            LRESULT(0)
        }
        WM_OPEN_SETTINGS => {
            with_state(State::open_settings_at_band_start);
            LRESULT(0)
        }
        _ if is_panel_input(message) => {
            input_on_panel(message, wparam, lparam);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_state(State::display_changed);
            schedule_relayout(hwnd);
            // SAFETY: `hwnd` is the control window; setting the timer again only restarts it.
            unsafe { SetTimer(Some(hwnd), DISPLAY_SETTLE_TIMER, DISPLAY_SETTLE_MS, None) };
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            schedule_relayout(hwnd);
            LRESULT(0)
        }
        WM_FRAME | WM_PASTED | WM_CARET_ANSWER | WM_EXPLORER_ANSWER => {
            with_state(|state| state.thread_answered(message));
            LRESULT(0)
        }
        WM_TIMECHANGE | WM_CLOCK_CHANGED => {
            with_state(State::clock_changed);
            LRESULT(0)
        }
        WM_APPBAR | WM_EDGE_TOUCHED | WM_TASKBAR_MOVED => {
            taskbar_notified(hwnd, message, wparam);
            LRESULT(0)
        }
        WM_DOCK_CHANGED => {
            schedule_dock_refresh(hwnd);
            LRESULT(0)
        }
        WM_TASKBAR_SHOWN => {
            with_state(|state| state.taskbar_shown(wparam));
            LRESULT(0)
        }
        WM_FOREGROUND_CHANGED => {
            with_state(State::foreground_changed);
            schedule_dock_refresh(hwnd);
            LRESULT(0)
        }
        WM_WAKE => {
            notifier::waking();
            with_state(State::wake);
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            power_events::received(wparam, lparam);
            schedule_relayout(hwnd);
            LRESULT(1)
        }
        _ if is_shell_hook(message) => {
            with_state(|state| state.shell_event(wparam, lparam));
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

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDARY_BAND: Rect = Rect {
        left: -1920,
        top: 1032,
        right: 0,
        bottom: 1080,
    };

    #[test]
    fn a_band_click_anchors_the_menu_where_the_pointer_was() {
        let click = BandClick::on_band(SECONDARY_BAND, Dpi::new(144), 300);
        let anchor = click.anchor();
        assert_eq!(
            anchor.pill,
            Rect {
                left: -1620,
                top: 1032,
                right: -1620,
                bottom: 1080,
            }
        );
        assert_eq!(anchor.band, SECONDARY_BAND);
        assert_eq!(anchor.dpi, 144);
    }

    #[test]
    fn settings_opened_from_the_band_menu_differ_from_settings_above_a_pill() {
        assert_ne!(
            PanelContent::Settings {
                above: PanelSpot::BandClick
            },
            PanelContent::Settings {
                above: PanelSpot::Pill(0)
            }
        );
    }
}
