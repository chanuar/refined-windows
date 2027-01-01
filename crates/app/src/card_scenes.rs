use refined_windows_core::alerts::Service;
use refined_windows_core::scene::{Action, Area, HitArea, Scene, TextMetrics, Weight};

use crate::account_view::percent_fraction;
use crate::close_button;
use crate::language::Locale;
use crate::panel_scenes::Column;
use crate::theme::{Palette, style};
use crate::view::LIMITS_PILL;

pub(crate) const CARD_WIDTH: f32 = 340.0;
const PADDING_X: f32 = 16.0;
const PADDING_TOP: f32 = 14.0;
const PADDING_BOTTOM: f32 = 14.0;
const CLOSE_DIAMETER: f32 = 20.0;
const CLOSE_GAP: f32 = 8.0;
const CLOSE_INSET: f32 = 13.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CardContent {
    Usage(UsageAlert),
    Message { title: String, body: String },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UsageAlert {
    pub(crate) service: Service,
    pub(crate) title: String,
    pub(crate) window_label: String,
    pub(crate) fraction: f64,
    pub(crate) used: String,
    pub(crate) reset: String,
    pub(crate) critical: bool,
}

pub(crate) fn accessible_name(content: &CardContent) -> String {
    match content {
        CardContent::Usage(alert) => {
            format!("{}. {}. {}", alert.title, alert.window_label, alert.reset)
        }
        CardContent::Message { title, body } => format!("{title}. {body}"),
    }
}

pub(crate) fn card_scene(
    content: &CardContent,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, CARD_WIDTH, PADDING_X, PADDING_TOP);
    let action = match content {
        CardContent::Usage(alert) => {
            draw_usage(&mut column, alert);
            Action::ShowPill(LIMITS_PILL)
        }
        CardContent::Message { title, body } => {
            draw_title(&mut column, title);
            column.gap(4.0);
            for line in wrapped(body, column.width(), |text| {
                column.measure(text, body_style(palette)).width
            }) {
                column.line(&line, body_style(palette));
            }
            Action::DismissCard
        }
    };
    let mut scene = column.into_scene(CARD_WIDTH, PADDING_BOTTOM);
    let whole = Area::new(0.0, 0.0, scene.size.width, scene.size.height);
    let button = Area::new(
        CARD_WIDTH - CLOSE_INSET - CLOSE_DIAMETER,
        CLOSE_INSET,
        CLOSE_DIAMETER,
        CLOSE_DIAMETER,
    );
    close_button::add(
        &mut scene,
        whole,
        button,
        Action::DismissCard,
        palette,
        locale,
    );
    scene.hits.push(HitArea {
        area: whole,
        action,
    });
    scene
}

fn body_style(palette: &Palette) -> refined_windows_core::scene::TextStyle {
    style(12.0, Weight::Regular, palette.secondary())
}

fn draw_title(column: &mut Column<'_>, title: &str) {
    let title_style = style(14.0, Weight::Semibold, column.palette.text());
    let room = column.width() - CLOSE_DIAMETER - CLOSE_GAP;
    let size = column.text_at(title, title_style, column.left, Some(room));
    column.gap(size.height);
}

fn draw_usage(column: &mut Column<'_>, alert: &UsageAlert) {
    let palette = column.palette;
    draw_title(column, &alert.title);
    column.gap(8.0);
    let color = if alert.critical {
        palette.red
    } else {
        palette.amber
    };
    column.bar(percent_fraction(alert.fraction * 100.0), color);
    column.gap(8.0);
    column.line(
        &alert.window_label,
        style(12.0, Weight::Regular, palette.label()),
    );
    if !alert.reset.is_empty() {
        column.gap(2.0);
        column.line(&alert.reset, body_style(&palette));
    }
}

/// Characters measured at once before looking for the exact place.
const FIRST_MEASURED: usize = 32;

pub(crate) fn wrapped(text: &str, room: f32, width_of: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if width_of(&format!("{line} {word}")) <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// Where the longest beginning of a line that fits ends, after one character at least. Measures
/// little more than what fits, because a line can be a million characters long.
pub(crate) fn longest_beginning(line: &str, room: f32, width_of: impl Fn(&str) -> f32) -> usize {
    let mut fits = 0;
    let mut more = FIRST_MEASURED;
    let too_long = loop {
        let end = line[fits..]
            .char_indices()
            .nth(more)
            .map_or(line.len(), |(at, _)| fits + at);
        if width_of(&line[..end]) > room {
            break end;
        }
        if end == line.len() {
            return end;
        }
        fits = end;
        more *= 2;
    };
    let ends: Vec<usize> = line[fits..too_long]
        .char_indices()
        .map(|(at, character)| fits + at + character.len_utf8())
        .collect();
    let fitting = ends.partition_point(|end| width_of(&line[..*end]) <= room);
    match fitting {
        0 if fits == 0 => ends[0],
        0 => fits,
        _ => ends[fitting - 1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use refined_windows_core::scene::{Point, Shape};

    fn usage(critical: bool) -> CardContent {
        CardContent::Usage(UsageAlert {
            service: Service::Claude,
            title: "Claude al 82%".to_owned(),
            window_label: "Ventana de 5 horas".to_owned(),
            fraction: 0.82,
            used: "82% usado".to_owned(),
            reset: "Se reinicia a las 15:54, dentro de 2 h 10 min".to_owned(),
            critical,
        })
    }

    fn message(body: &str) -> CardContent {
        CardContent::Message {
            title: "No se pudo usar Ctrl+Alt+B".to_owned(),
            body: body.to_owned(),
        }
    }

    fn scene(content: &CardContent) -> Scene {
        card_scene(content, &Palette::dark(), &FixedWidthText, SPANISH)
    }

    fn action_at(scene: &Scene, x: f32, y: f32) -> Option<Action> {
        scene.hit(Point { x, y }).map(|hit| hit.action.clone())
    }

    #[test]
    fn a_usage_card_opens_the_limits_and_its_cross_only_closes_it() {
        let scene = scene(&usage(false));
        assert_eq!(
            action_at(&scene, 40.0, 40.0),
            Some(Action::ShowPill(LIMITS_PILL))
        );
        assert_eq!(
            action_at(&scene, CARD_WIDTH - 20.0, 22.0),
            Some(Action::DismissCard)
        );
    }

    #[test]
    fn the_bar_turns_red_when_the_limit_is_almost_gone() {
        let colors = |critical| -> Vec<_> {
            scene(&usage(critical))
                .shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Box { fill, .. } => Some(*fill),
                    _ => None,
                })
                .collect()
        };
        assert!(colors(false).contains(&Palette::dark().amber));
        assert!(colors(true).contains(&Palette::dark().red));
    }

    #[test]
    fn a_long_message_wraps_and_makes_the_card_taller() {
        let short = scene(&message("Elige otro."));
        let long = scene(&message(&"Elige otro atajo en los ajustes. ".repeat(6)));
        assert!(long.size.height > short.size.height);
        for shape in &long.shapes {
            if let Shape::Text { text, style, .. } = shape {
                let width = FixedWidthText.measure(text, *style).width;
                assert!(width <= CARD_WIDTH - PADDING_X * 2.0, "{text}");
            }
        }
    }

    #[test]
    fn wrapping_loses_no_words_and_keeps_a_word_too_long_whole() {
        let count = |text: &str| f32::from(u16::try_from(text.chars().count()).unwrap());
        let text = "uno dos tres extraordinariamente cuatro";
        let lines = wrapped(text, 10.0, count);
        assert_eq!(lines.join(" "), text);
        assert!(lines.contains(&"extraordinariamente".to_owned()));
        assert_eq!(wrapped("  ", 10.0, count), Vec::<String>::new());
    }

    #[test]
    fn the_name_reads_everything_on_the_card() {
        let name = accessible_name(&usage(false));
        assert!(name.contains("82%") && name.contains("5 horas") && name.contains("15:54"));
    }

    #[test]
    fn the_longest_beginning_is_found_without_measuring_the_rest() {
        let width_of = |text: &str| f32::from(u16::try_from(text.chars().count()).expect("short"));
        for room in 1..200_u16 {
            let line = "ñ".repeat(150);
            let end = longest_beginning(&line, room.into(), width_of);
            assert_eq!(end, "ñ".len() * usize::from(room.min(150)));
        }
        assert_eq!(longest_beginning("", 5.0, width_of), 0);
        assert_eq!(longest_beginning("ab", 0.5, width_of), 1);
        let measured = std::cell::Cell::new(0);
        let counted = |text: &str| {
            measured.set(measured.get() + text.len());
            width_of(text)
        };
        assert_eq!(longest_beginning(&"a".repeat(1_000_000), 60.0, counted), 60);
        assert!(measured.get() < 1000);
    }
}
