use refined_windows_core::scene::{
    Area, Color, Point, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
};

use crate::theme::{Palette, dimmed, style};

pub(crate) const PILL_HEIGHT: f32 = 36.0;
pub(crate) const MIDDLE: f32 = PILL_HEIGHT / 2.0;
const RING_RADIUS: f32 = 10.5;
const RING_STROKE: f32 = 3.0;
const RING_GAP: f32 = 7.0;
const GAUGE_GAP: f32 = 14.0;
const CLOCK_SIZE: f32 = 10.0;
const CELL: f32 = 3.0;
const CELL_GAP: f32 = 1.0;
const DAYS: usize = 7;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gauge {
    pub(crate) name: &'static str,
    pub(crate) value: String,
    pub(crate) fraction: Option<f32>,
    pub(crate) color: Color,
    pub(crate) stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActivityIcon {
    Commit,
    MergeRequest,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActivityPill {
    pub(crate) icon: ActivityIcon,
    pub(crate) weeks: Vec<[Option<u32>; DAYS]>,
    pub(crate) count: String,
    pub(crate) caption: String,
    pub(crate) dot: Option<Color>,
    pub(crate) dimmed: bool,
}

pub(crate) fn limits_pill(gauges: &[Gauge], palette: &Palette, metrics: &dyn TextMetrics) -> Scene {
    let mut shapes = Vec::new();
    let mut x = 12.0;
    for (index, gauge) in gauges.iter().enumerate() {
        if index > 0 {
            x += GAUGE_GAP;
        }
        x = draw_gauge(&mut shapes, gauge, x, palette, metrics);
    }
    scene(x + 16.0, shapes)
}

pub(crate) fn activity_pill(
    pill: &ActivityPill,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> Scene {
    let mut shapes = Vec::new();
    let left = 14.0;
    let icon_center = Point {
        x: left + 9.0,
        y: MIDDLE,
    };
    let icon_color = dimmed(palette.text(), pill.dimmed);
    match pill.icon {
        ActivityIcon::Commit => commit_icon(&mut shapes, icon_center, icon_color),
        ActivityIcon::MergeRequest => merge_request_icon(&mut shapes, icon_center, icon_color),
    }
    if let Some(dot) = pill.dot {
        shapes.push(Shape::Circle {
            center: Point {
                x: icon_center.x + 8.0,
                y: icon_center.y - 9.0,
            },
            radius: 3.5,
            fill: dot,
        });
    }
    let grid_left = left + 18.0 + 10.0;
    let grid_width = draw_grid(&mut shapes, &pill.weeks, grid_left, pill.dimmed, palette);
    let text_left = grid_left + grid_width + 10.0;
    let column = two_lines(
        &mut shapes,
        text_left,
        (
            &pill.count,
            style(13.0, Weight::Semibold, dimmed(palette.text(), pill.dimmed)),
        ),
        (
            &pill.caption,
            style(
                11.0,
                Weight::Regular,
                dimmed(palette.secondary(), pill.dimmed),
            ),
        ),
        metrics,
    );
    scene(text_left + column + 16.0, shapes)
}

fn draw_gauge(
    shapes: &mut Vec<Shape>,
    gauge: &Gauge,
    left: f32,
    palette: &Palette,
    metrics: &dyn TextMetrics,
) -> f32 {
    let center = Point {
        x: left + RING_RADIUS + RING_STROKE / 2.0,
        y: MIDDLE,
    };
    shapes.push(Shape::Ring {
        center,
        radius: RING_RADIUS,
        stroke: RING_STROKE,
        fraction: gauge.fraction.unwrap_or(0.0),
        color: dimmed(gauge.color, gauge.stale),
        track: palette.track(),
        dashed_track: gauge.fraction.is_none(),
    });
    let text_left = left + 2.0 * RING_RADIUS + RING_STROKE + RING_GAP;
    let name_style = style(
        11.0,
        Weight::Regular,
        dimmed(palette.secondary(), gauge.stale),
    );
    let value_style = style(13.0, Weight::Semibold, dimmed(palette.text(), gauge.stale));
    let name_size = metrics.measure(gauge.name, name_style);
    let column = two_lines(
        shapes,
        text_left,
        (gauge.name, name_style),
        (&gauge.value, value_style),
        metrics,
    );
    let mut right = text_left + column;
    if gauge.stale {
        let clock_left = text_left + name_size.width + 3.0;
        let value_height = metrics.measure(&gauge.value, value_style).height;
        let top = MIDDLE - f32::midpoint(name_size.height, value_height);
        clock_icon(
            shapes,
            Point {
                x: clock_left + CLOCK_SIZE / 2.0,
                y: top + name_size.height / 2.0,
            },
            palette.amber_text,
        );
        right = right.max(clock_left + CLOCK_SIZE);
    }
    right
}

pub(crate) fn two_lines(
    shapes: &mut Vec<Shape>,
    left: f32,
    first: (&str, TextStyle),
    second: (&str, TextStyle),
    metrics: &dyn TextMetrics,
) -> f32 {
    let first_size = metrics.measure(first.0, first.1);
    let second_size = metrics.measure(second.0, second.1);
    let top = (MIDDLE - f32::midpoint(first_size.height, second_size.height)).round();
    shapes.push(text(first.0, first.1, Point { x: left, y: top }));
    shapes.push(text(
        second.0,
        second.1,
        Point {
            x: left,
            y: top + first_size.height,
        },
    ));
    first_size.width.max(second_size.width)
}

fn draw_grid(
    shapes: &mut Vec<Shape>,
    weeks: &[[Option<u32>; DAYS]],
    left: f32,
    dim: bool,
    palette: &Palette,
) -> f32 {
    let rows = f32::from(u8::try_from(DAYS).unwrap_or(u8::MAX));
    let height = rows * CELL + (rows - 1.0) * CELL_GAP;
    let top = MIDDLE - height / 2.0;
    let mut x = left;
    for week in weeks {
        let mut y = top;
        for day in week {
            if let Some(count) = day {
                shapes.push(Shape::Box {
                    area: Area::new(x, y, CELL, CELL),
                    radius: 0.8,
                    fill: dimmed(palette.contribution(*count), dim),
                });
            }
            y += CELL + CELL_GAP;
        }
        x += CELL + CELL_GAP;
    }
    (x - left - CELL_GAP).max(0.0)
}

fn commit_icon(shapes: &mut Vec<Shape>, center: Point, color: Color) {
    shapes.push(Shape::CircleOutline {
        center,
        radius: 3.5,
        stroke: 2.0,
        color,
    });
    for (from, to) in [(-9.0, -3.5), (3.5, 9.0)] {
        shapes.push(Shape::Line {
            from: Point {
                x: center.x,
                y: center.y + from,
            },
            to: Point {
                x: center.x,
                y: center.y + to,
            },
            stroke: 2.0,
            color,
        });
    }
}

fn merge_request_icon(shapes: &mut Vec<Shape>, center: Point, color: Color) {
    let at = |x: f32, y: f32| Point {
        x: center.x + x,
        y: center.y + y,
    };
    for node in [at(-5.0, -5.5), at(-5.0, 5.5), at(5.0, 5.5)] {
        shapes.push(Shape::CircleOutline {
            center: node,
            radius: 2.5,
            stroke: 1.8,
            color,
        });
    }
    for (from, to) in [
        (at(-5.0, -2.5), at(-5.0, 2.5)),
        (at(5.0, 2.5), at(5.0, -2.0)),
        (at(5.0, -2.0), at(1.5, -5.5)),
        (at(1.5, -5.5), at(-1.5, -5.5)),
    ] {
        shapes.push(Shape::Line {
            from,
            to,
            stroke: 1.8,
            color,
        });
    }
}

fn clock_icon(shapes: &mut Vec<Shape>, center: Point, color: Color) {
    let radius = CLOCK_SIZE * 0.375;
    shapes.push(Shape::CircleOutline {
        center,
        radius,
        stroke: 1.1,
        color,
    });
    let hands = [
        (
            center,
            Point {
                x: center.x,
                y: center.y - radius * 0.55,
            },
        ),
        (
            center,
            Point {
                x: center.x + radius * 0.4,
                y: center.y + radius * 0.25,
            },
        ),
    ];
    for (from, to) in hands {
        shapes.push(Shape::Line {
            from,
            to,
            stroke: 1.1,
            color,
        });
    }
}

pub(crate) fn text(content: &str, style: TextStyle, origin: Point) -> Shape {
    Shape::Text {
        origin,
        text: content.to_owned(),
        style,
        max_width: None,
    }
}

pub(crate) fn scene(width: f32, shapes: Vec<Shape>) -> Scene {
    let mut scene = Scene::new(Size {
        width: width.ceil(),
        height: PILL_HEIGHT,
    });
    scene.shapes = shapes;
    scene
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::theme::{AMBER, AMBER_TEXT, MINT};

    pub(crate) struct FixedWidthText;

    impl TextMetrics for FixedWidthText {
        fn measure(&self, text: &str, style: TextStyle) -> Size {
            let characters = f32::from(u16::try_from(text.chars().count()).unwrap_or(u16::MAX));
            Size {
                width: characters * style.size * 0.5,
                height: style.size * 1.3,
            }
        }
    }

    fn gauge(stale: bool, fraction: Option<f32>) -> Gauge {
        Gauge {
            name: "Codex",
            value: fraction.map_or_else(|| "sin datos".to_owned(), |_| "60%".to_owned()),
            fraction,
            color: MINT,
            stale,
        }
    }

    fn rings(scene: &Scene) -> Vec<&Shape> {
        scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Ring { .. }))
            .collect()
    }

    #[test]
    fn each_gauge_draws_one_ring_and_two_lines() {
        let scene = limits_pill(
            &[gauge(false, Some(0.6)), gauge(false, Some(0.2))],
            &Palette::dark(),
            &FixedWidthText,
        );
        assert_eq!(rings(&scene).len(), 2);
        let texts = scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Text { .. }))
            .count();
        assert_eq!(texts, 4);
        assert!((scene.size.height - PILL_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn a_second_gauge_makes_the_pill_wider() {
        let one = limits_pill(
            &[gauge(false, Some(0.6))],
            &Palette::dark(),
            &FixedWidthText,
        );
        let two = limits_pill(
            &[gauge(false, Some(0.6)), gauge(false, Some(0.6))],
            &Palette::dark(),
            &FixedWidthText,
        );
        assert!(two.size.width > one.size.width + 40.0);
    }

    #[test]
    fn a_gauge_without_data_has_a_dashed_empty_ring() {
        let scene = limits_pill(&[gauge(false, None)], &Palette::dark(), &FixedWidthText);
        assert!(matches!(
            rings(&scene)[0],
            Shape::Ring { fraction, dashed_track: true, .. } if *fraction == 0.0
        ));
    }

    #[test]
    fn a_stale_gauge_is_dimmed_and_shows_a_clock() {
        let fresh = limits_pill(
            &[gauge(false, Some(0.6))],
            &Palette::dark(),
            &FixedWidthText,
        );
        let stale = limits_pill(&[gauge(true, Some(0.6))], &Palette::dark(), &FixedWidthText);
        let outlines = |scene: &Scene| {
            scene
                .shapes
                .iter()
                .filter(|shape| matches!(shape, Shape::CircleOutline { color, .. } if *color == AMBER_TEXT))
                .count()
        };
        assert_eq!(outlines(&fresh), 0);
        assert_eq!(outlines(&stale), 1);
        assert!(matches!(rings(&stale)[0], Shape::Ring { color, .. } if color.alpha < 255));
    }

    fn activity(dot: Option<Color>) -> ActivityPill {
        let mut weeks = vec![[Some(3); DAYS]; 7];
        weeks.push([Some(1), Some(0), Some(40), None, None, None, None]);
        ActivityPill {
            icon: ActivityIcon::Commit,
            weeks,
            count: "356".to_owned(),
            caption: "commits en dic.".to_owned(),
            dot,
            dimmed: false,
        }
    }

    #[test]
    fn the_grid_draws_one_cell_per_known_day() {
        let scene = activity_pill(&activity(None), &Palette::dark(), &FixedWidthText);
        let cells = scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Box { .. }))
            .count();
        assert_eq!(cells, 7 * 7 + 3);
    }

    #[test]
    fn the_dot_appears_only_when_asked() {
        let filled = |scene: &Scene| {
            scene
                .shapes
                .iter()
                .filter(|shape| matches!(shape, Shape::Circle { .. }))
                .count()
        };
        assert_eq!(
            filled(&activity_pill(
                &activity(None),
                &Palette::dark(),
                &FixedWidthText
            )),
            0
        );
        assert_eq!(
            filled(&activity_pill(
                &activity(Some(AMBER)),
                &Palette::dark(),
                &FixedWidthText
            )),
            1
        );
    }

    #[test]
    fn light_mode_draws_dark_text_on_the_pill() {
        let scene = activity_pill(&activity(None), &Palette::light(), &FixedWidthText);
        let colors: Vec<Color> = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { style, .. } => Some(style.color),
                _ => None,
            })
            .collect();
        assert_eq!(colors.len(), 2);
        assert!(
            colors
                .iter()
                .all(|color| (color.red, color.green, color.blue) == (0, 0, 0))
        );
    }
}
