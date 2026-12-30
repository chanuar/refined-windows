use refined_windows_core::scene::{Color, Point, Scene, TextMetrics, Weight};
use refined_windows_core::system::{Memory, SystemUsage};
use refined_windows_core::usage::{Level, Percent};

use crate::format;
use crate::language::{Language, Locale};

use crate::panel_scenes::Column;
use crate::pill_scenes::{MIDDLE, scene, text};
use crate::theme::{Palette, style};

pub(crate) const SYSTEM_PANEL_WIDTH: f32 = 340.0;
const PILL_LEFT: f32 = 14.0;
const PILL_RIGHT: f32 = 16.0;
const COLUMN_GAP: f32 = 14.0;
const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 20.0;
const PADDING_BOTTOM: f32 = 18.0;
const HOT_GPU_CELSIUS: u32 = 85;

pub(crate) fn meters(usage: &SystemUsage, palette: &Palette, locale: Locale) -> Vec<Meter> {
    let cpu = usage.cpu.map(|cpu| Meter {
        label: "CPU",
        value: format::percent(cpu.value()),
        widest: "100%",
        color: value_color(level_of(cpu), palette),
    });
    let memory = usage.memory.map(|memory| Meter {
        label: "RAM",
        value: format!("{} GB", format::gigabytes(memory.used_bytes, locale)),
        widest: locale.pick("88,8 GB", "88.8 GB"),
        color: value_color(
            memory.used_percent().map_or(Level::Normal, level_of),
            palette,
        ),
    });
    let gpu = temperature(usage).map(|celsius| Meter {
        label: "GPU",
        value: format!("{celsius} °C"),
        widest: "100 °C",
        color: temperature_color(celsius, palette),
    });
    cpu.into_iter().chain(memory).chain(gpu).collect()
}

pub(crate) fn accessible_name(usage: &SystemUsage, locale: Locale) -> String {
    let mut parts = Vec::new();
    if let Some(cpu) = usage.cpu {
        parts.push(format!(
            "{} {}",
            locale.pick("procesador", "processor"),
            format::percent(cpu.value()).replace('%', locale.pick(" por ciento", " percent"))
        ));
    }
    if let Some(memory) = usage.memory {
        parts.push(format!(
            "{} {} {} {} {}",
            locale.pick("memoria", "memory"),
            format::gigabytes(memory.used_bytes, locale),
            locale.pick("de", "of"),
            format::gigabytes(memory.total_bytes, locale),
            locale.pick("gigas", "gigabytes")
        ));
    }
    if let Some(celsius) = temperature(usage) {
        parts.push(match locale.language {
            Language::Spanish => format!("gráfica a {celsius} grados"),
            Language::English => format!("graphics card at {celsius} degrees"),
        });
    }
    format!(
        "{}: {}",
        locale.pick("Uso del sistema", "System usage"),
        parts.join(", ")
    )
}

pub(crate) fn panel(usage: &SystemUsage, palette: &Palette, locale: Locale) -> SystemPanel {
    let cpu = usage.cpu.map(|cpu| MeterRow {
        label: locale.pick("Procesador", "Processor"),
        value: format::percent(cpu.value()),
        value_color: value_color(level_of(cpu), palette),
        bar: Some((fraction(cpu), palette.level(level_of(cpu)))),
    });
    let memory = usage
        .memory
        .map(|memory| memory_row(locale.pick("Memoria", "Memory"), memory, palette, locale));
    let gpu = usage.gpu.as_ref();
    let temperature_row = temperature(usage).map(|celsius| MeterRow {
        label: locale.pick("Temperatura", "Temperature"),
        value: format!("{celsius} °C"),
        value_color: temperature_color(celsius, palette),
        bar: None,
    });
    let video_memory = gpu.and_then(|gpu| {
        Some(memory_row(
            locale.pick("Memoria de vídeo", "Video memory"),
            Memory {
                used_bytes: gpu.memory_used_bytes?,
                total_bytes: gpu.memory_total_bytes?,
            },
            palette,
            locale,
        ))
    });
    let gpu_rows: Vec<MeterRow> = temperature_row.into_iter().chain(video_memory).collect();
    SystemPanel {
        rows: cpu.into_iter().chain(memory).collect(),
        gpu_name: gpu.filter(|_| !gpu_rows.is_empty()).map(|gpu| {
            gpu.name
                .clone()
                .unwrap_or_else(|| locale.pick("Tarjeta gráfica", "Graphics card").to_owned())
        }),
        gpu_rows,
    }
}

fn memory_row(label: &'static str, memory: Memory, palette: &Palette, locale: Locale) -> MeterRow {
    let used = memory.used_percent();
    let level = used.map_or(Level::Normal, level_of);
    MeterRow {
        label,
        value: format!(
            "{} {} {} GB",
            format::gigabytes(memory.used_bytes, locale),
            locale.pick("de", "of"),
            format::gigabytes(memory.total_bytes, locale)
        ),
        value_color: value_color(level, palette),
        bar: used.map(|used| (fraction(used), palette.level(level))),
    }
}

fn temperature(usage: &SystemUsage) -> Option<u32> {
    usage.gpu.as_ref().and_then(|gpu| gpu.temperature_celsius)
}

fn level_of(percent: Percent) -> Level {
    match percent.value() {
        value if value >= Level::CRITICAL_FROM => Level::Critical,
        value if value >= Level::WARNING_FROM => Level::Warning,
        _ => Level::Normal,
    }
}

fn value_color(level: Level, palette: &Palette) -> Color {
    match level {
        Level::Critical => palette.amber_text,
        Level::Normal | Level::Warning => palette.text(),
    }
}

fn temperature_color(celsius: u32, palette: &Palette) -> Color {
    if celsius >= HOT_GPU_CELSIUS {
        palette.amber_text
    } else {
        palette.text()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a percentage divided by 100 fits an f32 with room to spare"
)]
fn fraction(percent: Percent) -> f32 {
    (percent.value() / 100.0) as f32
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Meter {
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) widest: &'static str,
    pub(crate) color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SystemPanel {
    pub(crate) rows: Vec<MeterRow>,
    pub(crate) gpu_name: Option<String>,
    pub(crate) gpu_rows: Vec<MeterRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MeterRow {
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) value_color: Color,
    pub(crate) bar: Option<(f32, Color)>,
}

pub(crate) fn system_pill(meters: &[Meter], palette: &Palette, metrics: &dyn TextMetrics) -> Scene {
    let label_style = style(11.0, Weight::Regular, palette.secondary());
    let mut shapes = Vec::new();
    let mut x = PILL_LEFT;
    for (index, meter) in meters.iter().enumerate() {
        if index > 0 {
            x += COLUMN_GAP;
        }
        let value_style = style(13.0, Weight::Semibold, meter.color);
        let label_size = metrics.measure(meter.label, label_style);
        let value_size = metrics.measure(&meter.value, value_style);
        let widest = metrics.measure(meter.widest, value_style);
        let top = (MIDDLE - f32::midpoint(label_size.height, value_size.height)).round();
        shapes.push(text(meter.label, label_style, Point { x, y: top }));
        shapes.push(text(
            &meter.value,
            value_style,
            Point {
                x,
                y: top + label_size.height,
            },
        ));
        x += label_size.width.max(value_size.width).max(widest.width);
    }
    scene(x + PILL_RIGHT, shapes)
}

pub(crate) fn system_panel(
    panel: &SystemPanel,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, SYSTEM_PANEL_WIDTH, PADDING_X, PADDING_TOP);
    column.line(
        locale.pick("Sistema", "System"),
        style(16.0, Weight::Semibold, palette.text()),
    );
    column.gap(14.0);
    meter_rows(&mut column, &panel.rows);
    if let Some(name) = &panel.gpu_name {
        column.gap(4.0);
        column.divider();
        column.gap(14.0);
        column.line(name, style(13.0, Weight::Semibold, palette.text()));
        column.gap(10.0);
        meter_rows(&mut column, &panel.gpu_rows);
    }
    column.into_scene(SYSTEM_PANEL_WIDTH, PADDING_BOTTOM)
}

fn meter_rows(column: &mut Column<'_>, rows: &[MeterRow]) {
    for row in rows {
        column.spread(
            row.label,
            style(13.0, Weight::Regular, column.palette.label()),
            &row.value,
            style(13.0, Weight::Semibold, row.value_color),
        );
        if let Some((fraction, color)) = row.bar {
            column.gap(6.0);
            column.bar(fraction, color);
        }
        column.gap(14.0);
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_core::scene::Shape;

    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;

    fn meter(value: &str) -> Meter {
        Meter {
            label: "CPU",
            value: value.to_owned(),
            widest: "100%",
            color: Palette::dark().text(),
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

    #[test]
    fn only_a_critical_value_has_a_color_in_the_panel() {
        let palette = Palette::dark();
        let value_color = |percent| {
            let usage = SystemUsage {
                cpu: Percent::new(percent),
                ..SystemUsage::default()
            };
            panel(&usage, &palette, SPANISH).rows[0].value_color
        };
        assert_eq!(value_color(20.0), palette.text());
        assert_eq!(value_color(99.0), palette.amber_text);
    }

    #[test]
    fn the_pill_keeps_its_width_as_values_change() {
        let low = system_pill(&[meter("7%")], &Palette::dark(), &FixedWidthText);
        let high = system_pill(&[meter("100%")], &Palette::dark(), &FixedWidthText);
        assert!((low.size.width - high.size.width).abs() < f32::EPSILON);
    }

    #[test]
    fn the_pill_shows_each_label_above_its_value() {
        let scene = system_pill(&[meter("7%")], &Palette::dark(), &FixedWidthText);
        assert_eq!(texts(&scene), vec!["CPU", "7%"]);
    }

    #[test]
    fn the_panel_lists_the_graphics_card_only_when_known() {
        let row = MeterRow {
            label: "Procesador",
            value: "7%".to_owned(),
            value_color: Palette::dark().text(),
            bar: Some((0.07, Palette::dark().mint)),
        };
        let without = SystemPanel {
            rows: vec![row.clone()],
            gpu_name: None,
            gpu_rows: Vec::new(),
        };
        let with = SystemPanel {
            gpu_name: Some("Tarjeta".to_owned()),
            gpu_rows: vec![row],
            ..without.clone()
        };
        assert!(
            !texts(&system_panel(
                &without,
                &Palette::dark(),
                &FixedWidthText,
                SPANISH
            ))
            .contains(&"Tarjeta")
        );
        let shown = system_panel(&with, &Palette::dark(), &FixedWidthText, SPANISH);
        assert!(texts(&shown).contains(&"Tarjeta"));
        assert_eq!(
            texts(&shown)
                .iter()
                .filter(|text| **text == "Procesador")
                .count(),
            2
        );
    }
}
