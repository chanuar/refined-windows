use refined_windows_core::accessibility::Label;
use refined_windows_core::scene::{Action, Area, HitArea, Shape};

use crate::panel_scenes::Column;

pub(crate) const SCROLL_STEP: i32 = 56;
const SCROLL_BAR_WIDTH: f32 = 3.0;
const SCROLL_BAR_ALPHA: u8 = 70;
/// Hidden parts of the list keep their order for the keyboard with almost no distance.
const FOLDED: f32 = 0.000_1;

/// Where something of the list is, counted from the top of the whole list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    pub(crate) action: Action,
    pub(crate) top: f32,
    pub(crate) height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ListLayout {
    pub(crate) places: Vec<Place>,
    pub(crate) scrolled: f32,
    pub(crate) in_view: f32,
}

impl ListLayout {
    pub(crate) fn scroll(&mut self, distance: i32) {
        let distance = i16::try_from(distance).unwrap_or_default();
        self.scrolled = (self.scrolled + f32::from(distance)).max(0.0);
    }

    pub(crate) fn reveal(&mut self, action: &Action) {
        let Some(place) = self.places.iter().find(|place| place.action == *action) else {
            return;
        };
        let lowest = place.top + place.height - self.in_view;
        self.scrolled = self.scrolled.max(lowest).min(place.top);
    }
}

/// The part of the panel the list can take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ListView {
    pub(crate) top: f32,
    pub(crate) tallest: f32,
    pub(crate) scrolled: f32,
}

pub(crate) struct Spot {
    pub(crate) area: Area,
    pub(crate) name: String,
    pub(crate) action: Action,
}

pub(crate) struct Rows<'a> {
    pub(crate) column: Column<'a>,
    pub(crate) spots: Vec<Spot>,
    view: ListView,
}

impl Rows<'_> {
    pub(crate) fn unless_hidden(&mut self, draw: impl FnOnce(&mut Self)) {
        let shapes = self.column.shapes.len();
        let top = self.column.y;
        draw(self);
        if !self.sees(top, self.column.y - top) {
            self.column.shapes.truncate(shapes);
        }
    }

    pub(crate) fn sees(&self, top: f32, height: f32) -> bool {
        top + height >= self.view.top && top <= self.view.top + self.view.tallest
    }
}

pub(crate) fn draw_list(
    column: &mut Column<'_>,
    view: ListView,
    draw: impl Fn(&mut Rows<'_>),
) -> ListLayout {
    let (mut rows, height) = rows_of(column, view, &draw);
    let in_view = height.min(view.tallest);
    let scrolled = view.scrolled.clamp(0.0, height - in_view);
    if scrolled < view.scrolled {
        (rows, _) = rows_of(column, ListView { scrolled, ..view }, &draw);
    }
    let area = Area::new(0.0, view.top, column.left + column.right, in_view);
    column.shapes.push(Shape::Clipped {
        area,
        shapes: rows.column.shapes,
    });
    let places = rows
        .spots
        .iter()
        .map(|spot| Place {
            action: spot.action.clone(),
            top: spot.area.top - view.top + scrolled,
            height: spot.area.height,
        })
        .collect();
    for spot in rows.spots {
        let seen = seen_through(area, spot.area);
        column.labels.push(Label {
            area: seen,
            text: spot.name,
            checked: None,
        });
        column.hits.push(HitArea {
            area: seen,
            action: spot.action,
        });
    }
    if in_view < height {
        draw_scroll_bar(column, area, scrolled, height);
    }
    column.y = view.top + in_view;
    ListLayout {
        places,
        scrolled,
        in_view,
    }
}

fn rows_of<'a>(
    column: &Column<'a>,
    view: ListView,
    draw: &impl Fn(&mut Rows<'_>),
) -> (Rows<'a>, f32) {
    let top = view.top - view.scrolled;
    let mut rows = Rows {
        column: Column::new(
            column.metrics,
            &column.palette,
            column.left + column.right,
            column.left,
            top,
        ),
        spots: Vec::new(),
        view,
    };
    draw(&mut rows);
    let height = rows.column.y - top;
    (rows, height)
}

fn seen_through(view: Area, area: Area) -> Area {
    let edge = |y: f32| {
        let bottom = view.top + view.height;
        if y < view.top {
            view.top - (view.top - y) * FOLDED
        } else if y > bottom {
            bottom + (y - bottom) * FOLDED
        } else {
            y
        }
    };
    let bottom = area.top + area.height;
    if bottom <= view.top || area.top >= view.top + view.height {
        return Area::new(area.left, edge(area.top), area.width, 0.0);
    }
    let top = area.top.max(view.top);
    let bottom = bottom.min(view.top + view.height);
    Area::new(area.left, top, area.width, bottom - top)
}

fn draw_scroll_bar(column: &mut Column<'_>, view: Area, scrolled: f32, height: f32) {
    let length = view.height * view.height / height;
    let fill = column.palette.ink(SCROLL_BAR_ALPHA);
    column.fill(
        Area::new(
            view.width - SCROLL_BAR_WIDTH * 2.0,
            view.top + scrolled * view.height / height,
            SCROLL_BAR_WIDTH,
            length,
        ),
        SCROLL_BAR_WIDTH / 2.0,
        fill,
    );
}
