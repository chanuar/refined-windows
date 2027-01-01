use refined_windows_core::accessibility::Label;
use refined_windows_core::claude::{
    ClaudeCommand, Neighbor, Permission, Question, Request, RequestId, plainly,
};
use refined_windows_core::claude_requests::Waiting;
use refined_windows_core::claude_sessions::Session;
use refined_windows_core::corners;
use refined_windows_core::scene::{Action, Area, Color, Point, Scene, TextStyle, Weight};
use refined_windows_shell::PillView;

use crate::card_scenes::{longest_beginning, wrapped};
use crate::claude_panel::icon_button;
use crate::claude_pill::{Stage, draw_dot};
use crate::claude_words::activity;
use crate::clipboard_scenes::glyph_of;
use crate::language::Language;
use crate::mascot::height_for;
use crate::panel_scenes::Column;
use crate::text_box::named_hit;
use crate::theme::{code_style, style};

const WIDTH: f32 = 380.0;
const PADDING_X: f32 = 18.0;
const PADDING_TOP: f32 = 10.0;
const PADDING_BOTTOM: f32 = 10.0;
const HEADER_HEIGHT: f32 = 32.0;
const HEADER_BUTTON: f32 = 28.0;
const HEADER_GLYPH: f32 = 11.0;
const DOT_ROOM: f32 = 18.0;
const FIGURE_WIDTH: f32 = 118.0;
const FIGURE_RIGHT: f32 = 44.0;
/// Of its height, where its feet are.
const FEET: f32 = 150.0 / 164.0;
const FEET_SINK: f32 = 1.0;
const TEXT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 20.0;
const CHOICE_PADDING: f32 = 12.0;
const CHOICE_PADDING_Y: f32 = 8.0;
const CHOICE_GAP: f32 = 6.0;
const MARK_WIDTH: f32 = 24.0;
const MARK_GLYPH: f32 = 14.0;
const FILL_ALPHA: u8 = 22;
const CODE_SIZE: f32 = 12.0;
const CODE_LINE: f32 = 18.0;
const CODE_PADDING: f32 = 10.0;
const CODE_ALPHA: u8 = 16;
const MOST_CODE_LINES: usize = 14;
const BUTTON_HEIGHT: f32 = 36.0;
const LINK_HEIGHT: f32 = 34.0;
const GAP: f32 = 8.0;
const ANSWER_LINES: usize = 4;
const TAB: &str = "    ";

const PREVIOUS: char = '\u{E76B}';
const NEXT: char = '\u{E76C}';
const MINIMIZE: char = '\u{E921}';
const CLOSE: char = '\u{E711}';
const TICKED: char = '\u{E73A}';
const NOT_TICKED: char = '\u{E739}';

/// What a session asks for. What does not fit in `room` is only answered in Claude.
pub(crate) fn request_card(
    stage: &Stage<'_>,
    session: &Session,
    (place, waiting): (usize, &Waiting),
    room: f32,
) -> PillView {
    let queue = (place + 1, stage.sessions.requests.len());
    let whole = draw_request(stage, session, waiting, queue, true);
    let fits = whole.scene.size.height + whole.scene.rises() <= room;
    if fits {
        return whole;
    }
    draw_request(stage, session, waiting, queue, false)
}

fn draw_request(
    stage: &Stage<'_>,
    session: &Session,
    waiting: &Waiting,
    queue: (usize, usize),
    is_whole: bool,
) -> PillView {
    let mut card = Card::start(stage, session);
    card.header(Some(queue));
    match &waiting.request {
        Request::Questions(questions) => match waiting.question() {
            Some((number, question, chosen)) if is_whole => {
                card.question(waiting.id, (number + 1, questions.len()), question, chosen);
            }
            _ => card.words(stage.locale.pick(
                "Su pregunta no cabe aquí entera.",
                "Its question does not fit here.",
            )),
        },
        Request::Permission(permission) => card.permission(waiting.id, permission, is_whole),
    }
    let goes = match &waiting.request {
        Request::Permission(Permission::FollowPlan) => stage
            .locale
            .pick("Ver el plan en Claude", "See the plan in Claude"),
        _ => stage.locale.pick("Contestar en Claude", "Answer in Claude"),
    };
    card.link(goes, ClaudeCommand::AnswerInClaude(waiting.id));
    card.finish()
}

pub(crate) fn finish_card(stage: &Stage<'_>, session: &Session) -> PillView {
    let mut card = Card::start(stage, session);
    card.header(None);
    if session.answer.trim().is_empty() {
        card.words(stage.locale.pick("Ha terminado.", "It has finished."));
    } else {
        card.answer(&plainly(&session.answer));
    }
    card.link(
        stage.locale.pick("Abrir la sesión", "Open the session"),
        ClaudeCommand::OpenSession(session.id.clone()),
    );
    card.finish()
}

struct Card<'a> {
    stage: &'a Stage<'a>,
    session: &'a Session,
    column: Column<'a>,
}

impl<'a> Card<'a> {
    fn start(stage: &'a Stage<'a>, session: &'a Session) -> Self {
        Self {
            stage,
            session,
            column: Column::new(stage.metrics, stage.palette, WIDTH, PADDING_X, PADDING_TOP),
        }
    }

    fn finish(self) -> PillView {
        let mood = self.stage.sessions.mood_of(self.session);
        let mut scene: Scene = self.column.into_scene(WIDTH, PADDING_BOTTOM);
        if self.stage.settings.mascots {
            let top = FEET_SINK - height_for(FIGURE_WIDTH) * FEET;
            let left = WIDTH - FIGURE_RIGHT - FIGURE_WIDTH;
            let figure = self.stage.figure_of(self.session);
            scene.reels.push(figure.reel(left, top, FIGURE_WIDTH, 0));
        }
        PillView {
            scene,
            name: format!(
                "{}: {}",
                plainly(self.session.name()),
                activity(self.session, mood, self.stage.locale)
            ),
        }
    }

    fn header(&mut self, queue: Option<(usize, usize)>) {
        let locale = self.stage.locale;
        let palette = self.column.palette;
        let top = self.column.y;
        let button = |right: f32| {
            Area::new(
                right - HEADER_BUTTON,
                top + (HEADER_HEIGHT - HEADER_BUTTON) / 2.0,
                HEADER_BUTTON,
                HEADER_BUTTON,
            )
        };
        let last = button(WIDTH - PADDING_X + 6.0);
        let (glyph, name) = if queue.is_some() {
            (MINIMIZE, locale.pick("Minimizar", "Minimize"))
        } else {
            (CLOSE, locale.pick("Cerrar", "Close"))
        };
        icon_button(
            &mut self.column,
            last,
            (glyph, HEADER_GLYPH),
            name,
            ClaudeCommand::HideCard,
        );
        let mut right = last.left;
        if let Some((place, count)) = queue.filter(|(_, count)| *count > 1) {
            let next = button(right);
            let text = format!("{place} {} {count}", locale.pick("de", "of"));
            let text_style = style(12.0, Weight::Semibold, palette.amber_text);
            let size = self.column.measure(&text, text_style);
            let left = next.left - size.width;
            self.column.y = top + (HEADER_HEIGHT - size.height) / 2.0;
            self.column.text_at(&text, text_style, left, None);
            let previous = button(left);
            for (area, glyph, name, neighbor) in [
                (
                    previous,
                    PREVIOUS,
                    locale.pick("Anterior", "Previous"),
                    Neighbor::Previous,
                ),
                (next, NEXT, locale.pick("Siguiente", "Next"), Neighbor::Next),
            ] {
                let command = ClaudeCommand::ShowNeighbor(neighbor);
                icon_button(&mut self.column, area, (glyph, HEADER_GLYPH), name, command);
            }
            right = previous.left;
        }
        self.title(top, right - GAP);
        self.column.y = top + HEADER_HEIGHT;
    }

    fn title(&mut self, top: f32, right: f32) {
        let palette = self.column.palette;
        let mut left = self.column.left;
        if !self.stage.settings.mascots {
            let center = Point {
                x: left + DOT_ROOM / 2.0 - 2.0,
                y: top + HEADER_HEIGHT / 2.0,
            };
            let mood = self.stage.sessions.mood_of(self.session);
            draw_dot(&mut self.column.shapes, center, mood, self.stage.palette);
            left += DOT_ROOM;
        }
        let name = plainly(self.session.name());
        let folder = plainly(self.session.folder());
        let name_style = style(12.0, Weight::Semibold, palette.text());
        let folder_style = style(12.0, Weight::Regular, palette.secondary());
        let folder = format!(" · {folder}");
        let size = self.column.measure(&name, name_style);
        let folder_width = self.column.measure(&folder, folder_style).width;
        let room = right - left;
        let shows_folder = folder_width < room / 2.0;
        let room = if shows_folder {
            room - folder_width
        } else {
            room
        };
        self.column.y = top + (HEADER_HEIGHT - size.height) / 2.0;
        self.column.text_at(&name, name_style, left, Some(room));
        if shows_folder {
            let after = left + size.width.min(room);
            self.column.text_at(&folder, folder_style, after, None);
        }
    }

    fn words(&mut self, text: &str) {
        let text_style = style(TEXT_SIZE, Weight::Regular, self.column.palette.text());
        let lines = self.fold(text, text_style, self.column.width());
        self.lines(&lines, text_style);
        self.column.gap(GAP);
    }

    fn answer(&mut self, text: &str) {
        let text_style = style(TEXT_SIZE, Weight::Regular, self.column.palette.text());
        let mut lines = self.fold(text, text_style, self.column.width());
        if lines.len() > ANSWER_LINES {
            lines.truncate(ANSWER_LINES);
            if let Some(last) = lines.last_mut() {
                last.push('…');
            }
        }
        self.lines(&lines, text_style);
        self.column.gap(GAP);
    }

    fn fold(&self, text: &str, text_style: TextStyle, room: f32) -> Vec<String> {
        let width_of = |text: &str| self.column.measure(text, text_style).width;
        text.lines()
            .flat_map(|line| wrapped(line, room, width_of))
            .flat_map(|line| cut(&line, room, width_of).collect::<Vec<_>>())
            .collect()
    }

    fn lines(&mut self, lines: &[String], text_style: TextStyle) {
        for line in lines {
            self.column
                .text_at(line, text_style, self.column.left, None);
            self.column.gap(LINE_HEIGHT);
        }
    }

    fn question(
        &mut self,
        id: RequestId,
        (number, count): (usize, usize),
        question: &Question,
        chosen: &[usize],
    ) {
        let locale = self.stage.locale;
        let palette = self.column.palette;
        if count > 1 {
            let place = match locale.language {
                Language::Spanish => format!("Pregunta {number} de {count}"),
                Language::English => format!("Question {number} of {count}"),
            };
            let small = style(12.0, Weight::Regular, palette.secondary());
            self.column.line(&place, small);
        }
        self.words(&plainly(&question.text));
        for (index, choice) in question.choices.iter().enumerate() {
            let is_chosen = chosen.contains(&index);
            let mark = question.takes_several.then_some(is_chosen);
            self.choice(
                (&plainly(&choice.label), &plainly(&choice.description)),
                mark,
                ClaudeCommand::Choose(id, index),
            );
            self.column.gap(CHOICE_GAP);
        }
        if question.takes_several {
            let text = if number < count {
                locale.pick("Siguiente", "Next")
            } else {
                locale.pick("Enviar", "Send")
            };
            self.column.gap(CHOICE_GAP);
            let area = Area::new(
                self.column.left,
                self.column.y,
                self.column.width(),
                BUTTON_HEIGHT,
            );
            let command = ClaudeCommand::SendChoices(id);
            self.button(area, text, !chosen.is_empty(), command);
            self.column.y = area.top + BUTTON_HEIGHT;
        }
    }

    fn choice(
        &mut self,
        (label, detail): (&str, &str),
        mark: Option<bool>,
        command: ClaudeCommand,
    ) {
        let palette = self.column.palette;
        let label_style = style(13.0, Weight::Regular, palette.text());
        let detail_style = style(12.0, Weight::Regular, palette.secondary());
        let left = self.column.left + CHOICE_PADDING + mark.map_or(0.0, |_| MARK_WIDTH);
        let room = self.column.right - CHOICE_PADDING - left;
        let label_lines = self.fold(label, label_style, room);
        let detail_lines = self.fold(detail, detail_style, room);
        let label_height = self.column.measure("X", label_style).height;
        let detail_height = self.column.measure("X", detail_style).height;
        let top = self.column.y;
        let count = |lines: &[String]| f32::from(u16::try_from(lines.len()).unwrap_or(u16::MAX));
        let height = CHOICE_PADDING_Y * 2.0
            + count(&label_lines) * label_height
            + count(&detail_lines) * detail_height;
        let area = Area::new(self.column.left, top, self.column.width(), height);
        self.column
            .fill(area, corners::CARD, palette.ink(FILL_ALPHA));
        if let Some(is_ticked) = mark {
            let glyph = if is_ticked { TICKED } else { NOT_TICKED };
            let color = if is_ticked {
                palette.mint
            } else {
                palette.secondary()
            };
            let place = Area::new(area.left + CHOICE_PADDING - 4.0, top, MARK_WIDTH, height);
            glyph_of(&mut self.column, glyph, MARK_GLYPH, place, color);
        }
        self.column.y = top + CHOICE_PADDING_Y;
        for (lines, text_style, height) in [
            (&label_lines, label_style, label_height),
            (&detail_lines, detail_style, detail_height),
        ] {
            for line in lines {
                self.column.text_at(line, text_style, left, None);
                self.column.gap(height);
            }
        }
        self.column.y = top + height;
        let name = if detail.is_empty() {
            label.to_owned()
        } else {
            format!("{label}. {detail}")
        };
        named_hit(&mut self.column, area, name, Action::Claude(command));
        if let Some(Label { checked, .. }) = self.column.labels.last_mut() {
            *checked = mark;
        }
    }

    /// Nothing is allowed here without seeing all of it.
    fn permission(&mut self, id: RequestId, permission: &Permission, is_whole: bool) {
        let locale = self.stage.locale;
        let pick = |spanish: &'static str, english: &'static str| locale.pick(spanish, english);
        let (title, detail) = match permission {
            Permission::RunCommand {
                command,
                leaves_the_sandbox: false,
            } => (
                pick(
                    "Quiere ejecutar este comando:",
                    "It wants to run this command:",
                )
                .to_owned(),
                command,
            ),
            Permission::RunCommand {
                command,
                leaves_the_sandbox: true,
            } => (
                pick(
                    "Quiere ejecutar este comando sin la protección del sandbox:",
                    "It wants to run this command without the protection of the sandbox:",
                )
                .to_owned(),
                command,
            ),
            Permission::ChangeFile(path) => (
                pick(
                    "Quiere cambiar este archivo:",
                    "It wants to change this file:",
                )
                .to_owned(),
                path,
            ),
            Permission::ReadFile(path) => (
                pick("Quiere leer este archivo:", "It wants to read this file:").to_owned(),
                path,
            ),
            Permission::Visit(address) => (
                pick("Quiere abrir esta página:", "It wants to open this page:").to_owned(),
                address,
            ),
            Permission::UseTool { name, input } => (
                format!(
                    "{} {}:",
                    pick("Quiere usar", "It wants to use"),
                    plainly(name)
                ),
                input,
            ),
            Permission::FollowPlan => {
                return self.words(pick(
                    "Tiene un plan y espera tu visto bueno.",
                    "It has a plan and waits for your approval.",
                ));
            }
        };
        self.words(&title);
        let lines = self.code_lines(&plainly(detail));
        if !is_whole || lines.len() > MOST_CODE_LINES {
            let quiet = style(13.0, Weight::Regular, self.column.palette.secondary());
            let why = pick(
                "Es demasiado largo para verlo entero aquí.",
                "It is too long to see all of it here.",
            );
            self.column.line(why, quiet);
            return self.column.gap(GAP);
        }
        if !lines.is_empty() {
            self.code(&lines);
        }
        if matches!(permission, Permission::ChangeFile(_)) {
            let quiet = style(12.0, Weight::Regular, self.column.palette.secondary());
            let where_to_see = pick("El cambio se ve en Claude.", "Claude shows the change.");
            self.column.line(where_to_see, quiet);
            self.column.gap(GAP);
        }
        self.answers(id);
    }

    fn answers(&mut self, id: RequestId) {
        let locale = self.stage.locale;
        let width = (self.column.width() - GAP) / 2.0;
        let deny = Area::new(self.column.left, self.column.y, width, BUTTON_HEIGHT);
        let allow = Area {
            left: deny.left + width + GAP,
            ..deny
        };
        let no = locale.pick("Denegar", "Deny");
        let yes = locale.pick("Permitir esta vez", "Allow this time");
        self.button(deny, no, false, ClaudeCommand::Deny(id));
        self.button(allow, yes, true, ClaudeCommand::Allow(id));
        self.column.y = deny.top + BUTTON_HEIGHT;
        self.column.gap(CHOICE_GAP);
    }

    /// One more than what fits on the card at most.
    fn code_lines(&self, text: &str) -> Vec<String> {
        let code = code_style(CODE_SIZE, self.column.palette.text());
        let room = self.column.width() - CODE_PADDING * 2.0;
        let width_of = |text: &str| self.column.measure(text, code).width;
        text.lines()
            .map(|line| line.replace('\t', TAB))
            .flat_map(|line| {
                let parts = cut(&line, room, width_of);
                parts.take(MOST_CODE_LINES + 1).collect::<Vec<_>>()
            })
            .take(MOST_CODE_LINES + 1)
            .collect()
    }

    fn code(&mut self, lines: &[String]) {
        let palette = self.column.palette;
        let count = f32::from(u16::try_from(lines.len()).unwrap_or(u16::MAX));
        let top = self.column.y;
        let area = Area::new(
            self.column.left,
            top,
            self.column.width(),
            count * CODE_LINE + CODE_PADDING * 2.0,
        );
        self.column
            .fill(area, corners::ROW, palette.ink(CODE_ALPHA));
        self.column.y = top + CODE_PADDING;
        let code = code_style(CODE_SIZE, palette.text());
        for line in lines {
            self.column
                .text_at(line, code, area.left + CODE_PADDING, None);
            self.column.gap(CODE_LINE);
        }
        self.column.y = area.top + area.height + GAP + 2.0;
    }

    fn button(&mut self, area: Area, text: &str, is_main: bool, command: ClaudeCommand) {
        let palette = self.column.palette;
        let (fill, color, weight): (Color, Color, Weight) = if is_main {
            (palette.mint, palette.on_accent, Weight::Semibold)
        } else {
            (palette.ink(FILL_ALPHA), palette.text(), Weight::Regular)
        };
        self.column.fill(area, corners::CARD, fill);
        let text_style = style(13.0, weight, color);
        let size = self.column.measure(text, text_style);
        self.column.y = area.top + (area.height - size.height) / 2.0;
        let left = area.left + (area.width - size.width) / 2.0;
        self.column.text_at(text, text_style, left, None);
        named_hit(
            &mut self.column,
            area,
            text.to_owned(),
            Action::Claude(command),
        );
    }

    fn link(&mut self, text: &str, command: ClaudeCommand) {
        let text_style = style(13.0, Weight::Regular, self.column.palette.link);
        let size = self.column.measure(text, text_style);
        let area = Area::new(
            self.column.left - GAP,
            self.column.y,
            size.width + GAP * 2.0,
            LINK_HEIGHT - 4.0,
        );
        self.column.y = area.top + (area.height - size.height) / 2.0;
        self.column
            .text_at(text, text_style, self.column.left, None);
        named_hit(
            &mut self.column,
            area,
            text.to_owned(),
            Action::Claude(command),
        );
        self.column.y = area.top + area.height;
    }
}

/// In parts that fit, wherever the text has to be cut.
fn cut(line: &str, room: f32, width_of: impl Fn(&str) -> f32) -> impl Iterator<Item = String> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let line = rest?;
        let (part, next) = line.split_at(longest_beginning(line, room, &width_of));
        rest = (!next.is_empty()).then_some(next);
        Some(part.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use refined_windows_core::claude_sessions::Sessions;
    use refined_windows_core::scene::TextMetrics;

    use super::*;
    use crate::account_view::tests::texts;
    use crate::claude_view::tests::{command, question, report, works};
    use crate::language::tests::SPANISH;
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::settings::ClaudeSettings;
    use crate::theme::Palette;

    fn card_of(request: Request, room: f32) -> PillView {
        let mut sessions = Sessions::default();
        sessions.ask(RequestId(1), report("a", works()), request);
        sessions
            .requests
            .show(RequestId(1), std::time::Instant::now());
        let settings = ClaudeSettings::default();
        let metrics: &dyn TextMetrics = &FixedWidthText;
        let stage = Stage {
            sessions: &sessions,
            settings: &settings,
            limit_is_back: None,
            palette: &Palette::dark(),
            metrics,
            locale: SPANISH,
        };
        let waiting = sessions.requests.on_card().expect("shown");
        let session = sessions.get(&waiting.1.session).expect("open");
        request_card(&stage, session, waiting, room)
    }

    fn commands(card: &PillView) -> Vec<&ClaudeCommand> {
        let hits = card.scene.hits.iter();
        hits.filter_map(|hit| match &hit.action {
            Action::Claude(command) => Some(command),
            _ => None,
        })
        .collect()
    }

    fn can_be_allowed(card: &PillView) -> bool {
        commands(card).contains(&&ClaudeCommand::Allow(RequestId(1)))
    }

    #[test]
    fn the_whole_command_is_in_sight_before_it_can_be_allowed() {
        let long = "deploy --target ".repeat(20);
        let card = card_of(command(&long), 1000.0);
        assert!(can_be_allowed(&card));
        assert!(texts(&card.scene).concat().contains(long.trim_end()));
        for card in [
            card_of(command(&long), 200.0),
            card_of(command(&"echo one\n".repeat(40)), 1000.0),
        ] {
            assert!(!can_be_allowed(&card));
            assert!(commands(&card).contains(&&ClaudeCommand::AnswerInClaude(RequestId(1))));
        }
    }

    #[test]
    fn a_command_cannot_hide_a_part_of_itself() {
        let card = card_of(command("npm test\u{202E}\u{200B}; del *"), 1000.0);
        let shown = texts(&card.scene).concat();
        assert!(!shown.contains('\u{202E}') && !shown.contains('\u{200B}'));
        assert!(shown.contains("; del *"));
    }

    #[test]
    fn a_command_outside_the_sandbox_says_so() {
        let says_so = |leaves_the_sandbox| {
            let permission = Permission::RunCommand {
                command: "npm test".to_owned(),
                leaves_the_sandbox,
            };
            let card = card_of(Request::Permission(permission), 1000.0);
            texts(&card.scene).concat().contains("sandbox")
        };
        assert!(says_so(true));
        assert!(!says_so(false));
    }

    #[test]
    fn a_plan_is_only_followed_from_claude() {
        let card = card_of(Request::Permission(Permission::FollowPlan), 1000.0);
        assert!(!can_be_allowed(&card));
    }

    #[test]
    fn a_question_shows_its_choices_and_what_they_mean() {
        let card = card_of(Request::Questions(vec![question(false)]), 1000.0);
        let shown = texts(&card.scene);
        for text in ["Where do I keep it?", "Memory", "About Disk"] {
            assert!(shown.contains(&text.to_owned()), "{text}");
        }
        assert!(!commands(&card).contains(&&ClaudeCommand::SendChoices(RequestId(1))));
        let several = card_of(Request::Questions(vec![question(true)]), 1000.0);
        assert!(commands(&several).contains(&&ClaudeCommand::SendChoices(RequestId(1))));
    }

    #[test]
    fn everything_that_can_be_pressed_has_a_name() {
        let card = card_of(Request::Questions(vec![question(true)]), 1000.0);
        for hit in &card.scene.hits {
            let mut labels = card.scene.labels.iter();
            assert!(labels.any(|label| label.area == hit.area), "{hit:?}");
        }
    }

    #[test]
    fn a_word_too_long_is_cut_where_it_has_to() {
        let width_of = |text: &str| f32::from(u8::try_from(text.len()).expect("short"));
        let parts = |text| cut(text, 3.0, width_of).collect::<Vec<_>>();
        assert_eq!(parts("abcdefgh"), ["abc", "def", "gh"]);
        assert_eq!(parts(""), [""]);
    }

    #[test]
    fn a_huge_command_is_told_to_be_too_long() {
        for command in ["a".repeat(1_000_000), "a\n".repeat(500_000)] {
            let permission = Permission::RunCommand {
                command,
                leaves_the_sandbox: false,
            };
            let card = card_of(Request::Permission(permission), 1000.0);
            let drawn = texts(&card.scene);
            let why = "Es demasiado largo para verlo entero aquí.";
            assert!(drawn.iter().any(|text| *text == why));
            assert!(!commands(&card).contains(&&ClaudeCommand::Allow(RequestId(1))));
        }
    }
}
