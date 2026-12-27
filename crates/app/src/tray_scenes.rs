use refined_windows_core::scene::{Action, Area, HitArea, Scene, Shape, TextMetrics, Weight};
use refined_windows_core::tray::{TrayCommand, TrayGesture};

use crate::language::Locale;
use crate::panel_scenes::Column;
use crate::theme::{Palette, style};
use crate::tray_items::TrayItem;

const PANEL_WIDTH: f32 = 280.0;
const PADDING_X: f32 = 20.0;
const PADDING_TOP: f32 = 18.0;
const PADDING_BOTTOM: f32 = 14.0;
const ROW_HEIGHT: f32 = 34.0;
const ROW_INSET: f32 = 8.0;
const ICON_SIZE: f32 = 16.0;
const ICON_GAP: f32 = 12.0;

pub(crate) fn tray_panel(
    items: &[TrayItem],
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, PANEL_WIDTH, PADDING_X, PADDING_TOP);
    column.line(
        locale.pick("Iconos de la bandeja", "Tray icons"),
        style(15.0, Weight::Semibold, palette.text()),
    );
    column.gap(8.0);
    let (promoted, hidden): (Vec<&TrayItem>, Vec<&TrayItem>) =
        items.iter().partition(|item| item.promoted);
    for item in promoted.into_iter().chain(hidden) {
        draw_row(&mut column, item);
    }
    column.gap(6.0);
    column.line(
        locale.pick(
            "Clic derecho para abrir su menú",
            "Right click to open its menu",
        ),
        style(11.0, Weight::Regular, palette.secondary()),
    );
    column.into_scene(PANEL_WIDTH, PADDING_BOTTOM)
}

fn draw_row(column: &mut Column<'_>, item: &TrayItem) {
    let name_style = style(13.0, Weight::Regular, column.palette.label());
    let top = column.y;
    if let Some(artwork) = &item.image {
        column.shapes.push(Shape::Image {
            area: Area::new(
                column.left,
                top + (ROW_HEIGHT - ICON_SIZE) / 2.0,
                ICON_SIZE,
                ICON_SIZE,
            ),
            radius: 0.0,
            artwork: artwork.clone(),
        });
    }
    let left = column.left + ICON_SIZE + ICON_GAP;
    column.gap((ROW_HEIGHT - column.measure(&item.name, name_style).height) / 2.0);
    column.text_at(&item.name, name_style, left, Some(column.right - left));
    column.hits.push(HitArea {
        area: Area::new(
            column.left - ROW_INSET,
            top,
            column.width() + ROW_INSET * 2.0,
            ROW_HEIGHT,
        ),
        action: Action::Tray(TrayCommand {
            icon: item.key.0.clone(),
            gesture: TrayGesture::Press,
        }),
    });
    column.y = top + ROW_HEIGHT;
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::tray_registry::TrayKey;

    fn item(name: &str, promoted: bool) -> TrayItem {
        TrayItem {
            key: TrayKey(name.to_lowercase()),
            program: name.to_owned(),
            name: name.to_owned(),
            image: None,
            executable: PathBuf::new(),
            promoted,
        }
    }

    #[test]
    fn every_icon_has_a_row_and_the_promoted_ones_come_first() {
        let scene = tray_panel(
            &[item("Chat", false), item("Copias", true)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let icons: Vec<&str> = scene
            .hits
            .iter()
            .filter_map(|hit| match &hit.action {
                Action::Tray(command) => Some(command.icon.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(icons, ["copias", "chat"]);
    }

    #[test]
    fn a_right_click_on_a_row_opens_the_menu_of_the_icon() {
        let scene = tray_panel(
            &[item("Chat", false)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(
            scene.hits[0].action.on_right_click(),
            Some(Action::Tray(TrayCommand {
                icon: "chat".to_owned(),
                gesture: TrayGesture::ShowMenu,
            }))
        );
        assert_eq!(Action::OpenSettings.on_right_click(), None);
    }
}
