use std::cell::Cell;

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HBRUSH, SetWindowRgn};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetCapture, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN,
    VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IDC_HAND, LoadCursorW, SetCursor,
    SetForegroundWindow, SetWindowPos, SetWindowTextW, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP,
    WM_SETCURSOR, WM_SYSCHAR, WM_SYSKEYDOWN, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use refined_windows_core::corners;
use refined_windows_core::dock_drag::DropSpot;
use refined_windows_core::focus::{self, Direction, FocusStep};
use refined_windows_core::grid_drag::GridDrag;
use refined_windows_core::hotkey::Modifiers;
use refined_windows_core::layout::{BesideText, Dpi, Rect, Side, beside_text};
use refined_windows_core::scene::{Action, Area, Point, Scene, Size};
use refined_windows_core::scene_change::{Turn, common_ends};
use refined_windows_core::scroll::ScrollMove;
use refined_windows_core::slider::Level;
use refined_windows_core::start::StartCommand;

use crate::accessibility::{self, Accessible, Focus, Kind, Press};
use crate::appearance::Look;
use crate::control::{
    self, WM_PANEL_CAPTURE_LOST, WM_PANEL_CHARACTER, WM_PANEL_CLICK, WM_PANEL_CLOSE,
    WM_PANEL_HOVER, WM_PANEL_KEY, WM_PANEL_MENU, WM_PANEL_PRESS, WM_PANEL_WHEEL,
};
use crate::foreground::is_held;
use crate::glass::{Glass, to_f32};
use crate::panel_visual::{Hangs, MARGIN_DIPS, Marked, PanelVisual, animations_enabled, scale_of};
use crate::pill_window::set_window_attribute;
use crate::shell::{dips_to_whole, whole_pixels};
use crate::stacking;
use crate::win32::{
    Screen, WM_MOUSELEAVE, drag_threshold, has_capture, is_foreground, left_button_down,
    packed_wheel, register_class, release_capture, room_above, screen_with, track_leave,
};

const CLASS_NAME: PCWSTR = w!("RefinedWindows.Panel");
const GAP_ABOVE_BAND_DIPS: f32 = 12.0;
const EDGE_DIPS: f32 = 12.0;
const GAP_BESIDE_TEXT_DIPS: f32 = 6.0;
/// How far to the left of the text cursor the panel starts.
const LEFT_OF_CARET_DIPS: f32 = 14.0;
const KEY_WAS_DOWN: isize = 1 << 30;

thread_local! {
    static OVER_ACTION: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Anchor {
    pub(crate) pill: Rect,
    pub(crate) band: Rect,
    pub(crate) dpi: u32,
    /// Without it the panel stands on the band.
    pub(crate) beside_text: Option<BesideText>,
}

impl Anchor {
    /// For a panel of up to `height` next to a line of text, or next to the pointer.
    pub(crate) fn beside_line(glass: &Glass, line: Rect, height: f32) -> Option<Self> {
        let screen = screen_with(line.left, line.top)?;
        let scale = scale_of(glass.enlarged_for_reading(screen.dpi).value());
        let pixels = |dips: f32| whole_pixels(dips * scale);
        let free = free_part_of(&screen, scale);
        let gap = pixels(GAP_BESIDE_TEXT_DIPS);
        let around = pixels(LEFT_OF_CARET_DIPS);
        Some(Self {
            pill: Rect {
                left: line.left - around,
                right: line.left + around,
                ..line
            },
            band: band_of(&screen),
            dpi: screen.dpi.value(),
            beside_text: Some(beside_text(line, free, gap, pixels(height))),
        })
    }

    /// For a panel of this size that the user holds by `grip`. It goes to the screen of the
    /// pointer.
    fn carried(&self, glass: &Glass, size: Size, grip: Point, pointer: (i32, i32)) -> Option<Self> {
        let screen = screen_with(pointer.0, pointer.1)?;
        let reading = scale_of(glass.enlarged_for_reading(screen.dpi).value());
        let free = free_part_of(&screen, reading);
        let there = Self {
            band: band_of(&screen),
            dpi: screen.dpi.value(),
            beside_text: Some(BesideText::left_at(free.top, 0, free)),
            ..*self
        };
        let scale = scale_of(fitting_dpi(glass, size, &there));
        let left = left_inside(
            there.band,
            pointer.0 - whole_pixels(grip.x * scale),
            whole_pixels((size.width * scale).ceil()),
            scale,
        );
        let top = pointer.1 - whole_pixels(grip.y * scale);
        let height = whole_pixels((size.height * scale).ceil());
        Some(Self {
            pill: Rect {
                left,
                right: left + self.pill.width(),
                ..self.pill
            },
            beside_text: Some(BesideText::left_at(top, height, free)),
            ..there
        })
    }

    pub(crate) const fn middle(&self) -> i32 {
        i32::midpoint(self.pill.left, self.pill.right)
    }

    /// The height of the screen the panel grows from.
    fn origin(&self) -> i32 {
        match self.beside_text.map(|beside| beside.side) {
            Some(Side::Above(edge) | Side::Below(edge)) => edge,
            None => self.band.top,
        }
    }

    fn hangs(&self) -> Hangs {
        match self.beside_text.map(|beside| beside.side) {
            Some(Side::Below(_)) => Hangs::FromItsTop,
            _ => Hangs::OnItsBottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelContent {
    Pill(usize),
    Settings { above: PanelSpot },
    DockMenu,
    BandMenu,
    Clock,
    Tray,
    Sound,
    Connections,
    Start,
    Clipboard,
}

impl PanelContent {
    const fn corner_dips(self) -> f32 {
        match self {
            Self::Pill(_)
            | Self::Settings { .. }
            | Self::Clock
            | Self::Tray
            | Self::Sound
            | Self::Connections
            | Self::Start
            | Self::Clipboard => corners::PANEL,
            Self::DockMenu | Self::BandMenu => corners::CARD,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelSpot {
    Pill(usize),
    BandClick,
}

enum Held {
    Slider(Level),
    /// How far below the top of the thumb it was taken, and whether it has moved since.
    Bar {
        grip: f32,
        moved: bool,
    },
    /// Where it was pressed. Until the pointer moves away it can still be a click.
    PressedTile((i32, i32)),
    Tile(GridDrag),
    /// It went back to its place, and the button is still down.
    TileGivenBack,
    /// The whole panel, by this point of it.
    Panel(Point),
}

pub(crate) enum TileRelease {
    NoTile,
    Click,
    Dropped(Option<DropSpot>),
}

pub(crate) struct PanelWindow {
    accessible: Accessible,
    hwnd: HWND,
    visual: PanelVisual,
    scene: Scene,
    hovered: Option<usize>,
    focused: Option<usize>,
    pointer: Option<(i32, i32)>,
    held: Option<Held>,
    pub(crate) anchor: Anchor,
    /// Where the button that opened it is on the screen, from left to right.
    source: i32,
    dpi: u32,
    window_height: i32,
    /// What is drawn of its window: left, right and bottom.
    shown_part: Option<(i32, i32, i32)>,
    turn: Option<Turn>,
    pub(crate) content: PanelContent,
}

impl PanelWindow {
    pub(crate) fn register(instance: HINSTANCE) -> Result<()> {
        register_class(instance, CLASS_NAME, Some(panel_proc), HBRUSH::default())
    }

    pub(crate) fn open(
        instance: HINSTANCE,
        taskbar: HWND,
        glass: &Glass,
        look: Look,
        content: PanelContent,
        scene: Scene,
        (anchor, source): (&Anchor, i32),
    ) -> Result<Self> {
        // SAFETY: the class is registered by `register`, every pointer argument is null or static,
        // and owning the window by the taskbar keeps it above the taskbar in z-order.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(taskbar),
                None,
                Some(instance),
                None,
            )
        }?;
        let opened = Self::prepare(hwnd, glass, look, content, scene, (anchor, source));
        if opened.is_err() {
            // SAFETY: the window was just created by this thread and nothing else refers to it.
            let _destroyed = unsafe { DestroyWindow(hwnd) };
        }
        opened
    }

    fn prepare(
        hwnd: HWND,
        glass: &Glass,
        look: Look,
        content: PanelContent,
        scene: Scene,
        (anchor, source): (&Anchor, i32),
    ) -> Result<Self> {
        set_window_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND)?;
        set_window_attribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &BOOL::from(true))?;
        let mut visual = PanelVisual::new(glass, hwnd, content.corner_dips(), anchor.hangs())?;
        visual.apply_look(glass, look)?;
        let dpi = fitting_dpi(glass, scene.size, anchor);
        visual.fit(scene.size, dpi)?;
        visual.draw(glass, &scene, Marked::default(), dpi)?;
        let accessible = Accessible::new(hwnd, Kind::Panel);
        accessible.describe(Some(&scene));
        let mut panel = Self {
            accessible,
            hwnd,
            visual,
            scene,
            hovered: None,
            focused: None,
            pointer: None,
            held: None,
            anchor: *anchor,
            source,
            dpi,
            window_height: 0,
            shown_part: None,
            turn: None,
            content,
        };
        panel.place(anchor)?;
        panel.come_to_front();
        panel.visual.animate_open(glass, panel.source_in_window())?;
        Ok(panel)
    }

    /// The next change comes from a step to another view, not from new readings.
    pub(crate) const fn turn_next(&mut self, turn: Option<Turn>) {
        self.turn = turn;
    }

    /// Tells whether the panel now moves towards the new scene, until `settle`.
    pub(crate) fn update(&mut self, glass: &Glass, scene: Scene, anchor: &Anchor) -> Result<bool> {
        let turn = self.turn.take();
        let dpi = fitting_dpi(glass, scene.size, anchor);
        if scene == self.scene && *anchor == self.anchor && dpi == self.dpi {
            return Ok(false);
        }
        let redraw = scene != self.scene || dpi != self.dpi;
        let hovered = self.hovered_area();
        self.focused = self
            .focused
            .and_then(|focused| focus::kept(&self.scene.hits, &scene.hits, focused));
        let taller = (scene.size.height - self.scene.size.height).abs() > f32::EPSILON;
        let wider = (scene.size.width - self.scene.size.width).abs() > f32::EPSILON;
        let turns = (turn.is_some() || taller)
            && !wider
            && dpi == self.dpi
            && *anchor == self.anchor
            && animations_enabled();
        let resized = taller || wider || dpi != self.dpi;
        let list_moves = animations_enabled()
            && dpi == self.dpi
            && *anchor == self.anchor
            && self.scene.scrolls_to(&scene);
        let list_stays = !turns && !resized && scene.list == self.scene.list;
        let before = std::mem::replace(&mut self.scene, scene);
        self.accessible.describe(Some(&self.scene));
        self.accessible.set_focused(self.spoken_focus());
        self.anchor = *anchor;
        let before_dpi = std::mem::replace(&mut self.dpi, dpi);
        if redraw {
            if self.hovered_area() != hovered {
                self.hovered = None;
            }
            if let (true, Some(from)) = (list_moves, &before.list) {
                self.hovered = None;
                let glides = !matches!(self.held, Some(Held::Bar { moved: true, .. }));
                let marked = self.marked();
                self.visual
                    .scroll_to(glass, from, &self.scene, marked, glides, dpi)?;
                return Ok(true);
            }
            if self.visual.is_scrolling() && !list_stays {
                self.visual.stop_scroll()?;
                if turns {
                    self.visual
                        .draw(glass, &before, Marked::default(), before_dpi)?;
                }
            }
            if turns {
                let ends = common_ends(&before, &self.scene);
                let marked = self.marked();
                self.visual
                    .turn_to(glass, &self.scene, marked, ends, turn, dpi)?;
            } else {
                if resized {
                    self.visual.fit(self.scene.size, dpi)?;
                }
                self.draw(glass)?;
            }
            if let (None, Some(wave)) = (&before.wave, &self.scene.wave) {
                self.visual.run_wave(glass, wave, dpi)?;
            }
        }
        self.place(anchor)?;
        Ok(turns)
    }

    pub(crate) const fn is_turning(&self) -> bool {
        self.visual.is_turning()
    }

    pub(crate) const fn is_dragging_tile(&self) -> bool {
        matches!(self.held, Some(Held::Tile(_)))
    }

    /// The tiles are on their own: one is held, or all are on the way to their places.
    pub(crate) const fn has_loose_tiles(&self) -> bool {
        self.visual.is_dragging()
    }

    pub(crate) fn settle(&mut self, glass: &Glass) -> Result<()> {
        if self.is_dragging_tile() {
            return Ok(());
        }
        if self.visual.is_dragging() {
            self.visual.stop_drag()?;
            self.hovered = self.pointer.and_then(|pointer| self.hit_at(pointer));
            return self.draw(glass);
        }
        if self.visual.is_scrolling() {
            self.visual.stop_scroll()?;
            self.hovered = self.pointer.and_then(|pointer| self.hit_at(pointer));
            self.draw(glass)?;
        } else {
            self.visual.settle()?;
        }
        let anchor = self.anchor;
        self.place(&anchor)
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.visual.apply_look(glass, look)
    }

    pub(crate) fn fade_away(&self, glass: &Glass) -> Result<()> {
        self.visual.animate_close(glass, self.source_in_window())
    }

    fn source_in_window(&self) -> Vector2 {
        let Size { width, height } = self.scene.size;
        let rect = window_rect(width, height, &self.anchor, self.dpi);
        let from_top = match self.anchor.hangs() {
            Hangs::FromItsTop => self.anchor.origin() - rect.top,
            Hangs::OnItsBottom => self.window_height + self.anchor.origin() - rect.bottom,
        };
        Vector2::new(to_f32(self.source - rect.left), to_f32(from_top))
    }

    /// Tells whether the pointer chose a row. It only does when it moves, because a panel can open
    /// under it.
    pub(crate) fn hover(&mut self, glass: &Glass, client: Option<(i32, i32)>) -> bool {
        let moved = self.pointer.is_some() && client.is_some() && client != self.pointer;
        self.light(glass, client);
        if !moved || self.visual.is_scrolling() {
            return false;
        }
        let row = self.hovered.and_then(|hit| self.scene.row_chosen_by(hit));
        let chooses = row.is_some() && row != self.focused;
        if chooses {
            self.focus(glass, row);
        }
        chooses
    }

    fn light(&mut self, glass: &Glass, client: Option<(i32, i32)>) {
        let bar_was_lit = self.lights_bar();
        self.pointer = client;
        let point = client.map(|client| self.to_scene(client));
        self.visual.reels().look_at(point);
        let hovered = client.and_then(|client| self.hit_at(client));
        let presses = hovered.is_some_and(|hit| !self.scene.hits[hit].action.closes_a_menu());
        OVER_ACTION.with(|cell| cell.set(presses));
        let still_lit = self.lights_bar() == bar_was_lit;
        if self.visual.is_scrolling() || (hovered == self.hovered && still_lit) {
            return;
        }
        self.hovered = hovered;
        let _drawn = self.draw(glass);
    }

    fn hit_at(&self, client: (i32, i32)) -> Option<usize> {
        let point = self.to_scene(client);
        let mut hits = self.scene.hits.iter();
        hits.position(|hit| hit.area.contains(point))
    }

    fn lights_bar(&self) -> bool {
        matches!(self.held, Some(Held::Bar { .. }))
            || self.pointer.is_some_and(|pointer| {
                let point = self.to_scene(pointer);
                self.scene.list_with_bar_at(point).is_some()
            })
    }

    pub(crate) fn hold(&mut self, client: (i32, i32)) -> Option<Action> {
        let point = self.to_scene(client);
        let held = if let Some(list) = self.scene.list_with_bar_at(point) {
            Held::Bar {
                grip: list.grip(point.y),
                moved: false,
            }
        } else if self.tile_at(point).is_some() {
            Held::PressedTile(client)
        } else if let Some(hit) = self.scene.hit(point) {
            let Action::Slide(level) = &hit.action else {
                return None;
            };
            Held::Slider(level.clone())
        } else if self.content == PanelContent::Clipboard && self.has_inside(point) {
            Held::Panel(point)
        } else {
            return None;
        };
        self.held = Some(held);
        // SAFETY: `hwnd` is a window owned by this thread.
        unsafe { SetCapture(self.hwnd) };
        self.moved_to(point)
    }

    pub(crate) fn dragged_to(&mut self, client: (i32, i32)) -> Option<Action> {
        let action = self.moved_to(self.to_scene(client));
        if let Some(Held::Bar { moved, .. }) = &mut self.held {
            *moved |= action.is_some();
        }
        action
    }

    /// Where the panel goes while the user holds it.
    pub(crate) fn carried_to(&self, glass: &Glass, pointer: (i32, i32)) -> Option<Anchor> {
        let Some(Held::Panel(grip)) = self.held else {
            return None;
        };
        let anchor = self.anchor.carried(glass, self.scene.size, grip, pointer)?;
        (anchor != self.anchor).then_some(anchor)
    }

    pub(crate) fn carry(&mut self, glass: &Glass, anchor: &Anchor) -> Result<()> {
        self.source = anchor.middle();
        self.visual.hang(anchor.hangs(), self.dpi)?;
        if fitting_dpi(glass, self.scene.size, anchor) != self.dpi {
            return self.update(glass, self.scene.clone(), anchor).map(drop);
        }
        self.anchor = *anchor;
        self.place(anchor)
    }

    fn tile_at(&self, point: Point) -> Option<GridDrag> {
        GridDrag::press(self.scene.grid.as_ref()?, point)
    }

    pub(crate) fn drag_tile(&mut self, glass: &Glass, client: (i32, i32)) -> Result<()> {
        if let Some(Held::PressedTile(pressed)) = self.held {
            let threshold = drag_threshold(Dpi::new(self.anchor.dpi));
            let moved = pressed
                .0
                .abs_diff(client.0)
                .max(pressed.1.abs_diff(client.1));
            if moved <= threshold {
                return Ok(());
            }
            self.start_tile_drag(glass, pressed)?;
        }
        let point = self.to_scene(client);
        let (Some(Held::Tile(drag)), Some(grid)) = (&mut self.held, &self.scene.grid) else {
            return Ok(());
        };
        self.pointer = Some(client);
        match drag.follow(grid, point) {
            Some(corner) => self.visual.drag_to(glass, drag, corner),
            None => Ok(()),
        }
    }

    fn start_tile_drag(&mut self, glass: &Glass, pressed: (i32, i32)) -> Result<()> {
        self.settle(glass)?;
        let Some(drag) = self.tile_at(self.to_scene(pressed)) else {
            return Ok(());
        };
        let Some(grid) = &self.scene.grid else {
            return Ok(());
        };
        self.visual
            .start_drag(glass, &self.scene, grid, drag.held, self.dpi)?;
        self.held = Some(Held::Tile(drag));
        self.hovered = None;
        self.draw(glass)
    }

    pub(crate) fn release_tile(&mut self, glass: &Glass) -> TileRelease {
        match self.held {
            Some(Held::PressedTile(_)) => {
                self.let_go();
                TileRelease::Click
            }
            Some(Held::Tile(_)) => {
                let spot = self.land_tile(glass, false);
                release_capture(self.hwnd);
                TileRelease::Dropped(spot)
            }
            Some(Held::TileGivenBack) => {
                self.let_go();
                TileRelease::Dropped(None)
            }
            _ => TileRelease::NoTile,
        }
    }

    pub(crate) fn give_tile_back(&mut self, glass: &Glass) {
        self.land_tile(glass, true);
        self.held = Some(Held::TileGivenBack);
    }

    fn land_tile(&mut self, glass: &Glass, gives_back: bool) -> Option<DropSpot> {
        let Some(Held::Tile(mut drag)) = self.held.take() else {
            return None;
        };
        if gives_back {
            drag.give_back();
        }
        let _landing = self.visual.land(glass, &drag);
        drag.drop_spot(self.scene.grid.as_ref()?)
    }

    fn moved_to(&self, point: Point) -> Option<Action> {
        match self.held.as_ref()? {
            Held::PressedTile(_) | Held::Tile(_) | Held::TileGivenBack | Held::Panel(_) => None,
            Held::Slider(level) => {
                let slider = self.scene.slider(level)?;
                let percent = slider.percent_at(point.x);
                (percent != slider.percent).then(|| Action::SetLevel(level.clone(), percent))
            }
            Held::Bar { grip, .. } => {
                let list = self.scene.list.as_ref()?;
                let place = list.dragged_to(point.y, *grip);
                (place != ScrollMove::To(list.place())).then_some(Action::Scroll(list.name, place))
            }
        }
    }

    pub(crate) const fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub(crate) fn let_go(&mut self) {
        self.held = None;
        release_capture(self.hwnd);
    }

    pub(crate) fn capture_lost(&mut self, glass: &Glass) {
        if !has_capture(self.hwnd) {
            self.land_tile(glass, true);
            self.held = None;
        }
    }

    /// The app next to the focused one, which gives it its place.
    pub(crate) fn place_beside_focused(&self, direction: Direction) -> Option<DropSpot> {
        let Action::Start(StartCommand::OpenApp(moved)) = self.focused_action()? else {
            return None;
        };
        let onto = self.scene.grid.as_ref()?.neighbor(moved, direction)?;
        Some(DropSpot {
            moved: moved.clone(),
            onto: onto.id.clone(),
        })
    }

    pub(crate) fn move_focus(&mut self, glass: &Glass, step: FocusStep) {
        let focused = focus::moved(&self.scene.hits, self.focused, step);
        self.focus(glass, focused);
    }

    pub(crate) fn move_focus_across(&mut self, glass: &Glass, direction: Direction) {
        let focused = focus::moved_across(&self.scene.hits, self.focused, direction);
        self.focus(glass, focused.or(self.focused));
    }

    pub(crate) fn focus_first(&mut self, glass: &Glass, is_wanted: impl Fn(&Action) -> bool) {
        let first = focus::reading_order(&self.scene.hits)
            .into_iter()
            .find(|hit| is_wanted(&self.scene.hits[*hit].action));
        self.focus(glass, first);
    }

    pub(crate) fn is_preview(&self) -> bool {
        self.scene.is_preview()
    }

    pub(crate) const fn has_field(&self) -> bool {
        self.scene.typed.is_some()
    }

    pub(crate) fn typed(&self) -> &str {
        self.scene.typed.as_deref().unwrap_or_default()
    }

    fn focus(&mut self, glass: &Glass, hit: Option<usize>) {
        if hit != self.focused {
            self.focused = hit;
            self.accessible.set_focused(self.spoken_focus());
            let _drawn = self.draw(glass);
        }
    }

    pub(crate) fn focus_wanted_by_screen_reader(&mut self, glass: &Glass) {
        let Some(wanted) = self.accessible.take_wanted_focus() else {
            return;
        };
        let is_there = self
            .scene
            .hits
            .get(wanted.hit)
            .is_some_and(|hit| hit.action == wanted.action);
        let hit = if is_there {
            Some(wanted.hit)
        } else {
            self.position_of(&wanted.action)
        };
        if hit.is_some() {
            self.focus(glass, hit);
        }
    }

    pub(crate) fn pressed_by_screen_reader(&self) -> Option<Action> {
        match self.accessible.take_press()? {
            Press::Action(action) => self.position_of(&action.control()).map(|_| action),
            Press::Window => None,
        }
    }

    fn position_of(&self, action: &Action) -> Option<usize> {
        self.scene.hits.iter().position(|hit| hit.action == *action)
    }

    pub(crate) fn actions(&self) -> impl Iterator<Item = &Action> {
        self.scene.hits.iter().map(|hit| &hit.action)
    }

    pub(crate) fn focused_action(&self) -> Option<&Action> {
        Some(&self.scene.hits.get(self.focused?)?.action)
    }

    fn spoken_focus(&self) -> Option<Focus> {
        Some(Focus {
            hit: self.focused?,
            action: self.focused_action()?.clone(),
        })
    }

    pub(crate) fn come_to_front(&self) {
        // SAFETY: this only acts on the handle. Windows may refuse when a screen reader opened the
        // panel; then the next change of foreground closes it.
        let _focused = unsafe { SetForegroundWindow(self.hwnd) };
    }

    pub(crate) fn is_in_front(&self) -> bool {
        is_foreground(self.hwnd)
    }

    fn draw(&mut self, glass: &Glass) -> Result<()> {
        let marked = self.marked();
        self.visual.draw(glass, &self.scene, marked, self.dpi)
    }

    fn marked(&self) -> Marked {
        Marked {
            hovered: self.hovered_area(),
            focused: self.area_of(self.focused),
            bar: self.lights_bar(),
        }
    }

    fn hovered_area(&self) -> Option<Area> {
        let hit = self.scene.hits.get(self.hovered?)?;
        hit.action.lights_up().then_some(hit.area)
    }

    fn area_of(&self, hit: Option<usize>) -> Option<Area> {
        let hit = self.scene.hits.get(hit?)?;
        (hit.area.height > 0.0 && !hit.action.is_field()).then_some(hit.area)
    }

    pub(crate) fn click(&self, client: (i32, i32)) -> Click {
        let point = self.to_scene(client);
        if let Some(hit) = self.scene.hit(point) {
            return Click::Action(hit.action.clone());
        }
        if self.has_inside(point) {
            Click::Nothing
        } else {
            Click::Outside
        }
    }

    fn has_inside(&self, point: Point) -> bool {
        let size = self.scene.size;
        point.x >= 0.0 && point.y >= 0.0 && point.x < size.width && point.y < size.height
    }

    pub(crate) fn right_click(&self, client: (i32, i32)) -> Option<Action> {
        self.scene.right_click(self.to_scene(client))
    }

    pub(crate) fn scroll(&self, client: (i32, i32), delta: i32) -> Option<Action> {
        self.scene.scroll(self.to_scene(client), delta)
    }

    pub(crate) fn wheel(&self, client: (i32, i32), notches: i32) -> Option<Action> {
        self.scene.wheel(self.to_scene(client), notches).cloned()
    }

    pub(crate) fn has_moving_reels(&self) -> bool {
        self.visual.has_moving_reels()
    }

    pub(crate) fn move_reels(&mut self, glass: &Glass) {
        self.visual.reels().go_on(glass);
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.hwnd.0 as usize == wparam.0
    }

    pub(crate) fn set_accessible_name(&self, name: &str) {
        if !self.accessible.set_name(name) {
            return;
        }
        // SAFETY: `hwnd` is a window owned by this thread and the text is copied during the call.
        let _set = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(name)) };
    }

    pub(crate) fn set_switch_name(&self, name: &'static str) {
        self.accessible.set_switch_name(name);
    }

    fn to_scene(&self, (x, y): (i32, i32)) -> Point {
        let scale = scale_of(self.dpi);
        let (left, top) = self.corner();
        Point {
            x: (to_f32(x) - left) / scale,
            y: (to_f32(y) - top) / scale,
        }
    }

    /// Where the panel ends up in its window, which stays taller while the panel shrinks.
    fn corner(&self) -> (f32, f32) {
        let scale = scale_of(self.dpi);
        let margin = (MARGIN_DIPS * scale).round();
        let height = (self.scene.size.height * scale).ceil();
        match self.anchor.hangs() {
            Hangs::FromItsTop => (margin, margin),
            Hangs::OnItsBottom => (margin, to_f32(self.window_height) - margin - height),
        }
    }

    fn place(&mut self, anchor: &Anchor) -> Result<()> {
        let mut rect = window_rect(
            self.scene.size.width,
            self.scene.size.height,
            anchor,
            self.dpi,
        );
        if self.is_turning() {
            match anchor.hangs() {
                Hangs::FromItsTop => rect.bottom = rect.bottom.max(rect.top + self.window_height),
                Hangs::OnItsBottom => rect.top = rect.top.min(rect.bottom - self.window_height),
            }
        }
        self.window_height = rect.height();
        self.accessible.place(self.corner(), scale_of(self.dpi));
        self.keep_inside_band_monitor(rect, anchor.band);
        let (after, flags) = stacking::show_in_front();
        // SAFETY: `hwnd` is a window owned by this thread.
        unsafe {
            SetWindowPos(
                self.hwnd,
                after,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                flags,
            )
        }
    }

    fn keep_inside_band_monitor(&mut self, rect: Rect, band: Rect) {
        let left = (band.left - rect.left).clamp(0, rect.width());
        let right = (band.right - rect.left).clamp(left, rect.width());
        let bottom = (band.top - rect.top).clamp(0, rect.height());
        let part = Some((left, right, bottom));
        if std::mem::replace(&mut self.shown_part, part) == part {
            return;
        }
        // SAFETY: CreateRectRgn only allocates a region from plain coordinates.
        let region = unsafe { CreateRectRgn(left, 0, right, bottom) };
        // SAFETY: `hwnd` is a window owned by this thread; on success the system owns `region`.
        let applied = unsafe { SetWindowRgn(self.hwnd, Some(region), true) };
        if applied == 0 {
            // SAFETY: the system refused the region, so it is still ours to free.
            let _deleted = unsafe { DeleteObject(region.into()) };
        }
    }
}

impl Drop for PanelWindow {
    fn drop(&mut self) {
        OVER_ACTION.with(|cell| cell.set(false));
        // SAFETY: the window was created by this thread; destroying a dead handle only fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}

pub(crate) enum Click {
    Action(Action),
    Nothing,
    Outside,
}

pub(crate) fn room_for_panels(glass: &Glass, anchor: &Anchor) -> f32 {
    let dpi = glass.enlarged_for_reading(Dpi::new(anchor.dpi)).value();
    if let Some(beside) = anchor.beside_text {
        return to_f32(beside.room) / scale_of(dpi);
    }
    let above = room_above(anchor.band).map_or(f32::MAX, to_f32);
    above / scale_of(dpi) - GAP_ABOVE_BAND_DIPS - EDGE_DIPS
}

pub(crate) fn fitting_dpi(glass: &Glass, size: Size, anchor: &Anchor) -> u32 {
    let (room, around) = match anchor.beside_text {
        Some(beside) => (Some(beside.room), 0.0),
        None => (room_above(anchor.band), GAP_ABOVE_BAND_DIPS + EDGE_DIPS),
    };
    let Some(room) = room else {
        return anchor.dpi;
    };
    let tall = dips_to_whole(size.height + around);
    let wide = dips_to_whole(size.width + EDGE_DIPS * 2.0);
    glass
        .enlarged_for_reading(Dpi::new(anchor.dpi))
        .shrunk_to_fit(tall, room)
        .shrunk_to_fit(wide, anchor.band.width())
        .value()
}

fn left_inside(band: Rect, left: i32, width: i32, scale: f32) -> i32 {
    let edge = whole_pixels(EDGE_DIPS * scale);
    let furthest = (band.right - edge - width).max(band.left + edge);
    left.clamp(band.left + edge, furthest)
}

fn free_part_of(screen: &Screen, scale: f32) -> Rect {
    let edge = whole_pixels(EDGE_DIPS * scale);
    Rect {
        top: screen.work.top + edge,
        bottom: screen.work.bottom - edge,
        ..screen.work
    }
}

/// Where the taskbar is, or the last line of a screen without one.
fn band_of(screen: &Screen) -> Rect {
    Rect {
        top: screen.work.bottom.min(screen.whole.bottom - 1),
        bottom: screen.whole.bottom,
        ..screen.work
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "panel geometry is a few thousand pixels at most"
)]
pub(crate) fn window_rect(width: f32, height: f32, anchor: &Anchor, dpi: u32) -> Rect {
    let scale = scale_of(dpi);
    let margin = (MARGIN_DIPS * scale).round() as i32;
    let width = (width * scale).ceil() as i32;
    let height = (height * scale).ceil() as i32;
    let left = left_inside(anchor.band, anchor.pill.left, width, scale);
    let top = match anchor.beside_text {
        Some(beside) => beside.top_of(height),
        None => anchor.band.top - (GAP_ABOVE_BAND_DIPS * scale).round() as i32 - height,
    };
    Rect {
        left: left - margin,
        top: top - margin,
        right: left + width + margin,
        bottom: top + height + margin,
    }
}

fn post_to_control(message: u32, panel: HWND, lparam: LPARAM) {
    control::post(message, WPARAM(panel.0 as usize), lparam);
}

fn is_held_press(key: WPARAM, details: LPARAM) -> bool {
    let presses = [VK_RETURN, VK_SPACE].map(|key| usize::from(key.0));
    presses.contains(&key.0) && details.0 & KEY_WAS_DOWN != 0
}

/// The presses of the Windows key go to its shortcut and never reach the queue that `GetKeyState`
/// follows, so that key is asked for directly.
fn pressed_modifiers() -> Modifiers {
    let is_down = |key: VIRTUAL_KEY| {
        if matches!(key, VK_LWIN | VK_RWIN) {
            return is_held(key);
        }
        // SAFETY: GetKeyState only reads this thread's keyboard state.
        unsafe { GetKeyState(i32::from(key.0)) < 0 }
    };
    [
        (VK_CONTROL, Modifiers::CONTROL),
        (VK_MENU, Modifiers::ALT),
        (VK_SHIFT, Modifiers::SHIFT),
        (VK_LWIN, Modifiers::WINDOWS),
        (VK_RWIN, Modifiers::WINDOWS),
    ]
    .into_iter()
    .filter(|(key, _)| is_down(*key))
    .fold(Modifiers::default(), |all, (_, modifier)| {
        all.with(modifier)
    })
}

extern "system" fn panel_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(answer) = accessibility::answer(hwnd, message, wparam, lparam) {
        return answer;
    }
    match message {
        WM_ACTIVATE if (wparam.0 & 0xFFFF) == usize::try_from(WA_INACTIVE).unwrap_or_default() => {
            post_to_control(WM_PANEL_CLOSE, hwnd, LPARAM(0));
            LRESULT(0)
        }
        WM_KEYDOWN if is_held_press(wparam, lparam) => LRESULT(0),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let modifiers = isize::from(pressed_modifiers().bits()) << 16;
            let key = isize::try_from(wparam.0 & 0xFFFF).unwrap_or_default();
            post_to_control(WM_PANEL_KEY, hwnd, LPARAM(key | modifiers));
            LRESULT(0)
        }
        WM_CHAR => {
            let unit = isize::try_from(wparam.0 & 0xFFFF).unwrap_or_default();
            post_to_control(WM_PANEL_CHARACTER, hwnd, LPARAM(unit));
            LRESULT(0)
        }
        WM_SYSCHAR => LRESULT(0),
        WM_MOUSEMOVE => {
            if !left_button_down(wparam) {
                release_capture(hwnd);
            }
            track_leave(hwnd);
            post_to_control(WM_PANEL_HOVER, hwnd, lparam);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            post_to_control(WM_PANEL_HOVER, hwnd, LPARAM(-1));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            post_to_control(WM_PANEL_PRESS, hwnd, lparam);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            post_to_control(WM_PANEL_CAPTURE_LOST, hwnd, LPARAM(0));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            post_to_control(WM_PANEL_WHEEL, hwnd, packed_wheel(hwnd, wparam, lparam));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            post_to_control(WM_PANEL_CLICK, hwnd, lparam);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            post_to_control(WM_PANEL_MENU, hwnd, lparam);
            LRESULT(0)
        }
        WM_SETCURSOR if OVER_ACTION.with(Cell::get) => {
            // SAFETY: IDC_HAND is a system cursor, loaded without a module handle.
            if let Ok(hand) = unsafe { LoadCursorW(None, IDC_HAND) } {
                // SAFETY: `hand` is a shared system cursor.
                unsafe { SetCursor(Some(hand)) };
            }
            LRESULT(1)
        }
        // SAFETY: the arguments are passed through unchanged from the system.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
