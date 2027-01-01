use std::cell::RefCell;
use std::f32::consts::TAU;

use refined_windows_core::accessibility::Label;
use refined_windows_core::claude::{
    ClaudeCommand, ClaudeOption, Mascot, Mood, Place, SessionId, plainly,
};
use refined_windows_core::claude_sessions::Session;
use refined_windows_core::corners;
use refined_windows_core::figure::Reel;
use refined_windows_core::scene::{Action, Area, Color, Point, Scene, Shape, Weight};
use refined_windows_core::scroll::ListName;
use refined_windows_core::time::Timestamp;

use crate::card_scenes::wrapped;
use crate::claude_pill::{Stage, draw_dot};
use crate::claude_view::{Closing, Trouble};
use crate::claude_words::{activity, group, look_name, mascot_name, place};
use crate::clipboard_scenes::{draw_button, glyph_of};
use crate::language::{Language, Locale};
use crate::mascot::{Figure, color_of, height_for};
use crate::panel_rows::{ROW_INSET, draw_switch, row_area};
use crate::panel_scenes::{Column, LIMITS_PANEL_WIDTH};
use crate::scrolled_list::{ListLayout, ListView, Rows, Spot, draw_list};
use crate::text_box::named_hit;
use crate::theme::style;

pub(crate) const WIDTH: f32 = LIMITS_PANEL_WIDTH;
pub(crate) const PADDING_X: f32 = 22.0;
const PADDING_TOP: f32 = 14.0;
pub(crate) const PADDING_BOTTOM: f32 = 14.0;
const TITLE_HEIGHT: f32 = 32.0;
const BUTTON: f32 = 30.0;
const BUTTON_GLYPH: f32 = 14.0;
const CROSS_GLYPH: f32 = 11.0;
const TALLEST_LIST: f32 = 400.0;
const GROUP_GAP: f32 = 10.0;
const ROW_HEIGHT: f32 = 48.0;
const FIGURE_WIDTH: f32 = 48.0;
const LEAD_GAP: f32 = 10.0;
const DOT_LEAD: f32 = 14.0;
const END_WIDTH: f32 = 110.0;
const CONFIRM_HEIGHT: f32 = 38.0;
const ANSWER_HEIGHT: f32 = 28.0;
const ANSWER_PADDING: f32 = 14.0;
pub(crate) const NOTE_GAP: f32 = 8.0;
const CHOICE_ALPHA: u8 = 22;
const CLOSES: Color = Color::rgb(0xB3, 0x28, 0x3B);

const PICK_WIDTH: f32 = 62.0;
const PICK_HEIGHT: f32 = 58.0;
const PICK_OUTLINE: f32 = 2.0;
const SWATCH: f32 = 18.0;
const SWATCH_GAP: f32 = 7.0;
const SWATCH_RING: f32 = 2.0;
const SLICE_STEPS: u8 = 6;
const OPTION_HEIGHT: f32 = 48.0;

const GEAR: char = '\u{E713}';
const BACK: char = '\u{E72B}';
const CROSS: char = '\u{E711}';
const ADD: char = '\u{E710}';

const NEW_TASK_HEIGHT: f32 = 40.0;
const NEW_TASK_GAP: f32 = 6.0;

pub(crate) struct ClaudeList<'a> {
    pub(crate) stage: Stage<'a>,
    pub(crate) scrolled: f32,
    pub(crate) closing: &'a Closing,
    pub(crate) trouble: Option<Trouble>,
    pub(crate) now: Timestamp,
}

pub(crate) fn claude_list(list: &ClaudeList<'_>) -> (Scene, ListLayout) {
    let Stage {
        palette, locale, ..
    } = list.stage;
    let mut column = column_of(&list.stage);
    let gear = Area::new(
        column.right + ROW_INSET - BUTTON,
        PADDING_TOP,
        BUTTON,
        BUTTON,
    );
    icon_button(
        &mut column,
        gear,
        (GEAR, BUTTON_GLYPH),
        locale.pick("Opciones", "Options"),
        ClaudeCommand::ShowOptions,
    );
    draw_title(&mut column, "Claude", PADDING_X);
    if let Some(trouble) = list.trouble {
        note(&mut column, trouble.told_in(locale), palette.amber_text);
    }
    if *list.closing == Closing::Failed {
        note(
            &mut column,
            locale.pick(
                "No se ha podido cerrar la sesión y solo se ha quitado de la barra. Ciérrala donde la tienes abierta.",
                "The session could not be closed and was only removed from the bar. Close it where it is open.",
            ),
            palette.amber_text,
        );
    }
    if list.stage.sessions.is_empty() {
        note(
            &mut column,
            locale.pick(
                "No hay ninguna sesión abierta.",
                "There are no open sessions.",
            ),
            palette.secondary(),
        );
        draw_new_task(&mut column, locale);
        return (
            column.into_scene(WIDTH, NEW_TASK_GAP),
            ListLayout::default(),
        );
    }
    let reels = RefCell::new(Vec::new());
    let view = ListView {
        name: ListName::ClaudeSessions,
        top: column.y,
        tallest: TALLEST_LIST,
        scrolled: list.scrolled,
    };
    let layout = draw_list(&mut column, view, |rows| {
        let mut reels = reels.borrow_mut();
        reels.clear();
        list.draw_rows(rows, &mut reels);
    });
    let seen = Area::new(0.0, view.top, WIDTH, layout.in_view);
    draw_new_task(&mut column, locale);
    let mut scene = column.into_scene(WIDTH, NEW_TASK_GAP);
    scene.list = layout.scroll;
    scene.reels = reels
        .into_inner()
        .into_iter()
        .map(|reel| Reel {
            view: Some(seen),
            ..reel
        })
        .collect();
    (scene, layout)
}

impl ClaudeList<'_> {
    fn draw_rows(&self, rows: &mut Rows<'_>, reels: &mut Vec<Reel>) {
        let palette = *self.stage.palette;
        let mut title_before = String::new();
        for (index, session) in self.stage.sessions.in_order().into_iter().enumerate() {
            let mood = self.stage.sessions.mood_of(session);
            let title = group(mood, self.stage.limit_is_back.as_deref(), self.stage.locale);
            if title != title_before {
                rows.unless_hidden(|rows| {
                    rows.column.gap(GROUP_GAP);
                    let title_style = style(12.0, Weight::Semibold, palette.secondary());
                    rows.column.line(&title, title_style);
                    rows.column.gap(3.0);
                });
                title_before = title;
            }
            self.draw_session(rows, session, index, reels);
            if matches!(self.closing, Closing::Asked(id) if *id == session.id) {
                self.draw_confirmation(rows, &session.id);
            }
        }
    }

    fn draw_session(
        &self,
        rows: &mut Rows<'_>,
        session: &Session,
        index: usize,
        reels: &mut Vec<Reel>,
    ) {
        let stage = &self.stage;
        let mood = stage.sessions.mood_of(session);
        let top = rows.column.y;
        let area = row_area(&rows.column, top, ROW_HEIGHT);
        let does = activity(session, mood, stage.locale);
        let name = plainly(session.name());
        let cross = Area::new(
            area.left + area.width - ROW_INSET - BUTTON,
            top + (ROW_HEIGHT - BUTTON) / 2.0,
            BUTTON,
            BUTTON,
        );
        if rows.sees(top, ROW_HEIGHT) {
            let column = &mut rows.column;
            let text_left = if stage.settings.mascots {
                let figure_top = top + (ROW_HEIGHT - height_for(FIGURE_WIDTH)) / 2.0;
                let figure = stage.figure_of(session);
                reels.push(figure.reel(column.left, figure_top, FIGURE_WIDTH, index));
                column.left + FIGURE_WIDTH + LEAD_GAP
            } else {
                let center = Point {
                    x: column.left + DOT_LEAD / 2.0,
                    y: top + ROW_HEIGHT / 2.0,
                };
                draw_dot(&mut column.shapes, center, mood, stage.palette);
                column.left + DOT_LEAD + LEAD_GAP
            };
            self.draw_words(column, session, (&name, &does), text_left, top);
            self.draw_end(column, session, (area, cross));
        }
        let closes = match session.place {
            Place::App(_) | Place::Editor => stage
                .locale
                .pick("Quitar de la barra", "Remove from the bar"),
            Place::Terminal => stage.locale.pick("Cerrar la sesión", "Close the session"),
        };
        rows.spots.push(Spot {
            area: cross,
            name: format!("{closes}: {name}"),
            action: Action::Claude(ClaudeCommand::CloseSession(session.id.clone())),
        });
        let waiting = stage.sessions.requests.first_of(&session.id);
        rows.spots.push(Spot {
            area,
            name: format!("{name}: {does}"),
            action: Action::Claude(match waiting {
                Some(waiting) => ClaudeCommand::ShowRequest(waiting.id),
                None => ClaudeCommand::OpenSession(session.id.clone()),
            }),
        });
        rows.column.y = top + ROW_HEIGHT;
    }

    fn draw_words(
        &self,
        column: &mut Column<'_>,
        session: &Session,
        (name, does): (&str, &str),
        left: f32,
        top: f32,
    ) {
        let palette = column.palette;
        let mood = self.stage.sessions.mood_of(session);
        let name_style = style(13.0, Weight::Regular, palette.text());
        let does_style = match mood {
            Mood::Asking | Mood::WantsPermission => {
                style(12.0, Weight::Semibold, palette.amber_text)
            }
            Mood::Working => style(12.0, Weight::Regular, palette.link),
            _ => style(12.0, Weight::Regular, palette.secondary()),
        };
        let room = Some(column.right - END_WIDTH - LEAD_GAP - left);
        let heights = [
            column.measure(name, name_style).height,
            column.measure(does, does_style).height,
        ];
        column.y = top + (ROW_HEIGHT - heights[0] - heights[1]) / 2.0;
        column.text_at(name, name_style, left, room);
        column.gap(heights[0]);
        column.text_at(does, does_style, left, room);
    }

    /// Where it is gives its place to the cross in the row the user is on.
    fn draw_end(&self, column: &mut Column<'_>, session: &Session, (row, cross): (Area, Area)) {
        let palette = column.palette;
        let mood = self.stage.sessions.mood_of(session);
        let worked = (mood == Mood::Working).then(|| self.now.elapsed_since(session.since));
        let quiet = style(12.0, Weight::Regular, palette.secondary());
        let lines = [plainly(session.folder()), place(&session.place, worked)];
        let heights = lines
            .each_ref()
            .map(|line| column.measure(line, quiet).height);
        let still = column.aside(|column| {
            column.y = row.top + (ROW_HEIGHT - heights[0] - heights[1]) / 2.0;
            for (line, height) in lines.iter().zip(heights) {
                let width = column.measure(line, quiet).width.min(END_WIDTH);
                column.text_at(line, quiet, column.right - width, Some(width.ceil()));
                column.gap(height);
            }
        });
        let with_cross = column.aside(|column| {
            draw_button(column, cross, |column, color| {
                glyph_of(column, CROSS, CROSS_GLYPH, cross, color);
            });
        });
        column.shapes.push(Shape::Reacting {
            row,
            focused: with_cross.clone(),
            hovered: with_cross,
            still,
        });
    }

    fn draw_confirmation(&self, rows: &mut Rows<'_>, session: &SessionId) {
        let locale = self.stage.locale;
        let top = rows.column.y;
        let answers = [
            (
                locale.pick("Cerrar", "Close"),
                ClaudeCommand::CloseWhileItWorks(session.clone()),
                Some(CLOSES),
            ),
            (locale.pick("No", "No"), ClaudeCommand::KeepOpen, None),
        ];
        let column = &mut rows.column;
        let palette = column.palette;
        let mut right = column.right;
        for (text, command, fill) in answers {
            let color = fill.map_or_else(|| palette.text(), |_| Color::white(u8::MAX));
            let text_style = style(13.0, Weight::Regular, color);
            let size = column.measure(text, text_style);
            let width = size.width + ANSWER_PADDING * 2.0;
            let area = Area::new(
                right - width,
                top + (CONFIRM_HEIGHT - ANSWER_HEIGHT) / 2.0,
                width,
                ANSWER_HEIGHT,
            );
            let fill = fill.unwrap_or_else(|| palette.ink(CHOICE_ALPHA));
            column.fill(area, corners::ROW, fill);
            column.y = area.top + (ANSWER_HEIGHT - size.height) / 2.0;
            column.text_at(text, text_style, area.left + ANSWER_PADDING, None);
            rows.spots.push(Spot {
                area,
                name: text.to_owned(),
                action: Action::Claude(command),
            });
            right = area.left - NOTE_GAP;
        }
        let question = locale.pick("Está trabajando. ¿La cierro?", "It is working. Close it?");
        let question_style = style(13.0, Weight::Regular, palette.label());
        let height = column.measure(question, question_style).height;
        column.y = top + (CONFIRM_HEIGHT - height) / 2.0;
        let room = Some(right - column.left);
        column.text_at(question, question_style, column.left, room);
        column.y = top + CONFIRM_HEIGHT;
    }
}

fn draw_new_task(column: &mut Column<'_>, locale: Locale) {
    column.gap(NEW_TASK_GAP);
    column.divider();
    column.gap(NEW_TASK_GAP);
    let top = column.y;
    let palette = column.palette;
    let area = row_area(column, top, NEW_TASK_HEIGHT);
    let glyph = Area::new(column.left, top, BUTTON_GLYPH, NEW_TASK_HEIGHT);
    glyph_of(column, ADD, BUTTON_GLYPH, glyph, palette.secondary());
    let name = locale.pick("Nueva tarea para Claude", "New task for Claude");
    let name_style = style(13.0, Weight::Regular, palette.text());
    let height = column.measure(name, name_style).height;
    column.y = top + (NEW_TASK_HEIGHT - height) / 2.0;
    let left = column.left + BUTTON_GLYPH + LEAD_GAP;
    column.text_at(name, name_style, left, None);
    let show = Action::Claude(ClaudeCommand::ShowNewTask);
    named_hit(column, area, name.to_owned(), show);
    column.y = top + NEW_TASK_HEIGHT;
}

pub(crate) fn column_of<'a>(stage: &Stage<'a>) -> Column<'a> {
    Column::new(stage.metrics, stage.palette, WIDTH, PADDING_X, PADDING_TOP)
}

pub(crate) fn draw_title_with_back(column: &mut Column<'_>, title: &str, locale: Locale) {
    let back = Area::new(PADDING_X - ROW_INSET, PADDING_TOP, BUTTON, BUTTON);
    icon_button(
        column,
        back,
        (BACK, BUTTON_GLYPH),
        locale.pick("Volver", "Back"),
        ClaudeCommand::ShowList,
    );
    draw_title(column, title, back.left + BUTTON + ROW_INSET);
}

pub(crate) fn claude_options(stage: &Stage<'_>) -> Scene {
    let locale = stage.locale;
    let mut column = column_of(stage);
    draw_title_with_back(&mut column, locale.pick("Opciones", "Options"), locale);
    column.gap(NOTE_GAP);
    let mut reels = Vec::new();
    if stage.settings.mascots {
        draw_mascots(&mut column, stage, &mut reels);
        draw_looks(&mut column, stage);
    }
    for (option, title, detail) in options(stage) {
        draw_option(
            &mut column,
            stage.settings.has(option),
            title,
            detail,
            option,
        );
    }
    let mut scene = column.into_scene(WIDTH, PADDING_BOTTOM);
    scene.reels = reels;
    scene
}

fn options(stage: &Stage<'_>) -> Vec<(ClaudeOption, &'static str, &'static str)> {
    let pick = |spanish, english| stage.locale.pick(spanish, english);
    let mascots = (
        ClaudeOption::Mascots,
        pick("Mascotas", "Mascots"),
        pick(
            "Si las quitas, cada sesión es un punto de color",
            "Without them each session is a colored dot",
        ),
    );
    let motion = (
        ClaudeOption::Motion,
        pick("Animaciones", "Animations"),
        pick(
            "Sin ellas solo cambian de postura",
            "Without them they only change their pose",
        ),
    );
    let cards = (
        ClaudeOption::Cards,
        pick("Abrir la tarjeta", "Open the card"),
        if stage.settings.mascots {
            pick(
                "Si no, la mascota levanta el bocadillo y espera",
                "If not, the mascot shows a bubble and waits",
            )
        } else {
            pick(
                "Si no, el punto se pone amarillo y espera",
                "If not, the dot turns yellow and waits",
            )
        },
    );
    let finish = (
        ClaudeOption::FinishCards,
        pick("Avisar al terminar", "Tell me when it finishes"),
        pick(
            "Con el principio de la respuesta",
            "With the beginning of the answer",
        ),
    );
    [
        Some(mascots),
        stage.settings.mascots.then_some(motion),
        Some(cards),
        Some(finish),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn draw_mascots(column: &mut Column<'_>, stage: &Stage<'_>, reels: &mut Vec<Reel>) {
    let palette = column.palette;
    let top = column.y;
    let gaps = f32::from(u8::try_from(Mascot::ALL.len() - 1).unwrap_or(1));
    let step = (column.width() - PICK_WIDTH) / gaps;
    let mut left = column.left;
    for (index, mascot) in Mascot::ALL.into_iter().enumerate() {
        let is_chosen = mascot == stage.settings.mascot;
        let area = Area::new(left, top, PICK_WIDTH, PICK_HEIGHT);
        if is_chosen {
            column.shapes.push(Shape::Outline {
                area,
                radius: corners::CARD,
                stroke: PICK_OUTLINE,
                color: palette.mint,
            });
        }
        let figure = Figure {
            mascot,
            look: stage
                .settings
                .look
                .filter(|_| is_chosen)
                .unwrap_or_default(),
            mood: Mood::Working,
            moves: stage.settings.motion,
        };
        let height = height_for(PICK_WIDTH);
        reels.push(figure.reel(left, top + (PICK_HEIGHT - height) / 2.0, PICK_WIDTH, index));
        checked_hit(
            column,
            area,
            mascot_name(mascot, stage.locale),
            is_chosen,
            ClaudeCommand::ChooseMascot(mascot),
        );
        left += step;
    }
    column.y = top + PICK_HEIGHT;
    column.gap(NOTE_GAP);
}

fn draw_looks(column: &mut Column<'_>, stage: &Stage<'_>) {
    let locale = stage.locale;
    let mascot = stage.settings.mascot;
    let has_types = look_name(mascot, 0, locale).is_some();
    let title = if has_types {
        locale.pick("Tipo", "Type")
    } else {
        locale.pick("Color", "Color")
    };
    let each_its_own = locale.pick("Uno por proyecto", "One per project");
    let chosen = match stage.settings.look {
        None => each_its_own.to_owned(),
        Some(look) => look_name(mascot, look, locale).map_or_else(
            || {
                locale
                    .pick("El mismo en todas", "The same in all")
                    .to_owned()
            },
            |name| match locale.language {
                Language::Spanish => format!("{name} en todas"),
                Language::English => format!("{name} in all"),
            },
        ),
    };
    let top = column.y;
    draw_two_lines(column, title, &chosen, top);
    let mut left = column.right - SWATCH;
    let middle = top + OPTION_HEIGHT / 2.0;
    for look in (0..mascot.looks()).rev().map(Some).chain([None]) {
        let center = Point {
            x: left + SWATCH / 2.0,
            y: middle,
        };
        match look {
            Some(look) => column.shapes.push(Shape::Circle {
                center,
                radius: SWATCH / 2.0,
                fill: color_of(mascot, look),
            }),
            None => draw_every_color(column, center, mascot),
        }
        let is_chosen = stage.settings.look == look;
        let ring = if is_chosen {
            column.palette.mint
        } else {
            column.palette.ink(70)
        };
        column.shapes.push(Shape::CircleOutline {
            center,
            radius: SWATCH / 2.0 + if is_chosen { SWATCH_RING } else { 0.0 },
            stroke: if is_chosen { SWATCH_RING } else { 1.0 },
            color: ring,
        });
        let name = match look {
            None => each_its_own.to_owned(),
            Some(look) => look_name(mascot, look, locale)
                .map_or_else(|| format!("Color {}", look + 1), str::to_owned),
        };
        let area = Area::new(
            left - SWATCH_GAP / 2.0,
            middle - f32::midpoint(SWATCH, SWATCH_GAP),
            SWATCH + SWATCH_GAP,
            SWATCH + SWATCH_GAP,
        );
        checked_hit(
            column,
            area,
            &name,
            is_chosen,
            ClaudeCommand::ChooseLook(look),
        );
        left -= SWATCH + SWATCH_GAP;
    }
    column.y = top + OPTION_HEIGHT;
}

/// A circle with a slice of each color.
fn draw_every_color(column: &mut Column<'_>, center: Point, mascot: Mascot) {
    let looks = f32::from(u8::try_from(mascot.looks()).unwrap_or(1));
    let slice = TAU / looks;
    let mut from = -TAU / 4.0;
    for look in 0..mascot.looks() {
        let edge = (0..=SLICE_STEPS).map(|step| {
            let angle = from + slice * f32::from(step) / f32::from(SLICE_STEPS);
            Point {
                x: center.x + angle.cos() * SWATCH / 2.0,
                y: center.y + angle.sin() * SWATCH / 2.0,
            }
        });
        column.shapes.push(Shape::Polygon {
            points: std::iter::once(center).chain(edge).collect(),
            fill: color_of(mascot, look),
        });
        from += slice;
    }
}

fn draw_option(
    column: &mut Column<'_>,
    is_on: bool,
    title: &str,
    detail: &str,
    option: ClaudeOption,
) {
    let top = column.y;
    draw_two_lines(column, title, detail, top);
    draw_switch(column, is_on, top, OPTION_HEIGHT);
    let area = row_area(column, top, OPTION_HEIGHT);
    checked_hit(
        column,
        area,
        &format!("{title}. {detail}"),
        is_on,
        ClaudeCommand::Switch(option),
    );
    column.y = top + OPTION_HEIGHT;
}

fn draw_two_lines(column: &mut Column<'_>, title: &str, detail: &str, top: f32) {
    let left = column.left;
    draw_two_lines_in(column, (title, detail), (left, None), (top, OPTION_HEIGHT));
}

pub(crate) fn draw_two_lines_in(
    column: &mut Column<'_>,
    (title, detail): (&str, &str),
    (left, room): (f32, Option<f32>),
    (top, height): (f32, f32),
) {
    let palette = column.palette;
    let title_style = style(13.0, Weight::Regular, palette.label());
    let detail_style = style(12.0, Weight::Regular, palette.secondary());
    let heights = [
        column.measure(title, title_style).height,
        column.measure(detail, detail_style).height,
    ];
    column.y = top + (height - heights[0] - heights[1]) / 2.0;
    column.text_at(title, title_style, left, room);
    column.gap(heights[0]);
    column.text_at(detail, detail_style, left, room);
}

pub(crate) fn checked_hit(
    column: &mut Column<'_>,
    area: Area,
    name: &str,
    checked: bool,
    command: ClaudeCommand,
) {
    named_hit(column, area, name.to_owned(), Action::Claude(command));
    if let Some(Label { checked: known, .. }) = column.labels.last_mut() {
        *known = Some(checked);
    }
}

fn draw_title(column: &mut Column<'_>, title: &str, left: f32) {
    let title_style = style(16.0, Weight::Semibold, column.palette.text());
    let height = column.measure(title, title_style).height;
    column.y = PADDING_TOP + (BUTTON - height) / 2.0;
    column.text_at(title, title_style, left, None);
    column.y = PADDING_TOP + TITLE_HEIGHT;
}

pub(crate) fn icon_button(
    column: &mut Column<'_>,
    area: Area,
    (glyph, size): (char, f32),
    name: &str,
    command: ClaudeCommand,
) {
    draw_button(column, area, |column, color| {
        glyph_of(column, glyph, size, area, color);
    });
    named_hit(column, area, name.to_owned(), Action::Claude(command));
}

fn note(column: &mut Column<'_>, text: &str, color: Color) {
    let text_style = style(13.0, Weight::Regular, color);
    let width_of = |text: &str| column.measure(text, text_style).width;
    let lines = wrapped(text, column.width(), width_of);
    column.gap(NOTE_GAP);
    for line in lines {
        column.line(&line, text_style);
    }
    column.gap(NOTE_GAP);
}

#[cfg(test)]
mod tests {
    use refined_windows_core::claude::{News, RequestId};
    use refined_windows_core::claude_sessions::Sessions;
    use refined_windows_core::scene::TextMetrics;

    use super::*;
    use crate::claude_view::tests::{NOW, all_texts, command, finished, report, works};
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::settings::ClaudeSettings;
    use crate::theme::Palette;

    const PALETTE: Palette = Palette::dark();

    const fn stage<'a>(
        sessions: &'a Sessions,
        settings: &'a ClaudeSettings,
        locale: Locale,
    ) -> Stage<'a> {
        Stage {
            sessions,
            settings,
            limit_is_back: None,
            palette: &PALETTE,
            metrics: &FixedWidthText,
            locale,
        }
    }

    fn list_of(sessions: &Sessions, scrolled: f32) -> (Scene, ListLayout) {
        claude_list(&ClaudeList {
            stage: stage(sessions, &ClaudeSettings::default(), SPANISH),
            scrolled,
            closing: &Closing::No,
            trouble: None,
            now: NOW,
        })
    }

    #[test]
    fn the_sessions_come_in_groups_with_the_ones_that_wait_first() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", News::Started));
        sessions.hear(report("b", works()));
        sessions.hear(report("c", finished()));
        sessions.ask(RequestId(1), report("d", works()), command("npm test"));
        let shown = all_texts(&list_of(&sessions, 0.0).0.shapes);
        let place = |text: &str| shown.iter().position(|line| line == text).expect(text);
        let titles = ["Te esperan", "Han terminado", "Trabajando", "En reposo"].map(place);
        assert!(titles.is_sorted(), "{shown:?}");
    }

    #[test]
    fn a_click_opens_what_a_session_asks_or_the_session() {
        let mut sessions = Sessions::default();
        sessions.hear(report("a", works()));
        sessions.ask(RequestId(1), report("b", works()), command("npm test"));
        let (scene, _) = list_of(&sessions, 0.0);
        let has = |command: ClaudeCommand| {
            let wanted = Action::Claude(command);
            scene.hits.iter().any(|hit| hit.action == wanted)
        };
        assert!(has(ClaudeCommand::ShowRequest(RequestId(1))));
        assert!(has(ClaudeCommand::OpenSession(SessionId::new("a"))));
        assert!(has(ClaudeCommand::CloseSession(SessionId::new("b"))));
    }

    #[test]
    fn a_new_task_can_start_with_and_without_sessions() {
        let mut sessions = Sessions::default();
        for _ in 0..2 {
            let (scene, _) = list_of(&sessions, 0.0);
            let show = Action::Claude(ClaudeCommand::ShowNewTask);
            assert!(scene.hits.iter().any(|hit| hit.action == show));
            sessions.hear(report("a", works()));
        }
    }

    #[test]
    fn many_sessions_scroll_and_their_mascots_stay_in_the_list() {
        let mut sessions = Sessions::default();
        for index in 0..20 {
            sessions.hear(report(&format!("s{index}"), works()));
        }
        let (scene, layout) = list_of(&sessions, 300.0);
        assert!((layout.in_view - TALLEST_LIST).abs() < 0.01);
        let list = scene.list.expect("it scrolls");
        assert!(scene.reels.iter().all(|reel| reel.view == Some(list.view)));
    }

    #[test]
    fn the_options_have_a_name_and_say_which_ones_are_on() {
        let sessions = Sessions::default();
        for locale in [SPANISH, ENGLISH] {
            for mascot in Mascot::ALL {
                let settings = ClaudeSettings {
                    mascot,
                    look: Some(1),
                    ..ClaudeSettings::default()
                };
                let scene = claude_options(&stage(&sessions, &settings, locale));
                for hit in &scene.hits {
                    let mut labels = scene.labels.iter();
                    assert!(labels.any(|label| label.area == hit.area), "{hit:?}");
                }
                let checked = |label: &&Label| label.checked == Some(true);
                assert_eq!(scene.labels.iter().filter(checked).count(), 6);
            }
        }
    }

    #[test]
    fn a_long_note_is_read_whole() {
        let sessions = Sessions::default();
        for (trouble, closing) in [
            (Some(Trouble::Listening), Closing::No),
            (None, Closing::Failed),
        ] {
            let (scene, _) = claude_list(&ClaudeList {
                stage: stage(&sessions, &ClaudeSettings::default(), SPANISH),
                scrolled: 0.0,
                closing: &closing,
                trouble,
                now: NOW,
            });
            let too_wide = |shape: &&Shape| {
                matches!(shape, Shape::Text { text, style, max_width: Some(room), .. }
                    if FixedWidthText.measure(text, *style).width > *room)
            };
            assert_eq!(scene.shapes.iter().find(too_wide), None);
        }
    }

    #[test]
    fn without_mascots_there_is_none_to_choose() {
        let settings = ClaudeSettings {
            mascots: false,
            ..ClaudeSettings::default()
        };
        let sessions = Sessions::default();
        let scene = claude_options(&stage(&sessions, &settings, SPANISH));
        assert_eq!(scene.reels, []);
        let chooses =
            |action: &Action| matches!(action, Action::Claude(ClaudeCommand::ChooseMascot(_)));
        assert!(!scene.hits.iter().any(|hit| chooses(&hit.action)));
    }
}
