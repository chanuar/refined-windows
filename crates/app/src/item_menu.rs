use refined_windows_core::corners;
use refined_windows_core::scene::{Action, Area, HitArea, Point, Size, Weight};

use crate::language::Locale;
use crate::panel_rows::glyph_in;
use crate::panel_scenes::Column;
use crate::text_box::named_hit;
use crate::theme::style;

const MENU_WIDTH: f32 = 220.0;
pub(crate) const MENU_PADDING: f32 = 5.0;
const MENU_ROW: f32 = 33.0;
const MENU_RADIUS: f32 = corners::CARD;
const MENU_TEXT_INSET: f32 = 10.0;
const MENU_GLYPH: f32 = 16.0;
const MENU_EDGE: f32 = 12.0;
const MENU_SHIFT: f32 = 44.0;
const MENU_BORDER_ALPHA: u8 = 46;

pub(crate) struct MenuItem {
    pub(crate) text: &'static str,
    pub(crate) glyph: Option<char>,
    pub(crate) action: Action,
}

#[derive(Clone, Copy)]
pub(crate) enum MenuSpot {
    Pointer((i32, i32)),
    /// Over what it belongs to.
    Over(Area),
    /// On the right, with its lower edge there.
    UpFrom(f32),
}

pub(crate) struct Menu {
    pub(crate) items: Vec<MenuItem>,
    pub(crate) spot: MenuSpot,
    pub(crate) close: Action,
}

impl Menu {
    fn height(&self) -> f32 {
        let rows = f32::from(u8::try_from(self.items.len()).unwrap_or(u8::MAX));
        rows * MENU_ROW + MENU_PADDING * 2.0
    }

    /// What the panel has to measure for the menu to fit in it.
    pub(crate) fn height_around(&self) -> f32 {
        self.height() + MENU_EDGE * 2.0
    }

    fn corner(&self, panel: Size) -> Point {
        let tall = self.height();
        let rightmost = panel.width - MENU_WIDTH - MENU_EDGE;
        let lowest = (panel.height - tall - MENU_EDGE).max(MENU_EDGE);
        match self.spot {
            MenuSpot::Pointer((x, y)) => {
                let dips = |place: i32| f32::from(i16::try_from(place).unwrap_or_default());
                Point {
                    x: dips(x).min(rightmost),
                    y: dips(y).clamp(MENU_EDGE, lowest),
                }
            }
            MenuSpot::Over(area) => Point {
                x: (area.left + MENU_SHIFT).min(rightmost),
                y: (area.top + area.height / 2.0).clamp(MENU_EDGE, lowest),
            },
            MenuSpot::UpFrom(bottom) => Point {
                x: rightmost,
                y: bottom - tall,
            },
        }
    }
}

/// While a menu is open a click on the rest of the panel only closes it. Gives back what it covers.
pub(crate) fn draw_menu(
    column: &mut Column<'_>,
    menu: Menu,
    panel: Size,
    locale: Locale,
) -> Vec<HitArea> {
    let corner = menu.corner(panel);
    let covered = std::mem::take(&mut column.hits);
    column.labels.clear();
    let palette = column.palette;
    let area = Area::new(corner.x, corner.y, MENU_WIDTH, menu.height());
    let border = Area::new(
        area.left - 1.0,
        area.top - 1.0,
        area.width + 2.0,
        area.height + 2.0,
    );
    column.fill(border, MENU_RADIUS + 1.0, palette.menu);
    column.fill(border, MENU_RADIUS + 1.0, palette.ink(MENU_BORDER_ALPHA));
    column.fill(area, MENU_RADIUS, palette.menu);
    let mut top = area.top + MENU_PADDING;
    let text_style = style(13.0, Weight::Regular, palette.text());
    for item in menu.items {
        let row = Area::new(
            area.left + MENU_PADDING,
            top,
            area.width - MENU_PADDING * 2.0,
            MENU_ROW,
        );
        let mut left = row.left + MENU_TEXT_INSET;
        if let Some(glyph) = item.glyph {
            let place = Area::new(left, top, MENU_GLYPH, MENU_ROW);
            glyph_in(column, glyph, place, palette.text());
            left += MENU_GLYPH + MENU_TEXT_INSET;
        }
        column.y = top + (MENU_ROW - column.measure(item.text, text_style).height) / 2.0;
        column.text_at(item.text, text_style, left, None);
        named_hit(column, row, item.text.to_owned(), item.action);
        top += MENU_ROW;
    }
    named_hit(
        column,
        Area::new(0.0, 0.0, panel.width, panel.height),
        locale.pick("Cerrar el menú", "Close the menu").to_owned(),
        menu.close,
    );
    column.y = panel.height;
    covered
}
