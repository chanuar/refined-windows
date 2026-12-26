use refined_windows_core::dock::{DockItem, WindowId, on_click};
use refined_windows_core::media::Artwork;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Scene, Shape, Size, TextMetrics, Weight,
};

use crate::pill_scenes::PILL_HEIGHT;
use crate::theme::{AMBER, MINT, TEXT, TRACK, style};

const SLOT_WIDTH: f32 = 44.0;
const ICON_SIZE: f32 = 26.0;
const ICON_RADIUS: f32 = 6.0;
const ICON_TOP: f32 = 4.0;
const PADDING_X: f32 = 6.0;
const INDICATOR_HEIGHT: f32 = 3.0;
const INDICATOR_BOTTOM: f32 = 2.0;
const RUNNING_WIDTH: f32 = 6.0;
const ACTIVE_WIDTH: f32 = 16.0;
const RUNNING_COLOR: Color = Color::white(150);

pub(crate) struct DockSlot<'a> {
    pub(crate) item: &'a DockItem,
    pub(crate) icon: Option<Artwork>,
    pub(crate) initial: char,
}

pub(crate) fn dock_scene(
    slots: &[DockSlot<'_>],
    foreground: Option<WindowId>,
    metrics: &dyn TextMetrics,
) -> Option<Scene> {
    if slots.is_empty() {
        return None;
    }
    let count = f32::from(u16::try_from(slots.len()).unwrap_or(u16::MAX));
    let mut scene = Scene::new(Size {
        width: PADDING_X * 2.0 + SLOT_WIDTH * count,
        height: PILL_HEIGHT,
    });
    let mut left = PADDING_X;
    for slot in slots {
        draw_slot(&mut scene, slot, left, metrics);
        scene.hits.push(HitArea {
            area: Area::new(left, 0.0, SLOT_WIDTH, PILL_HEIGHT),
            action: Action::Dock(on_click(slot.item, foreground)),
        });
        left += SLOT_WIDTH;
    }
    Some(scene)
}

fn draw_slot(scene: &mut Scene, slot: &DockSlot<'_>, left: f32, metrics: &dyn TextMetrics) {
    let icon = Area::new(
        left + (SLOT_WIDTH - ICON_SIZE) / 2.0,
        ICON_TOP,
        ICON_SIZE,
        ICON_SIZE,
    );
    if let Some(artwork) = &slot.icon {
        scene.shapes.push(Shape::Image {
            area: icon,
            radius: 0.0,
            artwork: artwork.clone(),
        });
    } else {
        placeholder(scene, icon, slot.initial, metrics);
    }
    let Some((width, color)) = indicator(slot.item) else {
        return;
    };
    scene.shapes.push(Shape::Box {
        area: Area::new(
            left + (SLOT_WIDTH - width) / 2.0,
            PILL_HEIGHT - INDICATOR_BOTTOM - INDICATOR_HEIGHT,
            width,
            INDICATOR_HEIGHT,
        ),
        radius: INDICATOR_HEIGHT / 2.0,
        fill: color,
    });
}

fn indicator(item: &DockItem) -> Option<(f32, Color)> {
    if item.flashing {
        Some((ACTIVE_WIDTH, AMBER))
    } else if item.active {
        Some((ACTIVE_WIDTH, MINT))
    } else if item.running() {
        Some((RUNNING_WIDTH, RUNNING_COLOR))
    } else {
        None
    }
}

fn placeholder(scene: &mut Scene, icon: Area, initial: char, metrics: &dyn TextMetrics) {
    scene.shapes.push(Shape::Box {
        area: icon,
        radius: ICON_RADIUS,
        fill: TRACK,
    });
    let text = initial.to_uppercase().collect::<String>();
    let text_style = style(13.0, Weight::Semibold, TEXT);
    let size = metrics.measure(&text, text_style);
    scene.shapes.push(Shape::Text {
        origin: Point {
            x: icon.left + (icon.width - size.width) / 2.0,
            y: icon.top + (icon.height - size.height) / 2.0,
        },
        text,
        style: text_style,
        max_width: None,
    });
}

#[cfg(test)]
mod tests {
    use refined_windows_core::dock::{AppId, DockCommand};

    use super::*;
    use crate::pill_scenes::tests::FixedWidthText;

    fn item(app: &str, windows: &[u64], active: bool, flashing: bool) -> DockItem {
        DockItem {
            app: AppId::new(app),
            pinned: windows.is_empty(),
            windows: windows.iter().copied().map(WindowId).collect(),
            active,
            flashing,
        }
    }

    fn boxes(scene: &Scene) -> Vec<(f32, Color)> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Box { area, fill, .. } if (area.height - INDICATOR_HEIGHT).abs() < 0.01 => {
                    Some((area.width, *fill))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_empty_dock_draws_nothing() {
        assert!(dock_scene(&[], None, &FixedWidthText).is_none());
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
            },
            DockSlot {
                item: &running,
                icon: None,
                initial: 'b',
            },
        ];
        let scene = dock_scene(&slots, None, &FixedWidthText).expect("scene");
        assert!((scene.size.width - (PADDING_X * 2.0 + SLOT_WIDTH * 2.0)).abs() < 0.01);
        let actions: Vec<&Action> = scene.hits.iter().map(|hit| &hit.action).collect();
        assert_eq!(
            actions,
            vec![
                &Action::Dock(DockCommand::Launch(AppId::new("editor"))),
                &Action::Dock(DockCommand::Activate(WindowId(7))),
            ]
        );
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
            })
            .collect();
        let scene = dock_scene(&slots, Some(WindowId(2)), &FixedWidthText).expect("scene");
        assert_eq!(
            boxes(&scene),
            vec![
                (RUNNING_WIDTH, RUNNING_COLOR),
                (ACTIVE_WIDTH, MINT),
                (ACTIVE_WIDTH, AMBER)
            ]
        );
    }
}
