use refined_windows_core::dock::{DockCommand, DockItem, Thumbnail, WindowId, on_click};
use refined_windows_core::layout::BandSpacing;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::count_label;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, HoverLayer, Point, Scene, Shape, Size, TextMetrics, TextStyle,
    Weight,
};
use refined_windows_core::tile::{Lane, Mark, Tile};

use crate::close_button;
use crate::language::Locale;
use crate::pill_scenes::PILL_HEIGHT;
use crate::theme::{Palette, style};

const SLOT_WIDTH: f32 = 44.0;
const MIN_SLOT_WIDTH: f32 = 32.0;
const COMFORTABLE_WIDTH: u32 = BandSpacing::DEFAULT.reserved_center_width;
const ICON_SIZE: f32 = 26.0;
const ICON_RADIUS: f32 = 6.0;
const ICON_TOP: f32 = 4.0;
const PADDING_X: f32 = 6.0;
const BADGE_HEIGHT: f32 = 15.0;
const BADGE_PADDING: f32 = 4.0;
const BADGE_RING: f32 = 1.0;
const BADGE_RING_ALPHA: u8 = 150;
const BADGE_TEXT_SIZE: f32 = 9.0;
const INDICATOR_HEIGHT: f32 = 3.0;
const INDICATOR_BOTTOM: f32 = 2.0;
const SECOND_MARK_WIDTH: f32 = 4.0;
const SECOND_MARK_GAP: f32 = 3.0;
const RUNNING_WIDTH: f32 = 6.0;
const ACTIVE_WIDTH: f32 = 18.0;
const START_TILE_ID: &str = "start";
const RUNNING_ALPHA: u8 = 150;
const PICTURE_HEIGHT: f32 = 132.0;
const NARROWEST_PICTURE: f32 = 92.0;
const WIDEST_PICTURE: f32 = 236.0;
const TAG_HEIGHT: f32 = 28.0;
const TAG_RADIUS: f32 = 9.0;
const TAG_PADDING: f32 = 8.0;
const TAG_OUTLINE: f32 = 1.0;
const TAG_TO_PICTURE: f32 = 6.0;
const NAME_PADDING: f32 = 12.0;
const LONGEST_NAME: f32 = 260.0;
const ROOM_FOR_ROUNDING: f32 = 1.0;
const PREVIEW_PADDING: f32 = 12.0;
const CARD_GAP: f32 = 20.0;
const ROW_GAP: f32 = 16.0;
const CLOSE_DIAMETER: f32 = 20.0;
const PREVIEWS_PER_ROW: usize = 6;
pub(crate) const MAX_PREVIEWS: usize = PREVIEWS_PER_ROW * 3;
const CARD_HEIGHT: f32 = TAG_HEIGHT + TAG_TO_PICTURE + PICTURE_HEIGHT;
pub(crate) const START_SLOTS: usize = 1;
const START_TILE: f32 = 8.0;
const START_TILE_GAP: f32 = 2.0;
const START_TILE_RADIUS: f32 = 1.5;

pub(crate) struct DockSlot<'a> {
    pub(crate) item: &'a DockItem,
    pub(crate) icon: Option<Artwork>,
    pub(crate) initial: char,
    pub(crate) name: String,
    pub(crate) unread: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SlotRow {
    count: usize,
    width: f32,
}

impl SlotRow {
    pub(crate) fn fitting(apps: usize, available: u32) -> Self {
        let room = to_dips(available) - PADDING_X * 2.0;
        let most = whole_slots(room / MIN_SLOT_WIDTH).max(START_SLOTS);
        let count = (apps + START_SLOTS).min(most);
        let shared = to_dips(COMFORTABLE_WIDTH.min(available)) - PADDING_X * 2.0;
        let width = (shared / slots_to_f32(count))
            .floor()
            .clamp(MIN_SLOT_WIDTH, SLOT_WIDTH);
        Self { count, width }
    }

    pub(crate) const fn apps(self) -> usize {
        self.count - START_SLOTS
    }

    fn total_width(self) -> f32 {
        PADDING_X * 2.0 + self.width * slots_to_f32(self.count)
    }

    pub(crate) fn area(self, index: usize) -> Area {
        Area::new(
            PADDING_X + self.width * slots_to_f32(index),
            0.0,
            self.width,
            PILL_HEIGHT,
        )
    }

    pub(crate) fn at(self, x: f32) -> Option<usize> {
        (0..self.count).find(|&index| {
            let area = self.area(index);
            x >= area.left && x < area.left + area.width
        })
    }
}

fn slots_to_f32(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

fn to_dips(width: u32) -> f32 {
    f32::from(u16::try_from(width).unwrap_or(u16::MAX))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a taskbar holds a few hundred slots at most and the value is not negative"
)]
fn whole_slots(slots: f32) -> usize {
    slots.max(0.0) as usize
}

pub(crate) fn dock_scene(
    row: SlotRow,
    slots: &[DockSlot<'_>],
    foreground: Option<WindowId>,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut scene = Scene::new(Size {
        width: row.total_width(),
        height: PILL_HEIGHT,
    });
    let start = row.area(0);
    scene.tiles.push(start_tile(start, palette));
    scene.label(start, locale.pick("Inicio", "Start"));
    scene.hits.push(HitArea {
        area: start,
        action: Action::Dock(DockCommand::OpenStart),
    });
    for (index, slot) in slots.iter().enumerate() {
        let area = row.area(index + START_SLOTS);
        scene.tiles.push(app_tile(slot, area, palette, metrics));
        scene.label(area, spoken_name(slot, locale));
        scene.hits.push(HitArea {
            area,
            action: Action::Dock(on_click(slot.item, foreground)),
        });
    }
    scene
}

fn spoken_name(slot: &DockSlot<'_>, locale: Locale) -> String {
    let mut parts = vec![slot.name.clone()];
    match slot.item.windows.len() {
        0 => {}
        1 => parts.push(locale.pick("1 ventana abierta", "1 open window").to_owned()),
        count => parts.push(format!(
            "{count} {}",
            locale.pick("ventanas abiertas", "open windows")
        )),
    }
    if slot.unread > 0 {
        parts.push(format!(
            "{} {}",
            slot.unread,
            locale.pick("sin leer", "unread")
        ));
    }
    if slot.item.flashing {
        parts.push(locale.pick("pide atención", "needs attention").to_owned());
    }
    parts.join(", ")
}

fn start_tile(slot: Area, palette: &Palette) -> Tile {
    let span = START_TILE * 2.0 + START_TILE_GAP;
    let left = slot.left + (slot.width - span) / 2.0;
    let top = ICON_TOP + (ICON_SIZE - span) / 2.0;
    let squares =
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(column, row)| Shape::Box {
            area: Area::new(
                left + column * (START_TILE + START_TILE_GAP),
                top + row * (START_TILE + START_TILE_GAP),
                START_TILE,
                START_TILE,
            ),
            radius: START_TILE_RADIUS,
            fill: palette.text(),
        });
    Tile {
        id: START_TILE_ID.to_owned(),
        area: slot,
        icon: icon_area(slot),
        shapes: squares.into(),
        active: false,
        mark: None,
        second_mark: None,
        lane: Lane::Fixed,
    }
}

fn icon_area(slot: Area) -> Area {
    Area::new(
        slot.left + (slot.width - ICON_SIZE) / 2.0,
        ICON_TOP,
        ICON_SIZE,
        ICON_SIZE,
    )
}

const MENU_WIDTH: f32 = 236.0;
const MENU_ROW_INSET: f32 = 6.0;
const MENU_PADDING_X: f32 = MENU_ROW_INSET + 12.0;
const MENU_ROW_HEIGHT: f32 = 32.0;

pub(crate) fn menu_scene(item: &DockItem, palette: &Palette, locale: Locale) -> Scene {
    let open = if item.running() {
        locale.pick("Abrir otra ventana", "Open a new window")
    } else {
        locale.pick("Abrir", "Open")
    };
    let mut rows = vec![(open, Action::Dock(DockCommand::Launch(item.app.clone())))];
    rows.push(if item.pinned {
        (
            locale.pick("Desanclar de la barra", "Unpin from the taskbar"),
            Action::Dock(DockCommand::Unpin(item.app.clone())),
        )
    } else {
        (
            locale.pick("Anclar a la barra", "Pin to the taskbar"),
            Action::Dock(DockCommand::Pin(item.app.clone())),
        )
    });
    match item.windows.len() {
        0 => {}
        1 => rows.push((
            locale.pick("Cerrar ventana", "Close window"),
            Action::Dock(DockCommand::CloseWindows(item.app.clone())),
        )),
        _ => rows.push((
            locale.pick("Cerrar todas las ventanas", "Close all windows"),
            Action::Dock(DockCommand::CloseWindows(item.app.clone())),
        )),
    }
    rows_scene(rows, MENU_WIDTH, palette)
}

pub(crate) fn band_menu_rows(locale: Locale) -> Vec<(&'static str, Action)> {
    vec![
        (
            locale.pick("Historial del portapapeles", "Clipboard history"),
            Action::ShowClipboard,
        ),
        (
            locale.pick("Administrador de tareas", "Task Manager"),
            Action::Dock(DockCommand::OpenTaskManager),
        ),
        (
            locale.pick("Configuración de la barra de tareas", "Taskbar settings"),
            Action::Dock(DockCommand::OpenTaskbarSettings),
        ),
        (
            locale.pick("Ajustes de Refined Windows", "Refined Windows settings"),
            Action::OpenSettings,
        ),
    ]
}

pub(crate) fn band_menu_scene(
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let rows = band_menu_rows(locale);
    let label = menu_label(palette);
    let widest = rows
        .iter()
        .map(|(text, _)| metrics.measure(text, label).width)
        .fold(0.0, f32::max);
    let width = (widest + MENU_PADDING_X * 2.0).ceil().max(MENU_WIDTH);
    rows_scene(rows, width, palette)
}

fn menu_label(palette: &Palette) -> TextStyle {
    style(13.0, Weight::Regular, palette.text())
}

fn rows_scene(rows: Vec<(&str, Action)>, width: f32, palette: &Palette) -> Scene {
    let height = MENU_ROW_INSET * 2.0
        + MENU_ROW_HEIGHT * f32::from(u8::try_from(rows.len()).unwrap_or(u8::MAX));
    let mut scene = Scene::new(Size { width, height });
    let label = menu_label(palette);
    let mut top = MENU_ROW_INSET;
    for (text, action) in rows {
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: MENU_PADDING_X,
                y: top + (MENU_ROW_HEIGHT - label.size * 1.3) / 2.0,
            },
            text: text.to_owned(),
            style: label,
            max_width: Some(width - MENU_PADDING_X * 2.0),
        });
        scene.hits.push(HitArea {
            area: Area::new(
                MENU_ROW_INSET,
                top,
                width - MENU_ROW_INSET * 2.0,
                MENU_ROW_HEIGHT,
            ),
            action,
        });
        top += MENU_ROW_HEIGHT;
    }
    scene
}

pub(crate) struct PreviewWindow {
    pub(crate) id: WindowId,
    pub(crate) title: String,
    /// Its width for each unit of height.
    pub(crate) proportion: f32,
}

impl PreviewWindow {
    fn picture_width(&self) -> f32 {
        (PICTURE_HEIGHT * self.proportion)
            .round()
            .clamp(NARROWEST_PICTURE, WIDEST_PICTURE)
    }
}

pub(crate) fn preview_scene(
    windows: &[PreviewWindow],
    left_out: usize,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Option<(Scene, Vec<Thumbnail>)> {
    let rows: Vec<&[PreviewWindow]> = windows.chunks(PREVIEWS_PER_ROW).collect();
    let widest = rows.iter().map(|row| row_width(row)).reduce(f32::max)?;
    let mut scene = Scene::new(Size {
        width: widest + PREVIEW_PADDING * 2.0,
        height: (CARD_HEIGHT + ROW_GAP) * slots_to_f32(rows.len()) - ROW_GAP
            + PREVIEW_PADDING * 2.0,
    });
    let mut thumbnails = Vec::with_capacity(windows.len());
    let mut top = PREVIEW_PADDING;
    for row in rows {
        let mut left = ((scene.size.width - row_width(row)) / 2.0).round();
        for window in row {
            let card = Area::new(left, top, window.picture_width(), CARD_HEIGHT);
            thumbnails.push(add_card(&mut scene, window, card, palette, locale));
            left += card.width + CARD_GAP;
        }
        top += CARD_HEIGHT + ROW_GAP;
    }
    add_left_out(&mut scene, left_out, palette, metrics, locale);
    Some((scene, thumbnails))
}

fn row_width(row: &[PreviewWindow]) -> f32 {
    let pictures: f32 = row.iter().map(PreviewWindow::picture_width).sum();
    pictures + CARD_GAP * slots_to_f32(row.len().saturating_sub(1))
}

fn add_card(
    scene: &mut Scene,
    window: &PreviewWindow,
    card: Area,
    palette: &Palette,
    locale: Locale,
) -> Thumbnail {
    let tag = Area::new(card.left, card.top, card.width, TAG_HEIGHT);
    let button = close_button_area(card);
    scene
        .shapes
        .extend(tag_shapes(tag, palette.tag.fill, palette));
    let title = |end: f32| {
        let left = tag.left + TAG_PADDING;
        let room = Area::new(left, tag.top, end - TAG_PADDING - left, tag.height);
        tag_text(&window.title, room, palette)
    };
    scene.shapes.push(title(card.left + card.width));
    let mut lit = tag_shapes(tag, palette.tag.hovered, palette);
    lit.push(title(button.left + TAG_PADDING / 2.0));
    scene.hover_layers.push(HoverLayer {
        area: card,
        shapes: lit,
    });
    close_button::add(
        scene,
        card,
        button,
        Action::Dock(DockCommand::CloseWindow(window.id)),
        palette,
        locale,
    );
    scene.hits.push(HitArea {
        area: card,
        action: Action::Dock(DockCommand::Activate(window.id)),
    });
    Thumbnail {
        window: window.id,
        area: Area::new(
            card.left,
            tag.top + TAG_HEIGHT + TAG_TO_PICTURE,
            card.width,
            PICTURE_HEIGHT,
        ),
    }
}

fn close_button_area(card: Area) -> Area {
    let inset = (TAG_HEIGHT - CLOSE_DIAMETER) / 2.0;
    Area::new(
        card.left + card.width - inset - CLOSE_DIAMETER,
        card.top + inset,
        CLOSE_DIAMETER,
        CLOSE_DIAMETER,
    )
}

fn tag_shapes(area: Area, fill: Color, palette: &Palette) -> Vec<Shape> {
    let outline = Area::new(
        area.left - TAG_OUTLINE,
        area.top - TAG_OUTLINE,
        area.width + TAG_OUTLINE * 2.0,
        area.height + TAG_OUTLINE * 2.0,
    );
    let shine = |x: f32| Point {
        x,
        y: area.top + TAG_OUTLINE / 2.0,
    };
    vec![
        Shape::Box {
            area: outline,
            radius: TAG_RADIUS + TAG_OUTLINE,
            fill: palette.tag.outline,
        },
        Shape::Box {
            area,
            radius: TAG_RADIUS,
            fill,
        },
        Shape::Line {
            from: shine(area.left + TAG_RADIUS),
            to: shine(area.left + area.width - TAG_RADIUS),
            stroke: TAG_OUTLINE,
            color: palette.tag.shine,
        },
    ]
}

fn tag_style(palette: &Palette) -> TextStyle {
    style(12.0, Weight::Regular, palette.text())
}

fn tag_text(text: &str, room: Area, palette: &Palette) -> Shape {
    let style = tag_style(palette);
    Shape::Text {
        origin: Point {
            x: room.left,
            y: room.top + (room.height - style.size * 1.3) / 2.0,
        },
        text: text.to_owned(),
        style,
        max_width: Some(room.width),
    }
}

/// The name of an app without open windows.
pub(crate) fn name_scene(name: &str, palette: &Palette, metrics: &dyn TextMetrics) -> Scene {
    let width = tag_width(name, palette, metrics);
    let mut scene = Scene::new(Size {
        width: width + PREVIEW_PADDING * 2.0,
        height: PREVIEW_PADDING,
    });
    add_centered_tag(&mut scene, name, width, palette);
    scene.size.height += PREVIEW_PADDING;
    scene
}

fn tag_width(text: &str, palette: &Palette, metrics: &dyn TextMetrics) -> f32 {
    let text = metrics.measure(text, tag_style(palette)).width.ceil();
    (text + ROOM_FOR_ROUNDING).min(LONGEST_NAME) + NAME_PADDING * 2.0
}

fn add_centered_tag(scene: &mut Scene, text: &str, width: f32, palette: &Palette) {
    let tag = Area::new(
        ((scene.size.width - width) / 2.0).round(),
        scene.size.height,
        width,
        TAG_HEIGHT,
    );
    scene
        .shapes
        .extend(tag_shapes(tag, palette.tag.fill, palette));
    let room = Area::new(
        tag.left + NAME_PADDING,
        tag.top,
        tag.width - NAME_PADDING * 2.0,
        tag.height,
    );
    scene.shapes.push(tag_text(text, room, palette));
    scene.size.height += TAG_HEIGHT;
}

fn add_left_out(
    scene: &mut Scene,
    count: usize,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) {
    let text = match count {
        0 => return,
        1 => locale.pick("1 ventana más", "1 more window").to_owned(),
        count => format!("{count} {}", locale.pick("ventanas más", "more windows")),
    };
    let width = tag_width(&text, palette, metrics);
    add_centered_tag(scene, &text, width, palette);
    scene.size.height += PREVIEW_PADDING;
}

fn app_tile(slot: &DockSlot<'_>, area: Area, palette: &Palette, metrics: &dyn TextMetrics) -> Tile {
    let icon = icon_area(area);
    let mut shapes = match &slot.icon {
        Some(artwork) => vec![Shape::Image {
            area: icon,
            radius: 0.0,
            artwork: artwork.clone(),
        }],
        None => placeholder(icon, slot.initial, palette, metrics),
    };
    if let Some(label) = count_label(slot.unread) {
        shapes.extend(unread_badge(icon, label, palette, metrics));
    }
    let [mark, second_mark] = marks_under(slot.item, area, palette);
    Tile {
        id: slot.item.app.as_str().to_owned(),
        area,
        icon,
        shapes,
        active: slot.item.active,
        mark,
        second_mark,
        lane: if slot.item.pinned {
            Lane::Pinned
        } else {
            Lane::Open
        },
    }
}

fn unread_badge(
    icon: Area,
    label: String,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> [Shape; 3] {
    let label_style = style(BADGE_TEXT_SIZE, Weight::Semibold, palette.on_accent);
    let text = metrics.measure(&label, label_style);
    let width = (text.width + BADGE_PADDING * 2.0).clamp(BADGE_HEIGHT, icon.width);
    let ring = Area::new(
        icon.left + icon.width - width,
        icon.top,
        width,
        BADGE_HEIGHT,
    );
    let badge = Area::new(
        ring.left + BADGE_RING,
        ring.top + BADGE_RING,
        ring.width - BADGE_RING * 2.0,
        ring.height - BADGE_RING * 2.0,
    );
    let rounded = |area: Area, fill| Shape::Box {
        area,
        radius: area.height / 2.0,
        fill,
    };
    [
        rounded(ring, Color::black(BADGE_RING_ALPHA)),
        rounded(badge, palette.mint),
        Shape::Text {
            origin: Point {
                x: ring.left + (ring.width - text.width) / 2.0,
                y: ring.top + (ring.height - text.height) / 2.0,
            },
            text: label,
            style: label_style,
            max_width: None,
        },
    ]
}

fn marks_under(item: &DockItem, slot: Area, palette: &Palette) -> [Option<Mark>; 2] {
    let Some((width, fill)) = indicator(item, palette) else {
        return [None, None];
    };
    let several = item.windows.len() > 1;
    let total = if several {
        width + SECOND_MARK_GAP + SECOND_MARK_WIDTH
    } else {
        width
    };
    let left = slot.left + (slot.width - total) / 2.0;
    let mark = |left, width| Mark {
        area: Area::new(
            left,
            PILL_HEIGHT - INDICATOR_BOTTOM - INDICATOR_HEIGHT,
            width,
            INDICATOR_HEIGHT,
        ),
        fill,
    };
    let second = several.then(|| mark(left + width + SECOND_MARK_GAP, SECOND_MARK_WIDTH));
    [Some(mark(left, width)), second]
}

fn indicator(item: &DockItem, palette: &Palette) -> Option<(f32, Color)> {
    if item.flashing {
        Some((ACTIVE_WIDTH, palette.amber))
    } else if item.active {
        Some((ACTIVE_WIDTH, palette.mint))
    } else if item.running() {
        Some((RUNNING_WIDTH, palette.ink(RUNNING_ALPHA)))
    } else {
        None
    }
}

fn placeholder(
    icon: Area,
    initial: char,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> Vec<Shape> {
    let text = initial.to_uppercase().collect::<String>();
    let text_style = style(13.0, Weight::Semibold, palette.text());
    let size = metrics.measure(&text, text_style);
    vec![
        Shape::Box {
            area: icon,
            radius: ICON_RADIUS,
            fill: palette.track(),
        },
        Shape::Text {
            origin: Point {
                x: icon.left + (icon.width - size.width) / 2.0,
                y: icon.top + (icon.height - size.height) / 2.0,
            },
            text,
            style: text_style,
            max_width: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use refined_windows_core::dock::AppId;

    use super::*;
    use crate::close_button::{CLOSE_FILL_ALPHA, CLOSE_HOVER_FILL};
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::theme::{AMBER, MINT};

    const WIDE: u32 = 2_250;

    fn item(app: &str, windows: &[u64], active: bool, flashing: bool) -> DockItem {
        DockItem {
            app: AppId::new(app),
            pinned: windows.is_empty(),
            windows: windows.iter().copied().map(WindowId).collect(),
            active,
            flashing,
        }
    }

    fn marks(scene: &Scene) -> Vec<Option<(f32, Color)>> {
        scene
            .tiles
            .iter()
            .map(|tile| tile.mark.map(|mark| (mark.area.width, mark.fill)))
            .collect()
    }

    #[test]
    fn the_menu_offers_what_fits_the_app() {
        let actions = |item: &DockItem| -> Vec<Action> {
            menu_scene(item, &Palette::dark(), SPANISH)
                .hits
                .iter()
                .map(|hit| hit.action.clone())
                .collect()
        };
        let editor = AppId::new("editor");
        let pinned_idle = item("editor", &[], false, false);
        assert_eq!(
            actions(&pinned_idle),
            vec![
                Action::Dock(DockCommand::Launch(editor.clone())),
                Action::Dock(DockCommand::Unpin(editor.clone())),
            ]
        );
        let mut running = item("editor", &[1, 2], false, false);
        running.pinned = false;
        assert_eq!(
            actions(&running),
            vec![
                Action::Dock(DockCommand::Launch(editor.clone())),
                Action::Dock(DockCommand::Pin(editor.clone())),
                Action::Dock(DockCommand::CloseWindows(editor)),
            ]
        );
    }

    #[test]
    fn points_map_to_the_slot_under_them() {
        let row = SlotRow::fitting(2, WIDE);
        assert_eq!(row.at(3.0), None);
        assert_eq!(row.at(PADDING_X + 1.0), Some(0));
        assert_eq!(row.at(PADDING_X + SLOT_WIDTH * 2.5), Some(2));
        assert_eq!(row.at(PADDING_X + SLOT_WIDTH * 3.0), None);
        assert_eq!(row.area(1).left, PADDING_X + SLOT_WIDTH);
    }

    #[test]
    fn slots_shrink_before_the_dock_leaves_its_usual_place() {
        let roomy = SlotRow::fitting(15, WIDE);
        assert_eq!((roomy.apps(), roomy.width), (15, SLOT_WIDTH));
        let tight = SlotRow::fitting(19, WIDE);
        assert_eq!(tight.apps(), 19);
        assert!(tight.width < SLOT_WIDTH && tight.width >= MIN_SLOT_WIDTH);
        assert!(tight.total_width() <= to_dips(COMFORTABLE_WIDTH));
    }

    #[test]
    fn a_crowded_dock_grows_with_the_smallest_slots() {
        let crowded = SlotRow::fitting(40, WIDE);
        assert_eq!((crowded.apps(), crowded.width), (40, MIN_SLOT_WIDTH));
        assert!(crowded.total_width() > to_dips(COMFORTABLE_WIDTH));
    }

    #[test]
    fn the_dock_never_takes_more_than_its_room() {
        for available in [0, 40, 300, 719, 720, 970, 2_250] {
            for apps in 0..120 {
                let row = SlotRow::fitting(apps, available);
                assert!(row.apps() <= apps);
                if available >= 44 {
                    assert!(
                        row.total_width() <= to_dips(available),
                        "{apps} apps in {available}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_slot_is_found_under_its_own_center() {
        for apps in [0, 7, 19, 33, 60] {
            let row = SlotRow::fitting(apps, WIDE);
            for index in 0..=row.apps() {
                let area = row.area(index);
                assert_eq!(row.at(area.left + area.width / 2.0), Some(index));
            }
        }
    }

    fn open_window(id: u64, proportion: f32) -> PreviewWindow {
        PreviewWindow {
            id: WindowId(id),
            title: "Documento".to_owned(),
            proportion,
        }
    }

    fn preview_of(windows: &[PreviewWindow], left_out: usize) -> (Scene, Vec<Thumbnail>) {
        preview_scene(
            windows,
            left_out,
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        )
        .expect("a preview")
    }

    fn two_window_preview() -> (Scene, Vec<Thumbnail>) {
        preview_of(&[open_window(7, 1.5), open_window(9, 1.5)], 0)
    }

    fn card_of(thumbnail: &Thumbnail) -> Area {
        let picture = thumbnail.area;
        let above = TAG_HEIGHT + TAG_TO_PICTURE;
        Area::new(
            picture.left,
            picture.top - above,
            picture.width,
            CARD_HEIGHT,
        )
    }

    fn center_of(area: Area) -> Point {
        Point {
            x: area.left + area.width / 2.0,
            y: area.top + area.height / 2.0,
        }
    }

    #[test]
    fn each_picture_has_the_shape_of_its_window_within_limits() {
        let shapes = [1.5, 0.75, 0.2, 21.0 / 9.0];
        let windows: Vec<PreviewWindow> = (1..)
            .zip(shapes)
            .map(|(id, shape)| open_window(id, shape))
            .collect();
        let widths: Vec<f32> = preview_of(&windows, 0)
            .1
            .iter()
            .map(|thumbnail| thumbnail.area.width)
            .collect();
        let expected = [198.0, 99.0, NARROWEST_PICTURE, WIDEST_PICTURE];
        for (width, expected) in widths.iter().zip(expected) {
            assert!((width - expected).abs() < 0.01);
        }
    }

    #[test]
    fn many_windows_fill_several_rows_and_a_short_row_is_centered() {
        let windows: Vec<PreviewWindow> = (0..8).map(|id| open_window(id, 1.5)).collect();
        let (scene, thumbnails) = preview_of(&windows, 0);
        let (first, last) = (thumbnails[0].area, thumbnails[7].area);
        assert!((last.top - first.top - CARD_HEIGHT - ROW_GAP).abs() < 0.01);
        assert!((scene.size.height - last.top - last.height - PREVIEW_PADDING).abs() < 0.01);
        assert!((first.left - PREVIEW_PADDING).abs() < 0.01);
        let left_margin = thumbnails[6].area.left;
        let right_margin = scene.size.width - last.left - last.width;
        assert!((left_margin - right_margin).abs() <= 1.0);
    }

    #[test]
    fn previews_place_one_card_per_window_and_activate_it() {
        let (scene, thumbnails) = two_window_preview();
        assert_eq!(thumbnails.len(), 2);
        let (first, second) = (thumbnails[0].area, thumbnails[1].area);
        assert!((second.left - first.left - first.width - CARD_GAP).abs() < 0.01);
        let action_at = |point: Point| scene.hit(point).map(|hit| hit.action.clone());
        assert_eq!(
            action_at(center_of(second)),
            Some(Action::Dock(DockCommand::Activate(WindowId(9))))
        );
        let between = Point {
            x: second.left - CARD_GAP / 2.0,
            y: center_of(second).y,
        };
        assert_eq!(action_at(between), None);
        assert!(preview_scene(&[], 0, &Palette::dark(), &FixedWidthText, SPANISH).is_none());
    }

    #[test]
    fn windows_without_a_card_are_counted_under_the_cards() {
        let below = |left_out| {
            let (scene, thumbnails) = preview_of(&[open_window(7, 1.5)], left_out);
            let picture = thumbnails[0].area;
            scene.shapes.iter().find_map(|shape| match shape {
                Shape::Text { origin, text, .. } if origin.y > picture.top + picture.height => {
                    assert!(origin.y < scene.size.height - TAG_HEIGHT / 2.0);
                    Some(text.clone())
                }
                _ => None,
            })
        };
        assert_eq!(below(0), None);
        assert_eq!(below(1).as_deref(), Some("1 ventana más"));
        assert_eq!(below(3).as_deref(), Some("3 ventanas más"));
    }

    #[test]
    fn an_app_without_windows_shows_only_its_name() {
        let scene = name_scene("Calculadora", &Palette::dark(), &FixedWidthText);
        let texts: Vec<&str> = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Calculadora"]);
        assert!(scene.hits.is_empty() && scene.hover_layers.is_empty());
        assert!((scene.size.height - TAG_HEIGHT - PREVIEW_PADDING * 2.0).abs() < 0.01);
        let endless = name_scene(&"n".repeat(400), &Palette::dark(), &FixedWidthText);
        assert!(endless.size.width <= LONGEST_NAME + (NAME_PADDING + PREVIEW_PADDING) * 2.0);
    }

    #[test]
    fn the_close_button_closes_its_window_and_the_rest_of_the_card_activates_it() {
        let (scene, thumbnails) = two_window_preview();
        let action_at = |point: Point| scene.hit(point).map(|hit| hit.action.clone());
        for (thumbnail, id) in thumbnails.iter().zip([7, 9]) {
            let button = close_button_area(card_of(thumbnail));
            assert_eq!(
                action_at(center_of(button)),
                Some(Action::Dock(DockCommand::CloseWindow(WindowId(id))))
            );
            let beside = Point {
                x: button.left - 4.0,
                y: center_of(button).y,
            };
            let activates = Action::Dock(DockCommand::Activate(WindowId(id)));
            assert_eq!(action_at(beside), Some(activates.clone()));
            let card = scene.outermost_hit(center_of(button));
            assert_eq!(card.map(|hit| hit.action.clone()), Some(activates));
        }
    }

    #[test]
    fn the_close_button_sits_in_the_title_of_its_card_also_when_it_is_narrow() {
        let (_, thumbnails) = preview_of(&[open_window(1, 0.1), open_window(2, 3.0)], 0);
        for thumbnail in &thumbnails {
            let card = card_of(thumbnail);
            let button = close_button_area(card);
            assert!(button.left > card.left && button.top > card.top);
            assert!(button.left + button.width < card.left + card.width);
            assert!(button.top + button.height < card.top + TAG_HEIGHT);
        }
    }

    #[test]
    fn a_hovered_card_lights_its_title_and_offers_to_close() {
        let (scene, thumbnails) = two_window_preview();
        let resting = scene.hover_layers_at(center_of(thumbnails[1].area));
        assert_eq!(resting.len(), 2);
        let fills = |layer: usize| -> Vec<Color> {
            scene.hover_layers[layer]
                .shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Circle { fill, .. } | Shape::Box { fill, .. } => Some(*fill),
                    _ => None,
                })
                .collect()
        };
        assert!(fills(resting[0]).contains(&Palette::dark().tag.hovered));
        assert_eq!(
            fills(resting[1]),
            vec![Palette::dark().ink(CLOSE_FILL_ALPHA)]
        );
        let button = close_button_area(card_of(&thumbnails[1]));
        let under_pointer = scene.hover_layers_at(center_of(button));
        assert_eq!(under_pointer[..2], resting[..]);
        assert_eq!(fills(under_pointer[2]), vec![CLOSE_HOVER_FILL]);
        assert_ne!(
            scene.hover_layers_at(center_of(thumbnails[0].area)),
            resting
        );
    }

    #[test]
    fn a_hovered_title_leaves_room_for_the_close_button() {
        let (scene, thumbnails) = two_window_preview();
        let button = close_button_area(card_of(&thumbnails[0]));
        let room = scene.hover_layers[0]
            .shapes
            .iter()
            .find_map(|shape| match shape {
                Shape::Text {
                    origin, max_width, ..
                } => Some(origin.x + (*max_width)?),
                _ => None,
            });
        assert!(room.is_some_and(|end| end < button.left));
    }

    #[test]
    fn an_empty_dock_still_offers_start() {
        let scene = dock_scene(
            SlotRow::fitting(0, WIDE),
            &[],
            None,
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!((scene.size.width - (PADDING_X * 2.0 + SLOT_WIDTH)).abs() < 0.01);
        assert_eq!(scene.hits.len(), 1);
        assert_eq!(scene.hits[0].action, Action::Dock(DockCommand::OpenStart));
    }

    #[test]
    fn each_app_gets_a_slot_and_a_click() {
        let pinned = item("editor", &[], false, false);
        let running = item("browser", &[7], false, false);
        let slots = [
            DockSlot {
                item: &pinned,
                icon: None,
                initial: 'e',
                name: "Editor".to_owned(),
                unread: 0,
            },
            DockSlot {
                item: &running,
                icon: None,
                initial: 'b',
                name: "Editor".to_owned(),
                unread: 0,
            },
        ];
        let scene = dock_scene(
            SlotRow::fitting(slots.len(), WIDE),
            &slots,
            None,
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!((scene.size.width - (PADDING_X * 2.0 + SLOT_WIDTH * 3.0)).abs() < 0.01);
        let actions: Vec<&Action> = scene.hits.iter().map(|hit| &hit.action).collect();
        assert_eq!(
            actions,
            vec![
                &Action::Dock(DockCommand::OpenStart),
                &Action::Dock(DockCommand::Launch(AppId::new("editor"))),
                &Action::Dock(DockCommand::Activate(WindowId(7))),
            ]
        );
    }

    #[test]
    fn start_is_fixed_and_apps_move_among_their_own_kind() {
        let pinned = item("editor", &[], false, false);
        let open = item("browser", &[7], false, false);
        let slots = [&pinned, &open].map(|item| DockSlot {
            item,
            icon: None,
            initial: 'x',
            name: "Editor".to_owned(),
            unread: 0,
        });
        let scene = dock_scene(
            SlotRow::fitting(slots.len(), WIDE),
            &slots,
            None,
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let lanes: Vec<Lane> = scene.tiles.iter().map(|tile| tile.lane).collect();
        assert_eq!(lanes, [Lane::Fixed, Lane::Pinned, Lane::Open]);
    }

    #[test]
    fn several_windows_add_one_mark_and_keep_both_in_the_middle() {
        let slot = Area::new(50.0, 0.0, 44.0, PILL_HEIGHT);
        let palette = Palette::dark();
        let marks = |windows: &[u64], active| {
            marks_under(&item("browser", windows, active, false), slot, &palette)
        };
        assert_eq!(marks(&[], false), [None, None]);
        assert_eq!(marks(&[1], false)[1], None);
        assert_eq!(marks(&[1, 2], false), marks(&[1, 2, 3, 4], false));
        for active in [false, true] {
            let [Some(first), Some(second)] = marks(&[1, 2], active) else {
                panic!("two marks");
            };
            assert_eq!(first.fill, second.fill);
            let before = first.area.left - slot.left;
            let after = slot.left + slot.width - second.area.left - second.area.width;
            assert!((before - after).abs() < 0.01);
            assert!(second.area.left > first.area.left + first.area.width);
        }
    }

    #[test]
    fn indicators_show_running_active_and_flashing_apps() {
        let idle = item("editor", &[], false, false);
        let running = item("browser", &[1], false, false);
        let active = item("terminal", &[2], true, false);
        let flashing = item("chat", &[3], false, true);
        let slots: Vec<DockSlot<'_>> = [&idle, &running, &active, &flashing]
            .into_iter()
            .map(|item| DockSlot {
                item,
                icon: None,
                initial: 'x',
                name: "Editor".to_owned(),
                unread: 0,
            })
            .collect();
        let scene = dock_scene(
            SlotRow::fitting(slots.len(), WIDE),
            &slots,
            Some(WindowId(2)),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(
            marks(&scene),
            vec![
                None,
                None,
                Some((RUNNING_WIDTH, Palette::dark().ink(RUNNING_ALPHA))),
                Some((ACTIVE_WIDTH, MINT)),
                Some((ACTIVE_WIDTH, AMBER))
            ]
        );
        let active: Vec<&str> = scene
            .tiles
            .iter()
            .filter(|tile| tile.active)
            .map(|tile| tile.id.as_str())
            .collect();
        assert_eq!(active, vec!["terminal"]);
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_band_menu_offers_the_clipboard_task_manager_and_both_settings() {
        let scene = band_menu_scene(&Palette::dark(), &FixedWidthText, SPANISH);
        assert_eq!(
            texts(&scene),
            vec![
                "Historial del portapapeles",
                "Administrador de tareas",
                "Configuración de la barra de tareas",
                "Ajustes de Refined Windows",
            ]
        );
        let actions: Vec<Action> = scene.hits.iter().map(|hit| hit.action.clone()).collect();
        assert_eq!(
            actions,
            vec![
                Action::ShowClipboard,
                Action::Dock(DockCommand::OpenTaskManager),
                Action::Dock(DockCommand::OpenTaskbarSettings),
                Action::OpenSettings,
            ]
        );
    }

    #[test]
    fn the_band_menu_grows_to_fit_its_longest_label() {
        let scene = band_menu_scene(&Palette::dark(), &FixedWidthText, SPANISH);
        let longest = FixedWidthText
            .measure(
                "Configuración de la barra de tareas",
                menu_label(&Palette::dark()),
            )
            .width;
        assert!(scene.size.width >= longest + MENU_PADDING_X * 2.0);
        assert!(scene.size.width >= MENU_WIDTH);
    }

    #[test]
    fn band_menu_rows_keep_the_same_margin_on_every_side() {
        let scene = band_menu_scene(&Palette::dark(), &FixedWidthText, SPANISH);
        let first = scene.hits.first().expect("rows").area;
        let last = scene.hits.last().expect("rows").area;
        let margins = [
            first.left,
            first.top,
            scene.size.width - first.left - first.width,
            scene.size.height - last.top - last.height,
        ];
        assert!(
            margins
                .iter()
                .all(|margin| (margin - MENU_ROW_INSET).abs() < 0.01)
        );
    }

    #[test]
    fn band_menu_rows_stack_without_overlapping() {
        let scene = band_menu_scene(&Palette::dark(), &FixedWidthText, SPANISH);
        for pair in scene.hits.windows(2) {
            assert!(pair[0].area.top + pair[0].area.height <= pair[1].area.top + f32::EPSILON);
        }
        let last = scene.hits.last().map(|hit| hit.area);
        assert!(last.is_some_and(|area| area.top + area.height <= scene.size.height));
    }
}
