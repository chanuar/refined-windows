use refined_windows_core::scene::{Action, Area, Color, HitArea, HoverLayer, Point, Scene, Shape};

use crate::language::Locale;
use crate::theme::Palette;

const CLOSE_ARM: f32 = 3.5;
const CLOSE_STROKE: f32 = 1.5;
pub(crate) const CLOSE_FILL_ALPHA: u8 = 56;
pub(crate) const CLOSE_HOVER_FILL: Color = Color::rgb(0xC4, 0x2B, 0x1C);

pub(crate) fn add(
    scene: &mut Scene,
    shown_over: Area,
    button: Area,
    action: Action,
    palette: &Palette,
    locale: Locale,
) {
    scene.label(button, locale.pick("Cerrar", "Close"));
    scene.hits.push(HitArea {
        area: button,
        action,
    });
    scene.hover_layers.push(HoverLayer {
        area: shown_over,
        shapes: close_glyph(button, palette.ink(CLOSE_FILL_ALPHA), palette.text()),
    });
    scene.hover_layers.push(HoverLayer {
        area: button,
        shapes: close_glyph(button, CLOSE_HOVER_FILL, Color::white(u8::MAX)),
    });
}

fn close_glyph(button: Area, fill: Color, cross: Color) -> Vec<Shape> {
    let center = Point {
        x: button.left + button.width / 2.0,
        y: button.top + button.height / 2.0,
    };
    let arm = |dx: f32, dy: f32| Shape::Line {
        from: Point {
            x: center.x - dx,
            y: center.y - dy,
        },
        to: Point {
            x: center.x + dx,
            y: center.y + dy,
        },
        stroke: CLOSE_STROKE,
        color: cross,
    };
    vec![
        Shape::Circle {
            center,
            radius: button.width / 2.0,
            fill,
        },
        arm(CLOSE_ARM, CLOSE_ARM),
        arm(CLOSE_ARM, -CLOSE_ARM),
    ]
}
