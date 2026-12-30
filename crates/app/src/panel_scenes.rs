use refined_windows_core::accessibility::Label;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Scene, Shape, Size, TextMetrics, TextStyle, Weight,
};
use refined_windows_core::slider::Slider;

use crate::language::Locale;
use crate::theme::{Palette, style};

/// Share of the height of a line above its baseline.
const ASCENT: f32 = 0.8;
pub(crate) const BAR_HEIGHT_DIPS: f32 = BAR_HEIGHT;
pub(crate) const LIMITS_PANEL_WIDTH: f32 = 392.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 18.0;
const SECTION_GAP: f32 = 16.0;
const SECTION_PADDING_TOP: f32 = 14.0;
const ROW_GAP: f32 = 10.0;
const LINE_GAP: f32 = 6.0;
const BAR_HEIGHT: f32 = 6.0;
const ICON_SIZE: f32 = 13.0;
const DIVIDER_ALPHA: u8 = 26;
const BAR_TRACK_ALPHA: u8 = 31;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ServiceSection {
    pub(crate) name: &'static str,
    pub(crate) plan: Option<String>,
    pub(crate) windows: Vec<WindowRow>,
    pub(crate) note: Option<Note>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WindowRow {
    pub(crate) label: &'static str,
    pub(crate) percent: String,
    pub(crate) fraction: f32,
    pub(crate) color: Color,
    pub(crate) reset: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Note {
    pub(crate) text: String,
    pub(crate) detail: Option<String>,
    pub(crate) warning: bool,
}

pub(crate) struct Column<'a> {
    pub(crate) shapes: Vec<Shape>,
    pub(crate) hits: Vec<HitArea>,
    pub(crate) labels: Vec<Label>,
    pub(crate) sliders: Vec<Slider>,
    pub(crate) metrics: &'a dyn TextMetrics,
    pub(crate) palette: Palette,
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) y: f32,
}

/// How far down a smaller text goes to sit on the line of a taller one.
pub(crate) fn on_the_same_line(taller: f32, smaller: f32) -> f32 {
    (taller - smaller).max(0.0) * ASCENT
}

impl<'a> Column<'a> {
    pub(crate) fn new(
        metrics: &'a dyn TextMetrics,
        palette: &Palette,
        width: f32,
        padding_x: f32,
        top: f32,
    ) -> Self {
        Self {
            shapes: Vec::new(),
            hits: Vec::new(),
            labels: Vec::new(),
            sliders: Vec::new(),
            metrics,
            palette: *palette,
            left: padding_x,
            right: width - padding_x,
            y: top,
        }
    }

    pub(crate) fn into_scene(self, width: f32, padding_bottom: f32) -> Scene {
        let mut scene = Scene::new(Size {
            width,
            height: (self.y + padding_bottom).ceil(),
        });
        scene.shapes = self.shapes;
        scene.hits = self.hits;
        scene.labels = self.labels;
        scene.sliders = self.sliders;
        scene
    }

    pub(crate) fn link(&mut self, area: Area, url: &str) {
        self.hits.push(HitArea {
            area,
            action: Action::OpenUrl(url.to_owned()),
        });
    }

    pub(crate) fn measure(&self, content: &str, style: TextStyle) -> Size {
        self.metrics.measure(content, style)
    }

    pub(crate) fn fill(&mut self, area: Area, radius: f32, fill: Color) {
        self.shapes.push(Shape::Box { area, radius, fill });
    }

    pub(crate) fn width(&self) -> f32 {
        self.right - self.left
    }

    /// The shapes of what is drawn, for who decides later whether they are seen.
    pub(crate) fn aside(&mut self, draw: impl FnOnce(&mut Self)) -> Vec<Shape> {
        let before = self.shapes.len();
        draw(self);
        self.shapes.split_off(before)
    }

    pub(crate) fn text_at(
        &mut self,
        content: &str,
        style: TextStyle,
        x: f32,
        max_width: Option<f32>,
    ) -> Size {
        let size = self.metrics.measure(content, style);
        self.shapes.push(Shape::Text {
            origin: Point { x, y: self.y },
            text: content.to_owned(),
            style,
            max_width,
        });
        size
    }

    pub(crate) fn line(&mut self, content: &str, style: TextStyle) {
        let size = self.text_at(content, style, self.left, Some(self.width()));
        self.y += size.height;
    }

    pub(crate) fn spread(
        &mut self,
        start: &str,
        start_style: TextStyle,
        end: &str,
        end_style: TextStyle,
    ) {
        let end_size = self.metrics.measure(end, end_style);
        let room = (self.width() - end_size.width - 8.0).max(0.0);
        let start_size = self.text_at(start, start_style, self.left, Some(room));
        let top = self.y;
        self.y += on_the_same_line(start_size.height, end_size.height);
        self.text_at(end, end_style, self.right - end_size.width, None);
        self.y = top + start_size.height.max(end_size.height);
    }

    pub(crate) fn divider(&mut self) {
        self.shapes.push(Shape::Box {
            area: Area::new(self.left, self.y, self.width(), 1.0),
            radius: 0.0,
            fill: self.palette.ink(DIVIDER_ALPHA),
        });
        self.y += 1.0;
    }

    pub(crate) fn bar(&mut self, fraction: f32, color: Color) {
        self.bar_at(
            Area::new(self.left, self.y, self.width(), BAR_HEIGHT),
            fraction,
            color,
        );
        self.y += BAR_HEIGHT;
    }

    pub(crate) fn bar_at(&mut self, track: Area, fraction: f32, color: Color) {
        let radius = track.height / 2.0;
        self.fill(track, radius, self.palette.ink(BAR_TRACK_ALPHA));
        let filled = track.width * fraction.clamp(0.0, 1.0);
        if filled > 0.0 {
            let width = filled.max(track.height);
            self.fill(Area { width, ..track }, radius, color);
        }
    }

    pub(crate) fn gap(&mut self, amount: f32) {
        self.y += amount;
    }
}

pub(crate) fn limits_panel(
    sections: &[ServiceSection],
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, LIMITS_PANEL_WIDTH, PADDING_X, PADDING_TOP);
    column.line(
        locale.pick("Límites de uso", "Usage limits"),
        style(16.0, Weight::Semibold, palette.text()),
    );
    for section in sections {
        column.gap(SECTION_GAP);
        column.divider();
        column.gap(SECTION_PADDING_TOP);
        draw_section(&mut column, section);
    }
    column.into_scene(LIMITS_PANEL_WIDTH, PADDING_BOTTOM)
}

fn draw_section(column: &mut Column<'_>, section: &ServiceSection) {
    let palette = column.palette;
    let name_style = style(14.0, Weight::Semibold, palette.text());
    let name = column.text_at(section.name, name_style, column.left, None);
    if let Some(plan) = &section.plan {
        let plan_style = style(12.0, Weight::Regular, palette.secondary());
        let plan_size = metrics_height(column, plan, plan_style);
        let saved = column.y;
        column.y += (name.height - plan_size).max(0.0) / 2.0 + 1.0;
        let x = column.left + name.width + 8.0;
        column.text_at(plan, plan_style, x, Some(column.right - x));
        column.y = saved;
    }
    column.y += name.height;
    for row in &section.windows {
        column.gap(ROW_GAP);
        column.spread(
            row.label,
            style(13.0, Weight::Regular, palette.label()),
            &row.percent,
            style(13.0, Weight::Semibold, palette.text()),
        );
        column.gap(LINE_GAP);
        column.bar(row.fraction, row.color);
        column.gap(LINE_GAP);
        column.line(
            &row.reset,
            style(12.0, Weight::Regular, palette.secondary()),
        );
    }
    if let Some(note) = &section.note {
        column.gap(ROW_GAP);
        draw_note(column, note);
    }
}

fn metrics_height(column: &Column<'_>, text: &str, style: TextStyle) -> f32 {
    column.metrics.measure(text, style).height
}

fn draw_note(column: &mut Column<'_>, note: &Note) {
    let color = if note.warning {
        column.palette.amber_text
    } else {
        column.palette.secondary()
    };
    let text_style = style(12.0, Weight::Regular, color);
    let height = metrics_height(column, &note.text, text_style);
    clock_icon(
        &mut column.shapes,
        Point {
            x: column.left + ICON_SIZE / 2.0,
            y: column.y + height / 2.0,
        },
        color,
    );
    let x = column.left + ICON_SIZE + 7.0;
    column.text_at(&note.text, text_style, x, Some(column.right - x));
    column.y += height;
    if let Some(detail) = &note.detail {
        column.gap(LINE_GAP / 2.0);
        column.text_at(detail, text_style, x, Some(column.right - x));
        column.y += metrics_height(column, detail, text_style);
    }
}

pub(crate) fn clock_icon(shapes: &mut Vec<Shape>, center: Point, color: Color) {
    let scale = ICON_SIZE / 24.0;
    let stroke = 2.2 * scale;
    shapes.push(Shape::CircleOutline {
        center,
        radius: 9.0 * scale,
        stroke,
        color,
    });
    let at = |x: f32, y: f32| Point {
        x: center.x + (x - 12.0) * scale,
        y: center.y + (y - 12.0) * scale,
    };
    shapes.push(Shape::Line {
        from: at(12.0, 7.0),
        to: at(12.0, 12.0),
        stroke,
        color,
    });
    shapes.push(Shape::Line {
        from: at(12.0, 12.0),
        to: at(15.0, 14.0),
        stroke,
        color,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::theme::MINT;

    struct FixedWidthText;

    impl TextMetrics for FixedWidthText {
        fn measure(&self, text: &str, style: TextStyle) -> Size {
            let characters = f32::from(u16::try_from(text.chars().count()).unwrap_or(u16::MAX));
            Size {
                width: characters * style.size * 0.5,
                height: style.size * 1.3,
            }
        }
    }

    fn row(fraction: f32) -> WindowRow {
        WindowRow {
            label: "Ventana de 5 horas",
            percent: "40%".to_owned(),
            fraction,
            color: MINT,
            reset: "Se reinicia a las 20:34, dentro de 1 h 11 min".to_owned(),
        }
    }

    fn section(windows: Vec<WindowRow>, note: Option<Note>) -> ServiceSection {
        ServiceSection {
            name: "Codex",
            plan: Some("plan Plus".to_owned()),
            windows,
            note,
        }
    }

    fn texts(scene: &Scene) -> Vec<&str> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn bars(scene: &Scene) -> Vec<f32> {
        scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Box { area, fill, .. }
                    if *fill != Palette::dark().ink(DIVIDER_ALPHA)
                        && *fill != Palette::dark().ink(BAR_TRACK_ALPHA) =>
                {
                    Some(area.width)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_panel_has_the_fixed_width_and_grows_with_rows() {
        let one = limits_panel(
            &[section(vec![row(0.4)], None)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let two = limits_panel(
            &[section(vec![row(0.4), row(0.7)], None)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(one.size.width, LIMITS_PANEL_WIDTH);
        assert!(two.size.height > one.size.height);
    }

    #[test]
    fn each_section_shows_its_name_plan_rows_and_note() {
        let note = Note {
            text: "Actualizado a las 19:23 (hace 1 min)".to_owned(),
            detail: Some("Codex no ha respondido".to_owned()),
            warning: false,
        };
        let scene = limits_panel(
            &[section(vec![row(0.4)], Some(note))],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(
            texts(&scene),
            vec![
                "Límites de uso",
                "Codex",
                "plan Plus",
                "Ventana de 5 horas",
                "40%",
                "Se reinicia a las 20:34, dentro de 1 h 11 min",
                "Actualizado a las 19:23 (hace 1 min)",
                "Codex no ha respondido",
            ]
        );
    }

    #[test]
    fn a_bar_fills_its_share_of_the_width() {
        let scene = limits_panel(
            &[section(vec![row(0.5)], None)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let width = LIMITS_PANEL_WIDTH - 2.0 * PADDING_X;
        assert_eq!(bars(&scene), vec![width / 2.0]);
    }

    #[test]
    fn an_empty_bar_draws_only_its_track() {
        let scene = limits_panel(
            &[section(vec![row(0.0)], None)],
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(bars(&scene), Vec::<f32>::new());
    }
}
