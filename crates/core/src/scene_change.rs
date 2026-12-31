use crate::scene::{Action, Area, Point, Scene, Shape};

/// Positions come from adding many heights, so equal ones can differ by a hair.
const SAME: f32 = 0.05;
/// A line of text is a little taller than its size, whatever the font.
const LINE_HEIGHT: f32 = 1.5;

/// How the content of an open panel gives way to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Forward,
    Backward,
    Fade,
}

/// The heights at the top and at the bottom that look the same in both scenes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommonEnds {
    pub top: f32,
    pub bottom: f32,
}

impl Action {
    /// `None` leaves the panel to follow its new height, if it changes.
    pub const fn turn(&self) -> Option<Turn> {
        use crate::claude::{ClaudeCommand, Neighbor};
        use crate::clipboard::ClipboardCommand;
        use crate::clock_panel::ClockPanelCommand;
        use crate::connections::ConnectionsCommand;
        use crate::sound::SoundCommand;
        use crate::start::StartCommand;

        match self {
            Self::Connections(ConnectionsCommand::GoBack(_))
            | Self::Start(StartCommand::ShowPinned)
            | Self::Claude(
                ClaudeCommand::ShowList | ClaudeCommand::ShowNeighbor(Neighbor::Previous),
            ) => Some(Turn::Backward),
            Self::Connections(ConnectionsCommand::Show(_) | ConnectionsCommand::Choose(_))
            | Self::Start(StartCommand::ShowAllApps)
            | Self::Claude(
                ClaudeCommand::ShowOptions
                | ClaudeCommand::ShowNewTask
                | ClaudeCommand::ShowNeighbor(Neighbor::Next)
                | ClaudeCommand::SendChoices(_),
            ) => Some(Turn::Forward),
            Self::ClockPanel(ClockPanelCommand::MoveMonths(months)) => Some(if *months < 0 {
                Turn::Backward
            } else {
                Turn::Forward
            }),
            Self::Start(
                StartCommand::ShowMenu(_)
                | StartCommand::ShowMenuAt(..)
                | StartCommand::CloseMenu
                | StartCommand::Pin(_)
                | StartCommand::Unpin(_)
                | StartCommand::PinToTaskbar(_),
            )
            | Self::ClockPanel(
                ClockPanelCommand::ShowThisMonth
                | ClockPanelCommand::ToggleApp(_)
                | ClockPanelCommand::ToggleDoNotDisturb,
            )
            | Self::Notifications(_)
            | Self::Clipboard(
                ClipboardCommand::Delete(_)
                | ClipboardCommand::TogglePin(_)
                | ClipboardCommand::ShowView(_)
                | ClipboardCommand::StepView(_)
                | ClipboardCommand::AskDeleteAll
                | ClipboardCommand::KeepAll
                | ClipboardCommand::DeleteAll
                | ClipboardCommand::ShowMenu(_)
                | ClipboardCommand::ShowMenuAt(..)
                | ClipboardCommand::CloseMenu,
            )
            | Self::Connections(
                ConnectionsCommand::Toggle(_) | ConnectionsCommand::AnswerPairing { .. },
            )
            | Self::Claude(_)
            | Self::Sound(SoundCommand::ToggleMute)
            | Self::Toggle(_) => Some(Turn::Fade),
            _ => None,
        }
    }
}

pub fn common_ends(before: &Scene, after: &Scene) -> CommonEnds {
    let shortest = before.size.height.min(after.size.height);
    let grown = after.size.height - before.size.height;
    let old: Vec<Placed> = before.shapes.iter().map(Placed::of).collect();
    let new: Vec<Placed> = after.shapes.iter().map(Placed::of).collect();
    let top = different(&old, &new, 0.0)
        .chain(different(&new, &old, 0.0))
        .map(|shape| shape.top)
        .fold(shortest, f32::min)
        .max(0.0);
    let below_old = different(&old, &new, grown).map(|shape| before.size.height - shape.bottom);
    let below_new = different(&new, &old, -grown).map(|shape| after.size.height - shape.bottom);
    let bottom = below_old
        .chain(below_new)
        .fold(shortest, f32::min)
        .clamp(0.0, shortest - top);
    CommonEnds { top, bottom }
}

fn different<'a>(
    shapes: &'a [Placed],
    others: &'a [Placed],
    moved: f32,
) -> impl Iterator<Item = &'a Placed> {
    shapes
        .iter()
        .filter(move |shape| !others.iter().any(|other| shape.is_same(other, moved)))
}

struct Placed {
    shape: Shape,
    heights: Vec<f32>,
    top: f32,
    bottom: f32,
}

impl Placed {
    fn of(shape: &Shape) -> Self {
        let mut heights = Vec::new();
        let mut shape = shape.clone();
        let (top, bottom) = shape.span();
        take_heights(&mut shape, &mut heights);
        Self {
            shape,
            heights,
            top,
            bottom,
        }
    }

    fn is_same(&self, other: &Self, moved: f32) -> bool {
        self.heights.len() == other.heights.len()
            && self
                .heights
                .iter()
                .zip(&other.heights)
                .all(|(height, other)| (height + moved - other).abs() < SAME)
            && self.shape == other.shape
    }
}

impl Shape {
    /// The heights where it starts and ends, a little generous with texts.
    pub fn span(&self) -> (f32, f32) {
        extent(self)
    }
}

fn extent(shape: &Shape) -> (f32, f32) {
    let around = |center: &Point, reach: f32| (center.y - reach, center.y + reach);
    let within = |area: &Area| (area.top, area.top + area.height);
    match shape {
        Shape::Text { origin, style, .. } => (origin.y, origin.y + style.size * LINE_HEIGHT),
        Shape::Ring {
            center,
            radius,
            stroke,
            ..
        }
        | Shape::CircleOutline {
            center,
            radius,
            stroke,
            ..
        } => around(center, radius + stroke),
        Shape::Circle { center, radius, .. } => around(center, *radius),
        Shape::Line {
            from, to, stroke, ..
        } => (from.y.min(to.y) - stroke, from.y.max(to.y) + stroke),
        Shape::Polygon { points, .. } => points
            .iter()
            .fold((f32::MAX, f32::MIN), |(top, bottom), point| {
                (top.min(point.y), bottom.max(point.y))
            }),
        Shape::Box { area, .. }
        | Shape::Outline { area, .. }
        | Shape::Image { area, .. }
        | Shape::Clipped { area, .. }
        | Shape::Reacting { row: area, .. } => within(area),
    }
}

fn take_heights(shape: &mut Shape, heights: &mut Vec<f32>) {
    let mut take = |height: &mut f32| heights.push(std::mem::take(height));
    match shape {
        Shape::Text { origin, .. } => take(&mut origin.y),
        Shape::Ring { center, .. }
        | Shape::Circle { center, .. }
        | Shape::CircleOutline { center, .. } => take(&mut center.y),
        Shape::Line { from, to, .. } => {
            take(&mut from.y);
            take(&mut to.y);
        }
        Shape::Polygon { points, .. } => points.iter_mut().for_each(|point| take(&mut point.y)),
        Shape::Box { area, .. } | Shape::Outline { area, .. } | Shape::Image { area, .. } => {
            take(&mut area.top);
        }
        Shape::Clipped { area, shapes } => {
            take(&mut area.top);
            for shape in shapes {
                take_heights(shape, heights);
            }
        }
        Shape::Reacting {
            row,
            focused,
            hovered,
            still,
        } => {
            take(&mut row.top);
            for shape in focused.iter_mut().chain(hovered).chain(still) {
                take_heights(shape, heights);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock_panel::ClockPanelCommand;
    use crate::connections::{ConnectionsCommand, ConnectionsView};
    use crate::scene::{Color, Size, TextStyle, Weight};
    use crate::scroll::{ListName, ScrollMove};

    const INK: Color = Color {
        red: 255,
        green: 255,
        blue: 255,
        alpha: 255,
    };

    fn text(text: &str, y: f32) -> Shape {
        Shape::Text {
            origin: Point { x: 10.0, y },
            text: text.to_owned(),
            style: TextStyle {
                size: 10.0,
                weight: Weight::Regular,
                color: INK,
                font: crate::scene::Font::Interface,
            },
            max_width: None,
        }
    }

    fn scene(height: f32, shapes: Vec<Shape>) -> Scene {
        let mut scene = Scene::new(Size {
            width: 100.0,
            height,
        });
        scene.shapes = shapes;
        scene
    }

    fn assert_ends(before: &Scene, after: &Scene, top: f32, bottom: f32) {
        let ends = common_ends(before, after);
        assert!((ends.top - top).abs() < 0.2, "{ends:?}");
        assert!((ends.bottom - bottom).abs() < 0.2, "{ends:?}");
    }

    #[test]
    fn a_list_that_opens_keeps_what_is_above_and_below_it() {
        let closed = scene(100.0, vec![text("title", 10.0), text("link", 80.0)]);
        let open = scene(
            160.0,
            vec![
                text("title", 10.0),
                text("one", 40.0),
                text("two", 70.0),
                text("link", 140.001),
            ],
        );
        assert_ends(&closed, &open, 40.0, 60.0);
        assert_ends(&open, &closed, 40.0, 60.0);
    }

    #[test]
    fn another_view_shares_nothing() {
        let main = scene(100.0, vec![text("connections", 10.0), text("more", 80.0)]);
        let wifi = scene(140.0, vec![text("wifi", 10.0), text("networks", 120.0)]);
        assert_ends(&main, &wifi, 10.0, 5.0);
    }

    #[test]
    fn equal_scenes_share_everything_without_overlapping() {
        let one = scene(100.0, vec![text("title", 10.0)]);
        let ends = common_ends(&one, &one);
        assert!((ends.top + ends.bottom - 100.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_list_scrolled_inside_its_area_is_different() {
        let list = |y: f32| Shape::Clipped {
            area: Area::new(0.0, 30.0, 100.0, 40.0),
            shapes: vec![text("row", y)],
        };
        let before = scene(100.0, vec![text("title", 10.0), list(30.0)]);
        let after = scene(100.0, vec![text("title", 10.0), list(20.0)]);
        assert_ends(&before, &after, 30.0, 30.0);
    }

    #[test]
    fn views_and_months_turn_to_the_side_they_are_on() {
        let show = |view| Action::Connections(ConnectionsCommand::Show(view)).turn();
        assert_eq!(show(ConnectionsView::Wifi), Some(Turn::Forward));
        assert_eq!(show(ConnectionsView::Bluetooth), Some(Turn::Forward));
        let back = Action::Connections(ConnectionsCommand::GoBack(ConnectionsView::Wifi));
        assert_eq!(back.turn(), Some(Turn::Backward));
        let month = |months| Action::ClockPanel(ClockPanelCommand::MoveMonths(months)).turn();
        assert_eq!(month(-1), Some(Turn::Backward));
        assert_eq!(month(1), Some(Turn::Forward));
        assert_eq!(Action::ShowTray.turn(), None);
    }

    #[test]
    fn a_full_list_that_opens_an_app_fades_and_scrolling_it_does_not() {
        let turn = |command| Action::ClockPanel(command).turn();
        assert_eq!(
            turn(ClockPanelCommand::ToggleApp("chat".to_owned())),
            Some(Turn::Fade)
        );
        let scroll = Action::Scroll(ListName::Notifications, ScrollMove::By(56));
        assert_eq!(scroll.turn(), None);
    }
}
