use refined_windows_core::dock::{DockCommand, DockItem, Thumbnail, WindowId, on_click};
use refined_windows_core::layout::BandSpacing;
use refined_windows_core::media::Artwork;
use refined_windows_core::notifications::count_label;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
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
const RUNNING_WIDTH: f32 = 6.0;
const ACTIVE_WIDTH: f32 = 18.0;
const START_TILE_ID: &str = "start";
const RUNNING_ALPHA: u8 = 150;
const CARD_WIDTH: f32 = 208.0;
const THUMBNAIL_HEIGHT: f32 = 117.0;
const TITLE_HEIGHT: f32 = 24.0;
const PREVIEW_PADDING: f32 = 12.0;
const CARD_GAP: f32 = 12.0;
const LEFT_OUT_HEIGHT: f32 = 24.0;
const CARD_HIGHLIGHT_MARGIN: f32 = 6.0;
const CLOSE_DIAMETER: f32 = 20.0;
const CLOSE_RAISE: f32 = 2.0;
const CLOSE_TITLE_GAP: f32 = 6.0;
const PREVIEWS_PER_ROW: usize = 6;
pub(crate) const MAX_PREVIEWS: usize = PREVIEWS_PER_ROW * 3;
const PREVIEW_ROW: f32 = TITLE_HEIGHT + THUMBNAIL_HEIGHT;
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
}

pub(crate) fn preview_scene(
    windows: &[PreviewWindow],
    left_out: usize,
    palette: &Palette,
    locale: Locale,
) -> Option<(Scene, Vec<Thumbnail>)> {
    if windows.is_empty() {
        return None;
    }
    let columns = slots_to_f32(windows.len().min(PREVIEWS_PER_ROW));
    let rows = slots_to_f32(windows.len().div_ceil(PREVIEWS_PER_ROW));
    let mut scene = Scene::new(Size {
        width: PREVIEW_PADDING * 2.0 + CARD_WIDTH * columns + CARD_GAP * (columns - 1.0),
        height: PREVIEW_PADDING * 2.0 + PREVIEW_ROW * rows + CARD_GAP * (rows - 1.0),
    });
    add_left_out(&mut scene, left_out, palette, locale);
    let mut thumbnails = Vec::with_capacity(windows.len());
    for (index, window) in windows.iter().enumerate() {
        let left =
            PREVIEW_PADDING + (CARD_WIDTH + CARD_GAP) * slots_to_f32(index % PREVIEWS_PER_ROW);
        let top =
            PREVIEW_PADDING + (PREVIEW_ROW + CARD_GAP) * slots_to_f32(index / PREVIEWS_PER_ROW);
        scene.shapes.push(Shape::Text {
            origin: Point {
                x: left + 2.0,
                y: top,
            },
            text: window.title.clone(),
            style: style(12.0, Weight::Regular, palette.text()),
            max_width: Some(CARD_WIDTH - CLOSE_DIAMETER - CLOSE_TITLE_GAP - 2.0),
        });
        let card = Area::new(
            left - CARD_HIGHLIGHT_MARGIN,
            top - CARD_HIGHLIGHT_MARGIN,
            CARD_WIDTH + CARD_HIGHLIGHT_MARGIN * 2.0,
            PREVIEW_ROW + CARD_HIGHLIGHT_MARGIN * 2.0,
        );
        add_close_button(
            &mut scene,
            card,
            close_button_area(left, top),
            window.id,
            palette,
            locale,
        );
        let area = Area::new(left, top + TITLE_HEIGHT, CARD_WIDTH, THUMBNAIL_HEIGHT);
        thumbnails.push(Thumbnail {
            window: window.id,
            area,
        });
        scene.hits.push(HitArea {
            area: card,
            action: Action::Dock(DockCommand::Activate(window.id)),
        });
    }
    Some((scene, thumbnails))
}

fn add_left_out(scene: &mut Scene, count: usize, palette: &Palette, locale: Locale) {
    let text = match count {
        0 => return,
        1 => locale.pick("1 ventana más", "1 more window").to_owned(),
        count => format!("{count} {}", locale.pick("ventanas más", "more windows")),
    };
    scene.shapes.push(Shape::Text {
        origin: Point {
            x: PREVIEW_PADDING + 2.0,
            y: scene.size.height,
        },
        text,
        style: style(12.0, Weight::Regular, palette.secondary()),
        max_width: Some(CARD_WIDTH),
    });
    scene.size.height += LEFT_OUT_HEIGHT;
}

fn close_button_area(card_left: f32, card_top: f32) -> Area {
    Area::new(
        card_left + CARD_WIDTH - CLOSE_DIAMETER,
        card_top - CLOSE_RAISE,
        CLOSE_DIAMETER,
        CLOSE_DIAMETER,
    )
}

fn add_close_button(
    scene: &mut Scene,
    card: Area,
    button: Area,
    window: WindowId,
    palette: &Palette,
    locale: Locale,
) {
    close_button::add(
        scene,
        card,
        button,
        Action::Dock(DockCommand::CloseWindow(window)),
        palette,
        locale,
    );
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
    let mark = indicator(slot.item, palette).map(|(width, fill)| Mark {
        area: Area::new(
            area.left + (area.width - width) / 2.0,
            PILL_HEIGHT - INDICATOR_BOTTOM - INDICATOR_HEIGHT,
            width,
            INDICATOR_HEIGHT,
        ),
        fill,
    });
    Tile {
        id: slot.item.app.as_str().to_owned(),
        area,
        icon,
        shapes,
        active: slot.item.active,
        mark,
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

    #[test]
    fn many_windows_fill_several_rows() {
        let windows: Vec<PreviewWindow> = (0..8)
            .map(|id| PreviewWindow {
                id: WindowId(id),
                title: "Notes".to_owned(),
            })
            .collect();
        let (scene, thumbnails) =
            preview_scene(&windows, 0, &Palette::dark(), SPANISH).expect("a preview");
        let (first, last) = (thumbnails[0].area, thumbnails[7].area);
        assert!((thumbnails[1].area.left - last.left).abs() < 0.01);
        assert!((last.top - first.top - PREVIEW_ROW - CARD_GAP).abs() < 0.01);
        assert!((scene.size.height - last.top - last.height - PREVIEW_PADDING).abs() < 0.01);
        assert!(scene.size.width > thumbnails[5].area.left + CARD_WIDTH);
    }

    #[test]
    fn previews_place_one_card_per_window_and_activate_it() {
        let windows = [
            PreviewWindow {
                id: WindowId(7),
                title: "Documento".to_owned(),
            },
            PreviewWindow {
                id: WindowId(9),
                title: "Otro".to_owned(),
            },
        ];
        let (scene, thumbnails) =
            preview_scene(&windows, 0, &Palette::dark(), SPANISH).expect("two windows");
        assert_eq!(
            scene.size.width,
            PREVIEW_PADDING * 2.0 + CARD_WIDTH * 2.0 + CARD_GAP
        );
        assert_eq!(thumbnails.len(), 2);
        assert_eq!(
            thumbnails[1].area.left,
            PREVIEW_PADDING + CARD_WIDTH + CARD_GAP
        );
        let hit = scene
            .hit(Point {
                x: thumbnails[1].area.left + 5.0,
                y: thumbnails[1].area.top + 5.0,
            })
            .expect("a card");
        assert_eq!(hit.action, Action::Dock(DockCommand::Activate(WindowId(9))));
        assert!(preview_scene(&[], 0, &Palette::dark(), SPANISH).is_none());
    }

    fn two_window_preview() -> (Scene, Vec<Thumbnail>) {
        let windows = [
            PreviewWindow {
                id: WindowId(7),
                title: "Documento".to_owned(),
            },
            PreviewWindow {
                id: WindowId(9),
                title: "Otro".to_owned(),
            },
        ];
        preview_scene(&windows, 0, &Palette::dark(), SPANISH).expect("two windows")
    }

    #[test]
    fn windows_without_a_card_are_counted_under_the_cards() {
        let window = [PreviewWindow {
            id: WindowId(7),
            title: "Documento".to_owned(),
        }];
        let scene = |left_out| {
            preview_scene(&window, left_out, &Palette::dark(), SPANISH)
                .expect("a window")
                .0
        };
        let last_line = |scene: &Scene| {
            scene.shapes.iter().find_map(|shape| match shape {
                Shape::Text { origin, text, .. } if origin.y > THUMBNAIL_HEIGHT => {
                    Some(text.clone())
                }
                _ => None,
            })
        };
        assert_eq!(last_line(&scene(0)), None);
        assert_eq!(last_line(&scene(1)).as_deref(), Some("1 ventana más"));
        assert_eq!(last_line(&scene(3)).as_deref(), Some("3 ventanas más"));
        assert!(scene(1).size.height > scene(0).size.height);
    }

    fn center_of(area: Area) -> Point {
        Point {
            x: area.left + area.width / 2.0,
            y: area.top + area.height / 2.0,
        }
    }

    #[test]
    fn the_close_button_closes_its_window_and_the_rest_of_the_card_activates_it() {
        let (scene, thumbnails) = two_window_preview();
        let button = close_button_area(thumbnails[1].area.left, PREVIEW_PADDING);
        let action_at = |point: Point| scene.hit(point).map(|hit| hit.action.clone());
        assert_eq!(
            action_at(center_of(button)),
            Some(Action::Dock(DockCommand::CloseWindow(WindowId(9))))
        );
        assert_eq!(
            action_at(Point {
                x: button.left - 4.0,
                y: center_of(button).y,
            }),
            Some(Action::Dock(DockCommand::Activate(WindowId(9))))
        );
        assert_eq!(
            action_at(center_of(close_button_area(
                thumbnails[0].area.left,
                PREVIEW_PADDING
            ))),
            Some(Action::Dock(DockCommand::CloseWindow(WindowId(7))))
        );
        assert_eq!(
            scene
                .outermost_hit(center_of(button))
                .map(|hit| hit.action.clone()),
            Some(Action::Dock(DockCommand::Activate(WindowId(9))))
        );
    }

    #[test]
    fn the_close_button_sits_in_the_title_row_inside_its_card() {
        let (scene, thumbnails) = two_window_preview();
        for thumbnail in &thumbnails {
            let button = close_button_area(thumbnail.area.left, PREVIEW_PADDING);
            assert!(button.top + button.height <= thumbnail.area.top);
            assert!(
                (button.left + button.width - (thumbnail.area.left + thumbnail.area.width)).abs()
                    < 0.01
            );
            let card = scene.outermost_hit(center_of(button)).expect("a card").area;
            assert!(card.contains(Point {
                x: button.left,
                y: button.top,
            }));
            assert!(card.contains(Point {
                x: button.left + button.width - 0.1,
                y: button.top + button.height - 0.1,
            }));
        }
    }

    #[test]
    fn the_close_button_shows_while_its_card_is_hovered_and_turns_red_under_the_pointer() {
        let (scene, thumbnails) = two_window_preview();
        let button = close_button_area(thumbnails[1].area.left, PREVIEW_PADDING);
        let resting = scene.hover_layers_at(center_of(thumbnails[1].area));
        assert_eq!(resting.len(), 1);
        let under_pointer = scene.hover_layers_at(center_of(button));
        assert_eq!(under_pointer.len(), 2);
        assert_eq!(under_pointer[0], resting[0]);
        let fills = |layer: usize| -> Vec<Color> {
            scene.hover_layers[layer]
                .shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Circle { fill, .. } => Some(*fill),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            fills(resting[0]),
            vec![Palette::dark().ink(CLOSE_FILL_ALPHA)]
        );
        assert_eq!(fills(under_pointer[1]), vec![CLOSE_HOVER_FILL]);
        assert_eq!(
            scene.hover_layers_at(Point {
                x: center_of(thumbnails[0].area).x,
                y: 1.0,
            }),
            Vec::<usize>::new()
        );
        assert_ne!(
            scene.hover_layers_at(center_of(thumbnails[0].area)),
            resting
        );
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
