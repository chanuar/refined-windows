use crate::dock_drag::{DropSpot, slot_with_room};
use crate::focus::Direction;
use crate::scene::{Area, Point};

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub id: String,
    pub area: Area,
}

/// Things in rows of the same length that can change places. The cells are in order.
#[derive(Debug, Clone, PartialEq)]
pub struct TileGrid {
    pub view: Area,
    pub cells: Vec<Cell>,
}

impl TileGrid {
    /// The cells that show at least a part.
    pub fn in_view(&self) -> impl Iterator<Item = (usize, &Cell)> {
        let bottom = self.view.top + self.view.height;
        self.cells.iter().enumerate().filter(move |(_, cell)| {
            cell.area.top < bottom && cell.area.top + cell.area.height > self.view.top
        })
    }

    /// What the cells in view take, also outside of it.
    pub fn bounds(&self) -> Option<Area> {
        let (_, first) = self.in_view().next()?;
        let (left, top) = (first.area.left, first.area.top);
        let (right, bottom) = self
            .in_view()
            .fold((left, top), |(right, bottom), (_, cell)| {
                (
                    right.max(cell.area.left + cell.area.width),
                    bottom.max(cell.area.top + cell.area.height),
                )
            });
        Some(Area::new(left, top, right - left, bottom - top))
    }

    pub fn neighbor(&self, id: &str, direction: Direction) -> Option<&Cell> {
        let from = self.cells.iter().position(|cell| cell.id == id)?;
        let last = self.cells.len() - 1;
        let columns = self.columns();
        let to = match direction {
            Direction::Left => from.checked_sub(1)?,
            Direction::Up => from.checked_sub(columns)?,
            Direction::Right => from + 1,
            Direction::Down if from / columns < last / columns => (from + columns).min(last),
            Direction::Down => return None,
        };
        self.cells.get(to)
    }

    fn columns(&self) -> usize {
        let is_in_first_row = |cell: &&Cell| cell.area.left > self.cells[0].area.left;
        1 + self
            .cells
            .iter()
            .skip(1)
            .take_while(is_in_first_row)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridDrag {
    pub held: usize,
    grip: Point,
    onto: usize,
}

impl GridDrag {
    pub fn press(grid: &TileGrid, point: Point) -> Option<Self> {
        if !grid.view.contains(point) {
            return None;
        }
        let (held, cell) = grid.in_view().find(|(_, cell)| cell.area.contains(point))?;
        Some(Self {
            held,
            grip: Point {
                x: point.x - cell.area.left,
                y: point.y - cell.area.top,
            },
            onto: held,
        })
    }

    /// Where the corner of the held cell goes. It never leaves the rows in view.
    pub fn follow(&mut self, grid: &TileGrid, pointer: Point) -> Option<Point> {
        let held = grid.cells.get(self.held)?.area;
        let bounds = grid.bounds()?;
        let corner = Point {
            x: (pointer.x - self.grip.x)
                .min(bounds.left + bounds.width - held.width)
                .max(bounds.left),
            y: (pointer.y - self.grip.y)
                .min(bounds.top + bounds.height - held.height)
                .max(bounds.top),
        };
        let row = |area: Area| (area.top - corner.y).abs();
        let column = |area: Area| (area.left - corner.x).abs();
        self.onto = grid
            .in_view()
            .min_by(|(_, first), (_, second)| {
                let (first, second) = (first.area, second.area);
                row(first)
                    .total_cmp(&row(second))
                    .then(column(first).total_cmp(&column(second)))
            })
            .map(|(index, _)| index)?;
        Some(corner)
    }

    /// The place each cell takes while the held one is over another.
    pub fn slot_of(&self, index: usize) -> usize {
        if index == self.held {
            self.onto
        } else {
            slot_with_room(index, self.held, self.onto)
        }
    }

    pub const fn give_back(&mut self) {
        self.onto = self.held;
    }

    pub fn drop_spot(&self, grid: &TileGrid) -> Option<DropSpot> {
        let id = |index: usize| Some(grid.cells.get(index)?.id.clone());
        (self.held != self.onto).then_some(())?;
        Some(DropSpot {
            moved: id(self.held)?,
            onto: id(self.onto)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: f32 = 10.0;

    /// Three to a row, with room to see two rows.
    fn grid(ids: &str) -> TileGrid {
        scrolled(ids, 0.0)
    }

    fn scrolled(ids: &str, by: f32) -> TileGrid {
        let (mut left, mut top) = (0.0, 100.0 - by);
        let mut cells = Vec::new();
        for id in ids.chars() {
            cells.push(Cell {
                id: id.to_string(),
                area: Area::new(left, top, SIDE, SIDE),
            });
            left += SIDE;
            if left >= SIDE * 3.0 {
                (left, top) = (0.0, top + SIDE);
            }
        }
        TileGrid {
            view: Area::new(0.0, 100.0, 40.0, 20.0),
            cells,
        }
    }

    const fn at(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn dragged(grid: &TileGrid, from: Point, to: Point) -> (GridDrag, Point) {
        let mut drag = GridDrag::press(grid, from).expect("a cell there");
        let corner = drag.follow(grid, to).expect("a place for it");
        (drag, corner)
    }

    fn shown(grid: &TileGrid, drag: &GridDrag) -> String {
        let mut slots: Vec<(usize, &str)> = grid
            .cells
            .iter()
            .enumerate()
            .map(|(index, cell)| (drag.slot_of(index), cell.id.as_str()))
            .collect();
        slots.sort_unstable();
        slots.into_iter().map(|(_, id)| id).collect()
    }

    fn spot(moved: &str, onto: &str) -> DropSpot {
        DropSpot {
            moved: moved.to_owned(),
            onto: onto.to_owned(),
        }
    }

    #[test]
    fn the_others_make_room_across_rows() {
        let grid = grid("abcdef");
        let (drag, _) = dragged(&grid, at(5.0, 105.0), at(15.0, 115.0));
        assert_eq!(shown(&grid, &drag), "bcdeaf");
        assert_eq!(drag.drop_spot(&grid), Some(spot("a", "e")));

        let (drag, _) = dragged(&grid, at(25.0, 115.0), at(15.0, 105.0));
        assert_eq!(shown(&grid, &drag), "afbcde");
        assert_eq!(drag.drop_spot(&grid), Some(spot("f", "b")));
    }

    #[test]
    fn it_keeps_the_place_where_it_was_taken() {
        let (_, corner) = dragged(&grid("abcdef"), at(3.0, 104.0), at(14.0, 109.0));
        assert_eq!(corner, at(11.0, 105.0));
    }

    #[test]
    fn it_stays_inside_the_rows_and_goes_to_the_closest_place() {
        let grid = grid("abcde");
        let (drag, corner) = dragged(&grid, at(5.0, 105.0), at(900.0, 900.0));
        assert_eq!(corner, at(20.0, 110.0));
        assert_eq!(drag.drop_spot(&grid), Some(spot("a", "e")));
        let (drag, corner) = dragged(&grid, at(15.0, 115.0), at(-900.0, -900.0));
        assert_eq!(corner, at(0.0, 100.0));
        assert_eq!(drag.drop_spot(&grid), Some(spot("e", "a")));
    }

    #[test]
    fn back_in_its_place_or_given_back_nothing_changes() {
        let grid = grid("abcdef");
        let (mut drag, _) = dragged(&grid, at(5.0, 105.0), at(25.0, 105.0));
        drag.follow(&grid, at(6.0, 106.0));
        assert_eq!(drag.drop_spot(&grid), None);
        drag.follow(&grid, at(25.0, 105.0));
        drag.give_back();
        assert_eq!(drag.drop_spot(&grid), None);
        assert_eq!(shown(&grid, &drag), "abcdef");
    }

    #[test]
    fn only_what_is_in_view_can_be_taken_or_replaced() {
        let grid = scrolled("abcdefghijkl", 15.0);
        let seen: String = grid.in_view().map(|(_, cell)| cell.id.as_str()).collect();
        assert_eq!(seen, "defghijkl");
        assert_eq!(grid.bounds(), Some(Area::new(0.0, 95.0, 30.0, 30.0)));
        assert_eq!(GridDrag::press(&grid, at(5.0, 97.0)), None);
        assert_eq!(GridDrag::press(&grid, at(35.0, 105.0)), None);
        let (drag, _) = dragged(&grid, at(5.0, 107.0), at(5.0, -900.0));
        assert_eq!(drag.drop_spot(&grid), Some(spot("g", "d")));
    }

    #[test]
    fn the_neighbors_follow_the_rows() {
        let grid = grid("abcde");
        let neighbor = |id: &str, direction| {
            grid.neighbor(id, direction)
                .map_or("", |cell| cell.id.as_str())
        };
        assert_eq!(neighbor("c", Direction::Right), "d");
        assert_eq!(neighbor("d", Direction::Left), "c");
        assert_eq!(neighbor("a", Direction::Down), "d");
        assert_eq!(neighbor("e", Direction::Up), "b");
        assert_eq!(neighbor("c", Direction::Down), "e");
        for (id, direction) in [
            ("a", Direction::Left),
            ("b", Direction::Up),
            ("e", Direction::Right),
            ("d", Direction::Down),
            ("z", Direction::Right),
        ] {
            assert_eq!(neighbor(id, direction), "");
        }
    }

    #[test]
    fn without_cells_there_is_nothing_to_take() {
        let empty = grid("");
        assert_eq!(empty.bounds(), None);
        assert_eq!(GridDrag::press(&empty, at(5.0, 105.0)), None);
    }
}
