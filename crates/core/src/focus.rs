use crate::clipboard::ClipboardCommand;
use crate::connections::ConnectionsCommand;
use crate::scene::{Action, HitArea};
use crate::sound::SoundCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusStep {
    Next,
    Previous,
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Rows out of sight are kept almost on top of each other, so the distance has to be tiny.
const SAME_ROW: f32 = 0.001;

pub fn moved(hits: &[HitArea], focused: Option<usize>, step: FocusStep) -> Option<usize> {
    let mut order = reading_order(hits);
    order.retain(|index| !hits[*index].action.closes_a_menu());
    let last = order.len().checked_sub(1)?;
    let current = focused.and_then(|focused| order.iter().position(|index| *index == focused));
    let position = match (step, current) {
        (FocusStep::First, _) | (FocusStep::Next, None) => 0,
        (FocusStep::Last, _) | (FocusStep::Previous, None) => last,
        (FocusStep::Next, Some(current)) if current == last => 0,
        (FocusStep::Next, Some(current)) => current + 1,
        (FocusStep::Previous, Some(current)) => current.checked_sub(1).unwrap_or(last),
    };
    order.get(position).copied()
}

/// The nearest row in that direction, and in it the place closest to this one.
pub fn moved_across(
    hits: &[HitArea],
    focused: Option<usize>,
    direction: Direction,
) -> Option<usize> {
    let step = match direction {
        Direction::Up | Direction::Left => FocusStep::Previous,
        Direction::Down | Direction::Right => FocusStep::Next,
    };
    let Some(from) = focused.and_then(|focused| hits.get(focused)) else {
        return moved(hits, focused, step);
    };
    let rows = match direction {
        Direction::Up | Direction::Down => hits
            .iter()
            .filter(|hit| is_beyond(from, hit, direction) && is_a_stop(hits, hit))
            .map(|hit| hit.area.top),
        Direction::Left | Direction::Right => return moved(hits, focused, step),
    };
    let row = if direction == Direction::Up {
        rows.max_by(f32::total_cmp)
    } else {
        rows.min_by(f32::total_cmp)
    }?;
    let sideways = |hit: &HitArea| (hit.area.left - from.area.left).abs();
    hits.iter()
        .enumerate()
        .filter(|(_, hit)| (hit.area.top - row).abs() < SAME_ROW && is_a_stop(hits, hit))
        .min_by(|(_, first), (_, second)| sideways(first).total_cmp(&sideways(second)))
        .map(|(index, _)| index)
}

/// The arrows go from row to row. The buttons of a row are reached from the row itself.
fn is_a_stop(hits: &[HitArea], hit: &HitArea) -> bool {
    let is_its_row = |row: &HitArea| match (&row.action, &hit.action) {
        (
            Action::Clipboard(ClipboardCommand::Paste { item, .. }),
            Action::Clipboard(
                ClipboardCommand::Delete(of)
                | ClipboardCommand::TogglePin(of)
                | ClipboardCommand::Preview(of),
            ),
        ) => item == of && row.area.width > hit.area.width,
        _ => false,
    };
    !hit.action.closes_a_menu() && !hits.iter().any(is_its_row)
}

fn is_beyond(from: &HitArea, hit: &HitArea, direction: Direction) -> bool {
    let below = hit.area.top - from.area.top;
    if direction == Direction::Up {
        below < -SAME_ROW
    } else {
        below > SAME_ROW
    }
}

pub fn kept(before: &[HitArea], after: &[HitArea], focused: usize) -> Option<usize> {
    let held = before.get(focused)?;
    let same = |hit: &HitArea| hit.action == held.action;
    let earlier_twins = before.iter().take(focused).filter(|hit| same(hit)).count();
    let twins = after.iter().enumerate().filter(|(_, hit)| same(hit));
    twins
        .take(earlier_twins + 1)
        .last()
        .map(|(index, _)| index)
        .or_else(|| {
            reading_order(after)
                .into_iter()
                .find(|index| takes_over(&held.action, &after[*index].action))
        })
        .or_else(|| {
            let place = reading_order(before)
                .iter()
                .position(|index| *index == focused)?;
            let order = reading_order(after);
            order.get(place).or(order.last()).copied()
        })
}

fn takes_over(gone: &Action, action: &Action) -> bool {
    if let (
        Action::Connections(ConnectionsCommand::Link { device: gone, .. }),
        Action::Connections(ConnectionsCommand::Link { device, .. }),
    ) = (gone, action)
    {
        return gone == device;
    }
    matches!(
        (gone, action),
        (
            Action::Connections(ConnectionsCommand::Show(_) | ConnectionsCommand::GoBack(_)),
            Action::Connections(ConnectionsCommand::Show(_) | ConnectionsCommand::GoBack(_))
        ) | (
            Action::Sound(SoundCommand::UseOutput(_)),
            Action::Sound(SoundCommand::ToggleOutputs)
        )
    )
}

pub fn reading_order(hits: &[HitArea]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..hits.len()).collect();
    order.sort_by(|first, second| {
        let (first, second) = (hits[*first].area, hits[*second].area);
        first
            .top
            .total_cmp(&second.top)
            .then(first.left.total_cmp(&second.left))
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{ConnectionsView, RadioKind};
    use crate::scene::Area;

    fn hit(left: f32, top: f32, action: Action) -> HitArea {
        HitArea {
            area: Area::new(left, top, 10.0, 10.0),
            action,
        }
    }

    #[test]
    fn opening_a_view_focuses_the_way_back_and_going_back_the_way_in() {
        let toggle = Action::Connections(ConnectionsCommand::Toggle(RadioKind::Wifi));
        let show = |view| Action::Connections(ConnectionsCommand::Show(view));
        let main = vec![
            hit(0.0, 0.0, toggle.clone()),
            hit(80.0, 0.0, show(ConnectionsView::Wifi)),
        ];
        let wifi = vec![
            hit(80.0, 0.0, toggle),
            hit(0.0, 0.0, show(ConnectionsView::Main)),
            hit(0.0, 40.0, Action::Quit),
        ];
        assert_eq!(kept(&main, &wifi, 1), Some(1));
        assert_eq!(kept(&wifi, &main, 1), Some(1));
    }

    #[test]
    fn a_device_keeps_the_focus_when_its_row_moves() {
        let link =
            |device, connect| Action::Connections(ConnectionsCommand::Link { device, connect });
        let before = vec![hit(0.0, 0.0, link(1, false)), hit(0.0, 40.0, link(2, true))];
        let after = vec![
            hit(0.0, 0.0, link(2, false)),
            hit(0.0, 40.0, link(1, false)),
        ];
        assert_eq!(kept(&before, &after, 1), Some(0));
    }

    #[test]
    fn choosing_an_output_focuses_the_closed_list() {
        let list = hit(0.0, 80.0, Action::Sound(SoundCommand::ToggleOutputs));
        let output = |id: &str| Action::Sound(SoundCommand::UseOutput(id.to_owned()));
        let open = vec![
            hit(0.0, 0.0, output("one")),
            hit(0.0, 40.0, output("two")),
            list.clone(),
        ];
        let closed = vec![
            hit(0.0, 0.0, Action::Quit),
            list,
            hit(0.0, 90.0, Action::Quit),
        ];
        assert_eq!(kept(&open, &closed, 0), Some(1));
        assert_eq!(kept(&open, &closed, 1), Some(1));
    }

    fn rows() -> Vec<HitArea> {
        vec![
            hit(80.0, 4.0, Action::DismissCard),
            hit(0.0, 0.0, Action::OpenSettings),
            hit(0.0, 40.0, Action::Quit),
        ]
    }

    #[test]
    fn focus_follows_the_reading_order_and_wraps_around() {
        let rows = rows();
        let next = |focused| moved(&rows, focused, FocusStep::Next);
        assert_eq!(next(None), Some(1));
        assert_eq!(next(Some(1)), Some(0));
        assert_eq!(next(Some(0)), Some(2));
        assert_eq!(next(Some(2)), Some(1));
        assert_eq!(moved(&rows, Some(1), FocusStep::Previous), Some(2));
        assert_eq!(moved(&rows, None, FocusStep::Previous), Some(2));
        assert_eq!(moved(&rows, Some(0), FocusStep::First), Some(1));
        assert_eq!(moved(&rows, Some(1), FocusStep::Last), Some(2));
    }

    #[test]
    fn arrows_go_to_the_nearest_place_of_the_next_row() {
        let action = || Action::ShowTray;
        let grid = [
            hit(0.0, 0.0, action()),
            hit(0.0, 50.0, action()),
            hit(90.0, 50.0, action()),
            hit(180.0, 50.0, action()),
            hit(0.0, 50.01, action()),
            hit(100.0, 50.01, action()),
        ];
        let go = |from, direction| moved_across(&grid, Some(from), direction);
        assert_eq!(go(0, Direction::Down), Some(1));
        assert_eq!(go(2, Direction::Down), Some(5));
        assert_eq!(go(3, Direction::Down), Some(5));
        assert_eq!(go(5, Direction::Up), Some(2));
        assert_eq!(go(3, Direction::Up), Some(0));
        assert_eq!(go(1, Direction::Right), Some(2));
        assert_eq!(go(2, Direction::Left), Some(1));
        assert_eq!(go(4, Direction::Down), None);
        assert_eq!(go(0, Direction::Up), None);
        assert_eq!(moved_across(&grid, None, Direction::Down), Some(0));
    }

    #[test]
    fn arrows_skip_the_buttons_of_a_row_but_not_the_ones_of_a_menu() {
        let paste = |item: &str| {
            Action::Clipboard(ClipboardCommand::Paste {
                item: item.to_owned(),
                plain: false,
            })
        };
        let delete = |item: &str| Action::Clipboard(ClipboardCommand::Delete(item.to_owned()));
        let wide = |top, action| HitArea {
            area: Area::new(0.0, top, 100.0, 38.0),
            action,
        };
        let list = [
            hit(80.0, 7.0, delete("a")),
            wide(0.0, paste("a")),
            hit(80.0, 47.0, delete("b")),
            wide(40.0, paste("b")),
        ];
        let go = |from, direction| moved_across(&list, Some(from), direction);
        assert_eq!(go(1, Direction::Down), Some(3));
        assert_eq!(go(3, Direction::Up), Some(1));
        assert_eq!(go(1, Direction::Right), Some(0));
        assert_eq!(go(0, Direction::Down), Some(3));

        let menu = [
            wide(10.0, paste("a")),
            wide(50.0, delete("a")),
            wide(0.0, Action::Clipboard(ClipboardCommand::CloseMenu)),
        ];
        let go = |from, direction| moved_across(&menu, from, direction);
        assert_eq!(go(None, Direction::Down), Some(0));
        assert_eq!(go(Some(0), Direction::Down), Some(1));
        assert_eq!(go(Some(0), Direction::Up), None);
        assert_eq!(moved(&menu, Some(1), FocusStep::Next), Some(0));
    }

    #[test]
    fn nothing_can_be_focused_without_actions() {
        assert_eq!(moved(&[], None, FocusStep::Next), None);
        assert_eq!(moved(&[], Some(3), FocusStep::Last), None);
    }

    #[test]
    fn focus_stays_on_the_same_action_when_rows_move() {
        let before = rows();
        let mut after = rows();
        after.insert(0, hit(0.0, 20.0, Action::ShowTray));
        assert_eq!(kept(&before, &after, 2), Some(3));
    }

    #[test]
    fn focus_tells_rows_with_the_same_action_apart() {
        let twins = |count: u8| -> Vec<HitArea> {
            (0..count)
                .map(|row| hit(0.0, f32::from(row) * 20.0, Action::ShowTray))
                .collect()
        };
        assert_eq!(kept(&twins(3), &twins(3), 1), Some(1));
        assert_eq!(kept(&twins(3), &twins(2), 2), Some(1));
    }

    #[test]
    fn focus_takes_the_place_of_a_removed_row() {
        let before = rows();
        let after = vec![before[1].clone(), before[2].clone()];
        assert_eq!(kept(&before, &after, 0), Some(1));
        assert_eq!(kept(&before, &after[..1], 2), Some(0));
        assert_eq!(kept(&before, &[], 2), None);
    }
}
