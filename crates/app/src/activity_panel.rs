use refined_windows_core::claude::ClaudeCommand;
use refined_windows_core::claude_tasks::Failure;
use refined_windows_core::corners;
use refined_windows_core::scene::{Action, Area, Color, Point, Scene, Shape, TextMetrics, Weight};
use refined_windows_core::time::Timestamp;

use crate::format::weekday_short_name;
use crate::language::Locale;
use crate::local_time::{LocalDateTime, Weekday};
use crate::panel_scenes::{BAR_HEIGHT_DIPS, Column};
use crate::text_box::named_hit;
use crate::theme::{Palette, style};

pub(crate) const ACTIVITY_PANEL_WIDTH: f32 = 772.0;
pub(crate) const MAX_ROWS: usize = 4;
const PADDING_X: f32 = 22.0;
const PADDING_Y: f32 = 20.0;
const BLOCK_GAP: f32 = 18.0;
const DIVIDER_GAP: f32 = 14.0;
const TILE_GAP: f32 = 10.0;
const TILE_RADIUS: f32 = corners::CARD;
const TILE_FILL_ALPHA: u8 = 15;
const TILE_HIGHLIGHT_ALPHA: u8 = 41;
const CELL: f32 = 10.0;
const CELL_STEP: f32 = 13.0;
const DAY_LABELS_WIDTH: f32 = 42.0;
const MIN_WEEKS_BETWEEN_MONTHS: usize = 3;
const COLUMN_GAP: f32 = 22.0;
const ROW_PADDING: f32 = 6.0;
const ROW_BLEED: f32 = 8.0;
const DOT: f32 = 8.0;
const REPOSITORY_NAME_WIDTH: f32 = 200.0;
const REPOSITORY_COUNT_WIDTH: f32 = 40.0;
const FAINT_ALPHA: u8 = 179;
const COUNT_ALPHA: u8 = 191;
const FIX_HEIGHT: f32 = 28.0;
const FIX_PADDING: f32 = 12.0;
const FIX_ALPHA: u8 = 26;

/// What the panels of GitHub and GitLab are drawn with.
#[derive(Clone, Copy)]
pub(crate) struct ActivityLook<'a> {
    pub(crate) now: Timestamp,
    pub(crate) local: LocalDateTime,
    pub(crate) palette: &'a Palette,
    pub(crate) metrics: &'a dyn TextMetrics,
    pub(crate) locale: Locale,
    /// What failed can be given to Claude.
    pub(crate) offers_fixes: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActivityPanel {
    pub(crate) title: &'static str,
    pub(crate) status: String,
    pub(crate) status_warning: bool,
    pub(crate) tiles: Vec<Tile>,
    pub(crate) weeks: Vec<[Option<u32>; 7]>,
    pub(crate) months: Vec<MonthStart>,
    pub(crate) left_lists: Vec<RowList>,
    pub(crate) right_lists: Vec<RowList>,
    pub(crate) repositories_title: String,
    pub(crate) no_repositories: String,
    pub(crate) repositories: Vec<RepositoryBar>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tile {
    pub(crate) value: String,
    pub(crate) caption: String,
    pub(crate) url: String,
    pub(crate) highlight: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MonthStart {
    pub(crate) week: usize,
    pub(crate) label: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowList {
    pub(crate) title: String,
    pub(crate) rows: Vec<Row>,
    pub(crate) empty: &'static str,
    pub(crate) more: Option<Row>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) title: String,
    pub(crate) meta: String,
    pub(crate) dot: Color,
    pub(crate) url: String,
    pub(crate) fix: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RepositoryBar {
    pub(crate) name: String,
    pub(crate) count: u32,
    pub(crate) url: String,
}

pub(crate) fn activity_panel(
    panel: &ActivityPanel,
    palette: &Palette,
    metrics: &dyn TextMetrics,
    locale: Locale,
) -> Scene {
    let mut column = Column::new(metrics, palette, ACTIVITY_PANEL_WIDTH, PADDING_X, PADDING_Y);
    header(&mut column, panel);
    column.gap(BLOCK_GAP);
    tiles(&mut column, &panel.tiles);
    column.gap(BLOCK_GAP);
    calendar(&mut column, &panel.weeks, &panel.months, locale);
    column.gap(BLOCK_GAP);
    column.divider();
    column.gap(DIVIDER_GAP);
    lists(&mut column, &panel.left_lists, &panel.right_lists, locale);
    column.gap(BLOCK_GAP);
    column.divider();
    column.gap(DIVIDER_GAP);
    repositories(&mut column, panel);
    column.into_scene(ACTIVITY_PANEL_WIDTH, PADDING_Y)
}

fn header(column: &mut Column<'_>, panel: &ActivityPanel) {
    let palette = column.palette;
    let title_style = style(16.0, Weight::Semibold, palette.text());
    let status_color = if panel.status_warning {
        palette.amber_text
    } else {
        palette.secondary()
    };
    let status_style = style(12.0, Weight::Regular, status_color);
    let title = column.measure(panel.title, title_style);
    let status = column.measure(&panel.status, status_style);
    let left = column.left;
    let right = column.right;
    let top = column.y;
    column.text_at(panel.title, title_style, left, None);
    column.y = top + (title.height - status.height).max(0.0);
    let room = right - left - title.width - 16.0;
    let x = right - status.width.min(room);
    column.text_at(&panel.status, status_style, x, Some(room));
    column.y = top + title.height.max(status.height);
}

fn tiles(column: &mut Column<'_>, tiles: &[Tile]) {
    let palette = column.palette;
    let count = f32::from(u16::try_from(tiles.len()).unwrap_or(1).max(1));
    let width = (column.width() - TILE_GAP * (count - 1.0)) / count;
    let value_style = style(20.0, Weight::Semibold, palette.text());
    let caption_style = style(12.0, Weight::Regular, palette.secondary());
    let height = 10.0
        + column.measure("0", value_style).height
        + 2.0
        + column.measure("a", caption_style).height
        + 10.0;
    let top = column.y;
    let mut x = column.left;
    for tile in tiles {
        let area = Area::new(x, top, width, height);
        let fill = if tile.highlight {
            palette.amber.with_alpha(TILE_HIGHLIGHT_ALPHA)
        } else {
            palette.ink(TILE_FILL_ALPHA)
        };
        column.fill(area, TILE_RADIUS, fill);
        column.y = top + 10.0;
        let value = column.text_at(&tile.value, value_style, x + 12.0, Some(width - 24.0));
        column.y += value.height + 2.0;
        column.text_at(&tile.caption, caption_style, x + 12.0, Some(width - 24.0));
        column.link(area, &tile.url);
        x += width + TILE_GAP;
    }
    column.y = top + height;
}

fn calendar(
    column: &mut Column<'_>,
    weeks: &[[Option<u32>; 7]],
    months: &[MonthStart],
    locale: Locale,
) {
    let palette = column.palette;
    let grid_left = column.left + DAY_LABELS_WIDTH;
    let month_style = style(11.0, Weight::Regular, palette.ink(FAINT_ALPHA));
    let mut last_week = None;
    for month in months {
        if last_week.is_some_and(|last: usize| month.week < last + MIN_WEEKS_BETWEEN_MONTHS) {
            continue;
        }
        column.text_at(
            month.label,
            month_style,
            grid_left + week_offset(month.week),
            None,
        );
        last_week = Some(month.week);
    }
    column.y += column.measure("ene", month_style).height + 6.0;
    let top = column.y;
    let day_style = style(10.0, Weight::Regular, palette.ink(FAINT_ALPHA));
    let day_height = column.measure("lun", day_style).height;
    for (row, weekday) in [
        (1.0, Weekday::Monday),
        (3.0, Weekday::Wednesday),
        (5.0, Weekday::Friday),
    ] {
        let label = weekday_short_name(weekday, locale);
        column.y = top + row * CELL_STEP + (CELL - day_height) / 2.0;
        column.text_at(label, day_style, column.left, None);
    }
    for (index, week) in weeks.iter().enumerate() {
        let x = grid_left + week_offset(index);
        let mut y = top;
        for day in week {
            if let Some(count) = day {
                column.fill(
                    Area::new(x, y, CELL, CELL),
                    3.0,
                    palette.contribution(*count),
                );
            }
            y += CELL_STEP;
        }
    }
    column.y = top + 7.0 * CELL_STEP - (CELL_STEP - CELL);
}

fn week_offset(week: usize) -> f32 {
    f32::from(u16::try_from(week).unwrap_or(u16::MAX)) * CELL_STEP
}

fn lists(column: &mut Column<'_>, left: &[RowList], right: &[RowList], locale: Locale) {
    let width = (column.width() - COLUMN_GAP) / 2.0;
    let top = column.y;
    let start = column.left;
    let end = column.right;
    column.right = start + width;
    for (index, list) in left.iter().enumerate() {
        if index > 0 {
            column.gap(8.0);
        }
        row_list(column, list, locale);
    }
    let left_bottom = column.y;
    column.left = start + width + COLUMN_GAP;
    column.right = end;
    column.y = top;
    for (index, list) in right.iter().enumerate() {
        if index > 0 {
            column.gap(8.0);
        }
        row_list(column, list, locale);
    }
    column.y = column.y.max(left_bottom);
    column.left = start;
}

fn row_list(column: &mut Column<'_>, list: &RowList, locale: Locale) {
    let palette = column.palette;
    column.line(&list.title, style(13.0, Weight::Semibold, palette.text()));
    if list.rows.is_empty() {
        column.gap(6.0 + 2.0);
        column.line(
            list.empty,
            style(13.0, Weight::Regular, palette.ink(FAINT_ALPHA)),
        );
        column.gap(2.0);
    }
    for row in &list.rows {
        column.gap(6.0);
        draw_row(column, row, locale);
    }
    if let Some(more) = &list.more {
        column.gap(6.0);
        let link_style = style(12.0, Weight::Regular, palette.link);
        let size = column.measure(&more.title, link_style);
        let area = Area::new(
            column.left - ROW_BLEED,
            column.y - 2.0,
            size.width + 2.0 * ROW_BLEED,
            size.height + 4.0,
        );
        column.line(&more.title, link_style);
        column.link(area, &more.url);
    }
}

fn draw_row(column: &mut Column<'_>, row: &Row, locale: Locale) {
    let palette = column.palette;
    let title_style = style(13.0, Weight::Regular, palette.text());
    let meta_style = style(12.0, Weight::Regular, palette.ink(FAINT_ALPHA));
    let top = column.y;
    let title_height = column.measure(&row.title, title_style).height;
    let meta_height = column.measure(&row.meta, meta_style).height;
    let height = ROW_PADDING * 2.0 + title_height + meta_height;
    let text_left = column.left + DOT + 10.0;
    let fix_width = row
        .fix
        .as_ref()
        .map_or(0.0, |fix| draw_fix(column, row, fix, (top, height), locale));
    let room = column.right - text_left - fix_width;
    column.shapes.push(Shape::Circle {
        center: Point {
            x: column.left + DOT / 2.0,
            y: top + height / 2.0,
        },
        radius: DOT / 2.0,
        fill: row.dot,
    });
    column.y = top + ROW_PADDING;
    column.text_at(&row.title, title_style, text_left, Some(room));
    column.y += title_height;
    column.text_at(&row.meta, meta_style, text_left, Some(room));
    column.link(
        Area::new(
            column.left - ROW_BLEED,
            top,
            column.width() + 2.0 * ROW_BLEED,
            height,
        ),
        &row.url,
    );
    column.y = top + height;
}

/// Its room at the end of the row. It goes before the row, which is under it.
fn draw_fix(
    column: &mut Column<'_>,
    row: &Row,
    failure: &Failure,
    (top, height): (f32, f32),
    locale: Locale,
) -> f32 {
    let palette = column.palette;
    let name = locale.pick("Arreglar", "Fix");
    let name_style = style(12.0, Weight::Regular, palette.text());
    let size = column.measure(name, name_style);
    let width = size.width + FIX_PADDING * 2.0;
    let area = Area::new(
        column.right - width,
        top + (height - FIX_HEIGHT) / 2.0,
        width,
        FIX_HEIGHT,
    );
    column.fill(area, corners::ROW, palette.ink(FIX_ALPHA));
    column.y = area.top + (FIX_HEIGHT - size.height) / 2.0;
    column.text_at(name, name_style, area.left + FIX_PADDING, None);
    let spoken = locale.pick("Arreglar con Claude", "Fix with Claude");
    named_hit(
        column,
        area,
        format!("{spoken}: {}", row.title),
        Action::Claude(ClaudeCommand::Fix(failure.clone())),
    );
    width + FIX_PADDING
}

fn repositories(column: &mut Column<'_>, panel: &ActivityPanel) {
    let palette = column.palette;
    let repositories = &panel.repositories;
    column.line(
        &panel.repositories_title,
        style(13.0, Weight::Semibold, palette.text()),
    );
    if repositories.is_empty() {
        column.gap(8.0);
        column.line(
            &panel.no_repositories,
            style(13.0, Weight::Regular, palette.ink(FAINT_ALPHA)),
        );
        return;
    }
    let most = repositories
        .iter()
        .map(|repository| repository.count)
        .max()
        .unwrap_or(1)
        .max(1);
    let name_style = style(13.0, Weight::Regular, palette.label());
    let count_style = style(13.0, Weight::Regular, palette.ink(COUNT_ALPHA));
    for repository in repositories {
        column.gap(8.0);
        let top = column.y;
        let count = repository.count.to_string();
        let count_size = column.measure(&count, count_style);
        let name = column.text_at(
            &repository.name,
            name_style,
            column.left,
            Some(REPOSITORY_NAME_WIDTH),
        );
        column.text_at(&count, count_style, column.right - count_size.width, None);
        let height = name.height.max(count_size.height);
        let bar_left = column.left + REPOSITORY_NAME_WIDTH + 12.0;
        let bar_right = column.right - REPOSITORY_COUNT_WIDTH - 12.0;
        let track = Area::new(
            bar_left,
            top + (height - BAR_HEIGHT_DIPS) / 2.0,
            bar_right - bar_left,
            BAR_HEIGHT_DIPS,
        );
        column.bar_at(track, share(repository.count, most), palette.mint);
        column.link(
            Area::new(
                column.left - ROW_BLEED,
                top - 3.0,
                column.width() + 2.0 * ROW_BLEED,
                height + 6.0,
            ),
            &repository.url,
        );
        column.y = top + height;
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "commit counts are far below the range where f32 loses whole numbers"
)]
fn share(part: u32, whole: u32) -> f32 {
    part as f32 / whole as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_tasks::tests::failure;
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::theme::AMBER;

    fn row(title: &str, url: &str) -> Row {
        Row {
            title: title.to_owned(),
            meta: "chanuar/example #7".to_owned(),
            dot: AMBER,
            url: url.to_owned(),
            fix: None,
        }
    }

    fn list(rows: Vec<Row>) -> RowList {
        RowList {
            title: "Pendientes de tu revisión".to_owned(),
            rows,
            empty: "Ninguna",
            more: None,
        }
    }

    fn panel(rows: Vec<Row>) -> ActivityPanel {
        ActivityPanel {
            title: "Actividad en GitHub",
            status: "octocat · actualizado a las 19:20".to_owned(),
            status_warning: false,
            tiles: vec![Tile {
                value: "629".to_owned(),
                caption: "contribuciones en un año".to_owned(),
                url: "https://github.com/octocat".to_owned(),
                highlight: false,
            }],
            weeks: vec![[Some(0), Some(3), None, None, None, None, None]],
            months: vec![MonthStart {
                week: 0,
                label: "dic",
            }],
            left_lists: vec![list(rows)],
            right_lists: Vec::new(),
            repositories_title: "Repos con más commits en diciembre".to_owned(),
            no_repositories: "Sin commits en diciembre".to_owned(),
            repositories: vec![RepositoryBar {
                name: "octocat/hello".to_owned(),
                count: 12,
                url: "https://github.com/octocat/hello".to_owned(),
            }],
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

    fn center(area: Area) -> Point {
        Point {
            x: area.left + area.width / 2.0,
            y: area.top + area.height / 2.0,
        }
    }

    #[test]
    fn every_row_tile_and_repository_opens_its_page() {
        let scene = activity_panel(
            &panel(vec![row("Fix", "https://github.com/a/b/pull/7")]),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let urls: Vec<&str> = scene
            .hits
            .iter()
            .filter_map(|hit| match &hit.action {
                Action::OpenUrl(url) => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            urls,
            vec![
                "https://github.com/octocat",
                "https://github.com/a/b/pull/7",
                "https://github.com/octocat/hello",
            ]
        );
        for hit in &scene.hits {
            assert_eq!(scene.hit(center(hit.area)), Some(hit));
        }
    }

    #[test]
    fn what_failed_can_be_fixed_without_opening_its_page() {
        let failed = Row {
            fix: Some(failure()),
            ..row("CI", "https://github.com/ana/shop/actions/runs/7")
        };
        let scene = activity_panel(
            &panel(vec![failed]),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let fix = Action::Claude(ClaudeCommand::Fix(failure()));
        let button = scene
            .hits
            .iter()
            .find(|hit| hit.action == fix)
            .expect("a button");
        assert_eq!(scene.hit(center(button.area)), Some(button));
        let name = scene.labels.iter().find(|label| label.area == button.area);
        assert_eq!(
            name.map(|label| label.text.as_str()),
            Some("Arreglar con Claude: CI")
        );
    }

    #[test]
    fn an_empty_list_says_so() {
        let scene = activity_panel(
            &panel(Vec::new()),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert!(texts(&scene).contains(&"Ninguna"));
    }

    #[test]
    fn only_known_days_get_a_cell() {
        let scene = activity_panel(
            &panel(Vec::new()),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        let cells = scene
            .shapes
            .iter()
            .filter(|shape| matches!(shape, Shape::Box { area, .. } if area.width == CELL))
            .count();
        assert_eq!(cells, 2);
    }

    #[test]
    fn the_panel_keeps_its_width_and_fits_its_content() {
        let scene = activity_panel(
            &panel(vec![row("Fix", "https://github.com/a/b/pull/7")]),
            &Palette::dark(),
            &FixedWidthText,
            SPANISH,
        );
        assert_eq!(scene.size.width, ACTIVITY_PANEL_WIDTH);
        let lowest = scene
            .hits
            .iter()
            .map(|hit| hit.area.top + hit.area.height)
            .fold(0.0, f32::max);
        assert!(lowest <= scene.size.height);
    }
}
