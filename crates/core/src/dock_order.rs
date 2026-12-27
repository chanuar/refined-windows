use crate::dock::{AppId, DockWindow};

pub fn reorder<T: PartialEq>(
    items: &mut Vec<T>,
    moved: &T,
    onto: &T,
    is_visible: impl Fn(&T) -> bool,
) -> bool {
    let position = |wanted: &T| items.iter().position(|item| item == wanted);
    let (Some(from), Some(to)) = (position(moved), position(onto)) else {
        return false;
    };
    if from == to {
        return false;
    }
    if to < from {
        items[to..=from].rotate_right(1);
        return true;
    }
    let mut passed = items.drain(from..=to);
    let moved = passed.next();
    let (visible, hidden): (Vec<T>, Vec<T>) = passed.partition(is_visible);
    let settled = visible.into_iter().chain(moved).chain(hidden);
    items.splice(from..from, settled);
    true
}

#[derive(Debug, Default)]
pub struct AppOrder(Vec<AppId>);

impl AppOrder {
    pub fn arrange(
        &mut self,
        mut windows: Vec<DockWindow>,
        is_away: impl Fn(&AppId) -> bool,
    ) -> Vec<DockWindow> {
        self.0
            .retain(|known| windows.iter().any(|window| window.app == *known) || is_away(known));
        for window in &windows {
            if !self.0.contains(&window.app) {
                self.0.push(window.app.clone());
            }
        }
        windows.sort_by_key(|window| self.0.iter().position(|known| *known == window.app));
        windows
    }

    pub fn reorder(&mut self, moved: &AppId, onto: &AppId, visible: &[AppId]) -> bool {
        reorder(&mut self.0, moved, onto, |app| visible.contains(app))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::{DockItem, WindowId, dock_items, keep_what_fits};

    fn reordered(items: &str, moved: char, onto: char, visible: &str) -> String {
        let mut letters: Vec<char> = items.chars().collect();
        reorder(&mut letters, &moved, &onto, |letter| {
            visible.contains(*letter)
        });
        letters.into_iter().collect()
    }

    #[test]
    fn a_moved_item_takes_the_place_of_the_one_it_lands_on() {
        assert_eq!(reordered("abcd", 'a', 'c', "abcd"), "bcad");
        assert_eq!(reordered("abcd", 'd', 'b', "abcd"), "adbc");
        assert_eq!(reordered("abcd", 'a', 'd', "abcd"), "bcda");
        assert_eq!(reordered("abcd", 'd', 'a', "abcd"), "dabc");
    }

    #[test]
    fn nothing_changes_without_a_real_move() {
        let mut letters = vec!['a', 'b'];
        for (moved, onto) in [('a', 'a'), ('a', 'z'), ('z', 'a')] {
            assert!(!reorder(&mut letters, &moved, &onto, |_| true));
            assert_eq!(letters, ['a', 'b']);
        }
    }

    #[test]
    fn hidden_items_stay_behind_the_icon_that_passes_over_them() {
        assert_eq!(reordered("axbyc", 'a', 'c', "abc"), "bcaxy");
        assert_eq!(reordered("axbyc", 'c', 'a', "abc"), "caxby");
        assert_eq!(reordered("xabcy", 'a', 'b', "abc"), "xbacy");
    }

    fn app(name: char) -> AppId {
        AppId::new(&name.to_string())
    }

    fn window(id: u64, name: char) -> DockWindow {
        DockWindow {
            id: WindowId(id),
            app: app(name),
            minimized: false,
        }
    }

    fn names(items: &[DockItem]) -> String {
        items.iter().map(|item| item.app.as_str()).collect()
    }

    #[test]
    fn a_crowded_dock_shows_the_same_apps_in_the_dropped_order() {
        let pins: Vec<char> = "abcdef".chars().collect();
        for running in 0_u32..64 {
            for limit in 1..=pins.len() {
                let windows: Vec<DockWindow> = (0_u64..)
                    .zip(&pins)
                    .filter(|(index, _)| (running >> index) & 1 == 1)
                    .map(|(index, &name)| window(index, name))
                    .collect();
                let shown = |pins: &[char]| {
                    let apps: Vec<AppId> = pins.iter().copied().map(app).collect();
                    let mut items = dock_items(&apps, &windows, None, &[]);
                    keep_what_fits(&mut items, limit);
                    names(&items)
                };
                let visible = shown(&pins);
                for moved in visible.chars() {
                    for onto in visible.chars().filter(|onto| *onto != moved) {
                        let mut after = pins.clone();
                        assert!(reorder(&mut after, &moved, &onto, |pin| {
                            visible.contains(*pin)
                        }));
                        assert_eq!(shown(&after), reordered(&visible, moved, onto, &visible));
                        assert_eq!(hidden_in(&after, &visible), hidden_in(&pins, &visible));
                    }
                }
            }
        }
    }

    fn hidden_in(pins: &[char], visible: &str) -> String {
        pins.iter().filter(|pin| !visible.contains(**pin)).collect()
    }

    #[test]
    fn apps_on_another_desktop_keep_their_place() {
        let mut order = AppOrder::default();
        order.arrange(vec![window(1, 'a'), window(2, 'b')], |_| false);
        order.arrange(vec![window(2, 'b')], |away| *away == app('a'));
        let arranged = order.arrange(vec![window(2, 'b'), window(1, 'a')], |_| false);
        assert_eq!(apps_of(&arranged), "ab");
    }

    fn apps_of(windows: &[DockWindow]) -> String {
        windows.iter().map(|window| window.app.as_str()).collect()
    }

    #[test]
    fn open_apps_keep_the_order_they_were_given() {
        let mut order = AppOrder::default();
        let windows = || vec![window(1, 'a'), window(2, 'b'), window(3, 'c')];
        assert_eq!(apps_of(&order.arrange(windows(), |_| false)), "abc");
        assert!(order.reorder(&app('c'), &app('a'), &[app('a'), app('b'), app('c')]));
        assert_eq!(apps_of(&order.arrange(windows(), |_| false)), "cab");
        let mut more = windows();
        more.insert(0, window(4, 'd'));
        assert_eq!(apps_of(&order.arrange(more, |_| false)), "cabd");
    }

    #[test]
    fn a_reopened_app_goes_to_the_end() {
        let mut order = AppOrder::default();
        order.arrange(vec![window(1, 'a'), window(2, 'b')], |_| false);
        order.arrange(vec![window(2, 'b')], |_| false);
        let arranged = order.arrange(vec![window(3, 'a'), window(2, 'b')], |_| false);
        assert_eq!(apps_of(&arranged), "ba");
    }

    #[test]
    fn windows_of_one_app_stay_together_in_their_own_order() {
        let mut order = AppOrder::default();
        let arranged = order.arrange(vec![window(1, 'a'), window(2, 'b'), window(3, 'a')], |_| {
            false
        });
        let ids: Vec<u64> = arranged.iter().map(|window| window.id.0).collect();
        assert_eq!(ids, [1, 3, 2]);
    }
}
