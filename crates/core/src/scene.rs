use crate::accessibility::Label;
use crate::claude::ClaudeCommand;
use crate::clipboard::ClipboardCommand;
use crate::clock_panel::ClockPanelCommand;
use crate::connections::ConnectionsCommand;
use crate::dock::DockCommand;
use crate::figure::Reel;
use crate::grid_drag::TileGrid;
use crate::hotkey::Shortcut;
use crate::media::{Artwork, MediaCommand};
use crate::notifications::NotificationCommand;
use crate::preferences::Preference;
use crate::scroll::{ListName, ScrollList, ScrollMove};
use crate::slider::{Level, SMALL_STEP, Slider};
use crate::sound::SoundCommand;
use crate::start::{StartCommand, StartMenu};
use crate::tile::Tile;
use crate::tray::{TrayCommand, TrayGesture};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a scene is a few thousand units wide at most"
    )]
    pub fn whole(self) -> (i32, i32) {
        (self.x.round() as i32, self.y.round() as i32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub const fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= self.left
            && point.x < self.left + self.width
            && point.y >= self.top
            && point.y < self.top + self.height
    }

    pub fn holds(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.left + self.width >= other.left + other.width
            && self.top + self.height >= other.top + other.height
    }

    /// Without that much at each side.
    #[must_use]
    pub fn inside(self, edge: f32) -> Self {
        Self::new(
            self.left + edge,
            self.top + edge,
            self.width - edge * 2.0,
            self.height - edge * 2.0,
        )
    }

    pub fn surface(self) -> f32 {
        self.width * self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Color {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 255,
        }
    }

    pub const fn white(alpha: u8) -> Self {
        Self {
            red: 255,
            green: 255,
            blue: 255,
            alpha,
        }
    }

    pub const fn black(alpha: u8) -> Self {
        Self {
            red: 0,
            green: 0,
            blue: 0,
            alpha,
        }
    }

    #[must_use]
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self { alpha, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    #[default]
    Dark,
    Light,
    Contrast(ContrastColors),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContrastColors {
    pub background: Color,
    pub text: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub link: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Font {
    #[default]
    Interface,
    Icons,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
    pub color: Color,
    pub font: Font,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Text {
        origin: Point,
        text: String,
        style: TextStyle,
        max_width: Option<f32>,
    },
    Ring {
        center: Point,
        radius: f32,
        stroke: f32,
        fraction: f32,
        color: Color,
        track: Color,
        dashed_track: bool,
    },
    Circle {
        center: Point,
        radius: f32,
        fill: Color,
    },
    CircleOutline {
        center: Point,
        radius: f32,
        stroke: f32,
        color: Color,
    },
    Line {
        from: Point,
        to: Point,
        stroke: f32,
        color: Color,
    },
    Box {
        area: Area,
        radius: f32,
        fill: Color,
    },
    /// The edge of a box, inside of it.
    Outline {
        area: Area,
        radius: f32,
        stroke: f32,
        color: Color,
    },
    Polygon {
        points: Vec<Point>,
        fill: Color,
    },
    Image {
        area: Area,
        radius: f32,
        artwork: Artwork,
    },
    Clipped {
        area: Area,
        shapes: Vec<Shape>,
    },
    /// Part of a row that looks different while the keyboard or the pointer is on the row.
    Reacting {
        row: Area,
        focused: Vec<Shape>,
        hovered: Vec<Shape>,
        still: Vec<Shape>,
    },
}

/// What the keyboard and the pointer are on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Marks {
    pub focused: Option<Area>,
    pub hovered: Option<Area>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    OpenUrl(String),
    Toggle(Preference),
    RecordHotkey(Shortcut),
    OpenSettings,
    ShowPill(usize),
    DismissCard,
    ShowNotifications,
    ShowCalendar,
    Notifications(NotificationCommand),
    ClockPanel(ClockPanelCommand),
    ShowTray,
    ShowSound,
    ShowConnections,
    ShowClipboard,
    Clipboard(ClipboardCommand),
    Connections(ConnectionsCommand),
    Slide(Level),
    SetLevel(Level, u8),
    StepLevel(Level, i8),
    Sound(SoundCommand),
    Tray(TrayCommand),
    CheckForUpdates,
    Quit,
    Media(MediaCommand),
    Dock(DockCommand),
    Start(StartCommand),
    Claude(ClaudeCommand),
    Scroll(ListName, ScrollMove),
}

impl Action {
    pub fn on_right_click(&self) -> Option<Self> {
        match self {
            Self::Tray(command) => Some(Self::Tray(TrayCommand {
                gesture: TrayGesture::ShowMenu,
                ..command.clone()
            })),
            Self::Start(StartCommand::OpenApp(app)) => Some(Self::Start(StartCommand::ShowMenu(
                StartMenu::App(app.clone()),
            ))),
            Self::Clipboard(
                ClipboardCommand::Paste { item, .. }
                | ClipboardCommand::Delete(item)
                | ClipboardCommand::TogglePin(item)
                | ClipboardCommand::Preview(item),
            ) => Some(Self::Clipboard(ClipboardCommand::ShowMenu(item.clone()))),
            _ => None,
        }
    }

    #[must_use]
    pub fn at_the_pointer(self, point: Point) -> Self {
        match self {
            Self::Start(StartCommand::ShowMenu(StartMenu::App(app))) => {
                Self::Start(StartCommand::ShowMenuAt(app, point.whole()))
            }
            Self::Clipboard(ClipboardCommand::ShowMenu(item)) => {
                Self::Clipboard(ClipboardCommand::ShowMenuAt(item, point.whole()))
            }
            other => other,
        }
    }

    pub const fn on_middle_click(&self) -> Option<Self> {
        match self {
            Self::ShowSound => Some(Self::Sound(SoundCommand::ToggleMute)),
            _ => None,
        }
    }

    pub fn on_wheel(&self, notches: i32) -> Option<Self> {
        let level = match self {
            Self::ShowSound | Self::Sound(SoundCommand::ToggleMute) => Level::MainVolume,
            Self::Slide(level) => level.clone(),
            _ => return None,
        };
        let step = i8::try_from(notches * i32::from(SMALL_STEP)).ok()?;
        (step != 0).then_some(Self::StepLevel(level, step))
    }

    /// Areas as large as the panel, or drawn with their own look, get no light under the pointer.
    pub const fn lights_up(&self) -> bool {
        !self.is_field() && !self.closes_a_menu() && !matches!(self, Self::Slide(_))
    }

    /// Whether its area is what surrounds an open menu.
    pub const fn closes_a_menu(&self) -> bool {
        matches!(
            self,
            Self::Start(StartCommand::CloseMenu) | Self::Clipboard(ClipboardCommand::CloseMenu)
        )
    }

    /// Whether its area is a field to write in.
    pub const fn is_field(&self) -> bool {
        matches!(
            self,
            Self::Start(StartCommand::EditSearch)
                | Self::Clipboard(ClipboardCommand::EditSearch)
                | Self::Connections(ConnectionsCommand::EditText)
                | Self::Claude(ClaudeCommand::EditTask)
        )
    }

    pub fn on_return(&self) -> Option<Self> {
        match self {
            Self::Connections(ConnectionsCommand::EditText) => {
                Some(Self::Connections(ConnectionsCommand::Submit))
            }
            Self::Claude(ClaudeCommand::EditTask) => Some(Self::Claude(ClaudeCommand::StartTask)),
            _ => None,
        }
    }

    /// What replaces the whole text of a field.
    pub fn with_text(&self, text: String) -> Option<Self> {
        match self {
            Self::Start(StartCommand::EditSearch) => {
                Some(Self::Start(StartCommand::SetSearch(text)))
            }
            Self::Clipboard(ClipboardCommand::EditSearch) => {
                Some(Self::Clipboard(ClipboardCommand::SetSearch(text)))
            }
            Self::Connections(ConnectionsCommand::EditText) => {
                Some(Self::Connections(ConnectionsCommand::SetText(text)))
            }
            Self::Claude(ClaudeCommand::EditTask) => {
                Some(Self::Claude(ClaudeCommand::SetTask(text)))
            }
            _ => None,
        }
    }

    /// The action of the hit area this one comes from.
    #[must_use]
    pub fn control(&self) -> Self {
        match self {
            Self::Start(StartCommand::SetSearch(_)) => Self::Start(StartCommand::EditSearch),
            Self::Clipboard(ClipboardCommand::SetSearch(_)) => {
                Self::Clipboard(ClipboardCommand::EditSearch)
            }
            Self::Connections(ConnectionsCommand::SetText(_)) => {
                Self::Connections(ConnectionsCommand::EditText)
            }
            Self::Claude(ClaudeCommand::SetTask(_)) => Self::Claude(ClaudeCommand::EditTask),
            Self::SetLevel(level, _) | Self::StepLevel(level, _) => Self::Slide(level.clone()),
            other => other.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitArea {
    pub area: Area,
    pub action: Action,
}

/// Where the light of the pointer goes: over the boxes behind an area and under its text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight<'s> {
    pub below: &'s [Shape],
    pub above: &'s [Shape],
    /// The one of the box with the same shape, if there is one.
    pub radius: Option<f32>,
}

/// What one notch of the wheel does anywhere over an area.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelArea {
    pub area: Area,
    pub up: Action,
    pub down: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HoverLayer {
    pub area: Area,
    pub shapes: Vec<Shape>,
}

/// Something was turned on here. It runs over the panel once, when the scene starts to have it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    pub center: Point,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub size: Size,
    pub shapes: Vec<Shape>,
    pub hits: Vec<HitArea>,
    pub wheels: Vec<WheelArea>,
    pub hover_layers: Vec<HoverLayer>,
    pub tiles: Vec<Tile>,
    /// What moves on its own, over everything else.
    pub reels: Vec<Reel>,
    pub labels: Vec<Label>,
    pub sliders: Vec<Slider>,
    pub list: Option<ScrollList>,
    /// What can be dragged to another place.
    pub grid: Option<TileGrid>,
    pub wave: Option<Wave>,
    /// What an open menu covers. A right click there opens another menu instead.
    pub covered: Vec<HitArea>,
    /// What the field shows, if there is one.
    pub typed: Option<String>,
    /// The field shows dots instead of its text.
    pub hides_text: bool,
    /// What is under the pointer changes its own look, so it gets no light behind.
    pub lights_itself: bool,
}

impl Scene {
    pub const fn new(size: Size) -> Self {
        Self {
            size,
            shapes: Vec::new(),
            hits: Vec::new(),
            wheels: Vec::new(),
            hover_layers: Vec::new(),
            tiles: Vec::new(),
            reels: Vec::new(),
            labels: Vec::new(),
            sliders: Vec::new(),
            list: None,
            grid: None,
            wave: None,
            covered: Vec::new(),
            typed: None,
            hides_text: false,
            lights_itself: false,
        }
    }

    /// How far its figures stand above its upper edge.
    pub fn rises(&self) -> f32 {
        self.reels
            .iter()
            .map(|reel| -reel.area.top)
            .fold(0.0, f32::max)
    }

    pub fn label(&mut self, area: Area, text: impl Into<String>) {
        self.labels.push(Label {
            area,
            text: text.into(),
            checked: None,
        });
    }

    pub fn hit(&self, point: Point) -> Option<&HitArea> {
        self.hits.iter().find(|hit| hit.area.contains(point))
    }

    /// Over an open menu it does nothing, and around it another menu can open at once.
    pub fn right_click(&self, point: Point) -> Option<Action> {
        let action = &self.hit(point)?.action;
        let opens = |action: &Action| {
            action
                .on_right_click()
                .map(|action| action.at_the_pointer(point))
        };
        if self.covered.is_empty() {
            return opens(action);
        }
        if !action.closes_a_menu() {
            return None;
        }
        let under = self.covered.iter().find(|hit| hit.area.contains(point));
        under
            .and_then(|hit| opens(&hit.action))
            .or_else(|| Some(action.clone()))
    }

    /// What the wheel does to the list below the pointer. An open menu goes first.
    pub fn scroll(&self, point: Point, delta: i32) -> Option<Action> {
        if !self.covered.is_empty() {
            let mut actions = self.hits.iter().map(|hit| &hit.action);
            return actions.find(|action| action.closes_a_menu()).cloned();
        }
        let list = self.list.filter(|list| list.view.contains(point))?;
        Some(Action::Scroll(list.name, ScrollList::turned(delta)))
    }

    /// Whether it is the preview of an item that was copied.
    pub fn is_preview(&self) -> bool {
        self.hits
            .iter()
            .any(|hit| hit.action == Action::Clipboard(ClipboardCommand::ClosePreview))
    }

    /// The row of the item under the pointer, when the pointer chooses rows as the keyboard does.
    pub fn row_chosen_by(&self, hit: usize) -> Option<usize> {
        let Action::Clipboard(command) = &self.hits.get(hit)?.action else {
            return None;
        };
        if !self.lights_itself || self.is_preview() {
            return None;
        }
        let wanted = command.item()?;
        self.hits.iter().position(|hit| {
            matches!(&hit.action, Action::Clipboard(ClipboardCommand::Paste { item, .. }) if item == wanted)
        })
    }

    pub fn list_with_bar_at(&self, point: Point) -> Option<&ScrollList> {
        self.list
            .as_ref()
            .filter(|list| self.covered.is_empty() && list.is_on_bar(point))
    }

    fn is_list(&self, shape: &Shape) -> bool {
        matches!((shape, &self.list), (Shape::Clipped { area, .. }, Some(list)) if *area == list.view)
    }

    /// Whether the only difference is how far the list is scrolled.
    pub fn scrolls_to(&self, next: &Self) -> bool {
        let moves =
            matches!((&self.list, &next.list), (Some(list), Some(next)) if list.moves_to(next));
        moves
            && self.covered.is_empty()
            && next.covered.is_empty()
            && self.size == next.size
            && self.around_list().eq(next.around_list())
    }

    pub fn list_rows(&self) -> &[Shape] {
        self.list
            .as_ref()
            .map_or(&[], |list| self.drawn_in(list.view))
    }

    /// The grid has a view also when it fits whole and there is nothing to scroll.
    pub fn grid_tiles(&self) -> &[Shape] {
        self.grid
            .as_ref()
            .map_or(&[], |grid| self.drawn_in(grid.view))
    }

    fn drawn_in(&self, view: Area) -> &[Shape] {
        self.shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Clipped { area, shapes } if *area == view => Some(shapes.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Everything but the list.
    pub fn around_list(&self) -> impl Iterator<Item = &Shape> {
        self.without_list(&self.shapes)
    }

    pub fn without_list<'s>(&self, shapes: &'s [Shape]) -> impl Iterator<Item = &'s Shape> {
        shapes.iter().filter(|shape| !self.is_list(shape))
    }

    /// Whether what has the keyboard already looks like it, because its row gets its own mark.
    pub fn shows_focus(&self, focused: Area) -> bool {
        fn shows(shapes: &[Shape], area: Area) -> bool {
            shapes.iter().any(|shape| match shape {
                Shape::Clipped { shapes, .. } => shows(shapes, area),
                Shape::Reacting { row, focused, .. } => {
                    let is_mark =
                        |shape: &Shape| matches!(shape, Shape::Box { .. } | Shape::Outline { .. });
                    row.holds(area) && area.width >= row.width && focused.iter().any(is_mark)
                }
                _ => false,
            })
        }
        shows(&self.shapes, focused)
    }

    pub fn highlight(&self, lit: Area) -> Highlight<'_> {
        let behind = self
            .shapes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, shape)| match shape {
                Shape::Box { area, radius, .. } if area.holds(lit) => {
                    Some((index + 1, (*area == lit).then_some(*radius)))
                }
                _ => None,
            });
        let (from, radius) = behind.unwrap_or_default();
        let (below, above) = self.shapes.split_at(from);
        Highlight {
            below,
            above,
            radius,
        }
    }

    pub fn wheel(&self, point: Point, notches: i32) -> Option<&Action> {
        let wheel = self
            .wheels
            .iter()
            .find(|wheel| wheel.area.contains(point))?;
        match notches {
            1.. => Some(&wheel.up),
            0 => None,
            _ => Some(&wheel.down),
        }
    }

    pub fn slider(&self, level: &Level) -> Option<&Slider> {
        self.sliders.iter().find(|slider| slider.level == *level)
    }

    pub fn outermost_hit(&self, point: Point) -> Option<&HitArea> {
        self.hits
            .iter()
            .filter(|hit| hit.area.contains(point))
            .max_by(|first, second| first.area.surface().total_cmp(&second.area.surface()))
    }

    pub fn tile_at(&self, point: Point) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.area.contains(point))
    }

    pub fn hover_layers_at(&self, point: Point) -> Vec<usize> {
        self.hover_layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.area.contains(point))
            .map(|(index, _)| index)
            .collect()
    }
}

pub trait TextMetrics {
    fn measure(&self, text: &str, style: TextStyle) -> Size;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_contains_its_top_left_but_not_its_far_edges() {
        let area = Area::new(10.0, 20.0, 30.0, 40.0);
        assert!(area.contains(Point { x: 10.0, y: 20.0 }));
        assert!(area.contains(Point { x: 39.9, y: 59.9 }));
        assert!(!area.contains(Point { x: 40.0, y: 30.0 }));
        assert!(!area.contains(Point { x: 20.0, y: 60.0 }));
    }

    #[test]
    fn hit_finds_the_first_area_under_the_point() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 50.0, 50.0),
            action: Action::OpenUrl("https://example.com/a".to_owned()),
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 100.0, 100.0),
            action: Action::OpenUrl("https://example.com/b".to_owned()),
        });
        let hit = scene.hit(Point { x: 10.0, y: 10.0 }).map(|hit| &hit.action);
        assert_eq!(
            hit,
            Some(&Action::OpenUrl("https://example.com/a".to_owned()))
        );
        assert_eq!(scene.hit(Point { x: 150.0, y: 10.0 }), None);
    }

    #[test]
    fn the_wheel_and_the_middle_button_change_the_volume_without_opening_it() {
        assert_eq!(
            Action::ShowSound.on_wheel(-3),
            Some(Action::StepLevel(Level::MainVolume, -6))
        );
        assert_eq!(Action::ShowSound.on_wheel(0), None);
        assert_eq!(Action::ShowTray.on_wheel(1), None);
        assert_eq!(
            Action::ShowSound.on_middle_click(),
            Some(Action::Sound(SoundCommand::ToggleMute))
        );
        assert_eq!(Action::ShowTray.on_middle_click(), None);
        let music = Level::AppVolume("music".to_owned());
        assert_eq!(
            Action::Slide(music.clone()).on_wheel(1),
            Some(Action::StepLevel(music, 2))
        );
    }

    #[test]
    fn the_wheel_acts_on_the_area_under_the_pointer() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        scene.wheels.push(WheelArea {
            area: Area::new(0.0, 0.0, 100.0, 50.0),
            up: Action::ClockPanel(ClockPanelCommand::MoveMonths(-1)),
            down: Action::ClockPanel(ClockPanelCommand::MoveMonths(1)),
        });
        let inside = Point { x: 10.0, y: 10.0 };
        assert_eq!(
            scene.wheel(inside, 2),
            Some(&Action::ClockPanel(ClockPanelCommand::MoveMonths(-1)))
        );
        assert_eq!(
            scene.wheel(inside, -1),
            Some(&Action::ClockPanel(ClockPanelCommand::MoveMonths(1)))
        );
        assert_eq!(scene.wheel(inside, 0), None);
        assert_eq!(scene.wheel(Point { x: 10.0, y: 60.0 }, 1), None);
    }

    #[test]
    fn a_new_level_belongs_to_its_slider() {
        assert_eq!(
            Action::SetLevel(Level::MainVolume, 30).control(),
            Action::Slide(Level::MainVolume)
        );
        assert_eq!(Action::ShowTray.control(), Action::ShowTray);
    }

    #[test]
    fn outermost_hit_prefers_the_larger_area_under_the_point() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 20.0, 20.0),
            action: Action::OpenUrl("https://example.com/small".to_owned()),
        });
        scene.hits.push(HitArea {
            area: Area::new(0.0, 0.0, 100.0, 100.0),
            action: Action::OpenUrl("https://example.com/large".to_owned()),
        });
        let outermost = |x: f32| {
            scene
                .outermost_hit(Point { x, y: 10.0 })
                .map(|hit| hit.action.clone())
        };
        let large = Some(Action::OpenUrl("https://example.com/large".to_owned()));
        assert_eq!(outermost(10.0), large);
        assert_eq!(outermost(50.0), large);
        assert_eq!(outermost(150.0), None);
    }

    #[test]
    fn a_highlight_goes_over_the_boxes_behind_it_and_under_the_rest() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        let row = Area::new(10.0, 10.0, 80.0, 20.0);
        assert_eq!(scene.highlight(row).below, []);
        let filled = |area, radius| Shape::Box {
            area,
            radius,
            fill: Color::rgb(0, 0, 0),
        };
        scene.shapes = vec![
            filled(Area::new(0.0, 0.0, 100.0, 100.0), 14.0),
            filled(Area::new(12.0, 12.0, 4.0, 4.0), 2.0),
        ];
        let highlight = scene.highlight(row);
        assert_eq!((highlight.below.len(), highlight.above.len()), (1, 1));
        assert_eq!(highlight.radius, None);
        scene.shapes.insert(1, filled(row, 6.0));
        let highlight = scene.highlight(row);
        assert_eq!((highlight.below.len(), highlight.above.len()), (2, 1));
        assert_eq!(highlight.radius, Some(6.0));
    }

    #[test]
    fn a_row_with_its_own_look_shows_the_focus_and_its_buttons_do_not() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        let row = Area::new(0.0, 10.0, 100.0, 40.0);
        let look = |focused| Shape::Clipped {
            area: Area::new(0.0, 0.0, 100.0, 30.0),
            shapes: vec![Shape::Reacting {
                row,
                focused,
                hovered: Vec::new(),
                still: Vec::new(),
            }],
        };
        let cut = Area::new(0.0, 10.0, 100.0, 20.0);
        scene.shapes = vec![look(Vec::new())];
        assert!(!scene.shows_focus(cut));
        scene.shapes = vec![look(vec![Shape::Box {
            area: row,
            radius: 9.0,
            fill: Color::white(20),
        }])];
        assert!(scene.shows_focus(cut));
        assert!(!scene.shows_focus(Area::new(70.0, 12.0, 24.0, 24.0)));
    }

    #[test]
    fn the_pointer_chooses_the_row_of_the_button_it_is_on() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        let hit = |left, command| HitArea {
            area: Area::new(left, 0.0, 100.0 - left, 40.0),
            action: Action::Clipboard(command),
        };
        let paste = ClipboardCommand::Paste {
            item: "a".to_owned(),
            plain: false,
        };
        scene.hits = vec![
            hit(80.0, ClipboardCommand::Delete("a".to_owned())),
            hit(0.0, paste),
            hit(0.0, ClipboardCommand::EditSearch),
        ];
        assert_eq!(scene.row_chosen_by(0), None);
        scene.lights_itself = true;
        assert_eq!(scene.row_chosen_by(0), Some(1));
        assert_eq!(scene.row_chosen_by(1), Some(1));
        assert_eq!(scene.row_chosen_by(2), None);
        scene.hits.push(hit(0.0, ClipboardCommand::ClosePreview));
        assert!(scene.is_preview());
        assert_eq!(scene.row_chosen_by(0), None);
    }

    #[test]
    fn hover_layers_at_lists_every_layer_under_the_point() {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height: 100.0,
        });
        scene.hover_layers.push(HoverLayer {
            area: Area::new(0.0, 0.0, 100.0, 100.0),
            shapes: Vec::new(),
        });
        scene.hover_layers.push(HoverLayer {
            area: Area::new(80.0, 0.0, 20.0, 20.0),
            shapes: Vec::new(),
        });
        assert_eq!(scene.hover_layers_at(Point { x: 10.0, y: 10.0 }), vec![0]);
        assert_eq!(
            scene.hover_layers_at(Point { x: 90.0, y: 10.0 }),
            vec![0, 1]
        );
        assert_eq!(
            scene.hover_layers_at(Point { x: 110.0, y: 10.0 }),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn with_alpha_keeps_the_color() {
        assert_eq!(
            Color::rgb(1, 2, 3).with_alpha(4),
            Color {
                red: 1,
                green: 2,
                blue: 3,
                alpha: 4
            }
        );
    }
}
