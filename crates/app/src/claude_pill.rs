use refined_windows_core::claude::{ClaudeCommand, Mood, RequestId, SessionId};
use refined_windows_core::claude_sessions::{Session, Sessions};
use refined_windows_core::figure::Reel;
use refined_windows_core::scene::{
    Action, Area, Color, HitArea, Point, Shape, TextMetrics, Weight,
};
use refined_windows_shell::PillView;

use crate::claude_words::{activity, summary};
use crate::language::Locale;
use crate::mascot::{Figure, height_for};
use crate::pill_scenes::{MIDDLE, PILL_HEIGHT, scene, text};
use crate::settings::ClaudeSettings;
use crate::theme::{Palette, style};

const MOST_FIGURES: usize = 4;
const FIGURE_WIDTH: f32 = 45.0;
/// Less than their width, because each one leaves air at its sides.
const FIGURE_STEP: f32 = 39.0;
const DOT_STEP: f32 = 18.0;
const DOT_RADIUS: f32 = 5.0;
const HALO: f32 = 3.0;
const HALO_ALPHA: u8 = 77;
const DOT_STROKE: f32 = 2.5;
const PADDING_LEFT: f32 = 10.0;
const PADDING_RIGHT: f32 = 16.0;
const TEXT_GAP: f32 = 4.0;
/// The activity changes all the time, and the pill keeps its size.
const TEXT_WIDTH: f32 = 132.0;

/// What the pill, the panel and the card need to draw a session.
pub(crate) struct Stage<'a> {
    pub(crate) sessions: &'a Sessions,
    pub(crate) settings: &'a ClaudeSettings,
    /// When the limit starts again, in words.
    pub(crate) limit_is_back: Option<String>,
    pub(crate) palette: &'a Palette,
    pub(crate) metrics: &'a dyn TextMetrics,
    pub(crate) locale: Locale,
}

impl Stage<'_> {
    pub(crate) fn figure_of(&self, session: &Session) -> Figure {
        Figure {
            mascot: self.settings.mascot,
            look: self
                .settings
                .look
                .unwrap_or_else(|| self.sessions.look_of(session) % self.settings.mascot.looks()),
            mood: self.sessions.mood_of(session),
            moves: self.settings.motion,
        }
    }
}

/// Without mascots each session is a dot.
pub(crate) fn draw_dot(shapes: &mut Vec<Shape>, center: Point, mood: Mood, palette: &Palette) {
    let mut dot = |radius: f32, fill: Color| {
        shapes.push(Shape::Circle {
            center,
            radius,
            fill,
        });
    };
    match mood {
        Mood::Working => dot(DOT_RADIUS, palette.mint),
        Mood::Asking | Mood::WantsPermission => {
            dot(DOT_RADIUS + HALO, palette.amber.with_alpha(HALO_ALPHA));
            dot(DOT_RADIUS, palette.amber);
        }
        Mood::Finished => shapes.push(Shape::CircleOutline {
            center,
            radius: DOT_RADIUS - DOT_STROKE / 2.0,
            stroke: DOT_STROKE,
            color: palette.mint,
        }),
        Mood::OutOfLimit | Mood::Resting => dot(DOT_RADIUS, palette.ink(110)),
    }
}

/// The session on the card leaves its place empty, because its mascot stands on the card.
pub(crate) fn claude_pill(stage: &Stage<'_>, on_card: Option<&SessionId>) -> PillView {
    let order = stage.sessions.in_order();
    let shown = if order.len() > MOST_FIGURES {
        MOST_FIGURES - 1
    } else {
        order.len()
    };
    let mut crew = Crew::new(stage);
    for (place, session) in order.iter().take(shown).enumerate() {
        crew.add(stage, session, place, on_card == Some(&session.id));
    }
    let mut left = crew.right();
    if order.len() > shown {
        let more = format!("+{}", order.len() - shown);
        let more_style = style(12.0, Weight::Semibold, stage.palette.secondary());
        let size = stage.metrics.measure(&more, more_style);
        let origin = Point {
            x: left,
            y: MIDDLE - size.height / 2.0,
        };
        crew.shapes.push(text(&more, more_style, origin));
        left += size.width + TEXT_GAP * 2.0;
    }
    let lines = summary(stage.sessions, stage.limit_is_back.as_deref(), stage.locale);
    let mood = order.first().map(|first| stage.sessions.mood_of(first));
    let width = draw_lines(&mut crew.shapes, stage, &lines, mood, left);
    let mut drawn = scene(left + width + PADDING_RIGHT, crew.shapes);
    drawn.reels = crew.reels;
    drawn.hits = crew.hits;
    for (area, name) in crew.names {
        drawn.label(area, name);
    }
    let [first, second] = lines;
    PillView {
        scene: drawn,
        name: format!(
            "{}: {first}, {second}",
            stage.locale.pick("Sesiones de Claude", "Claude sessions")
        ),
    }
}

struct Crew {
    left: f32,
    shapes: Vec<Shape>,
    reels: Vec<Reel>,
    hits: Vec<HitArea>,
    names: Vec<(Area, String)>,
}

impl Crew {
    const fn new(stage: &Stage<'_>) -> Self {
        let left = if stage.settings.mascots {
            PADDING_LEFT
        } else {
            PADDING_LEFT + DOT_RADIUS
        };
        Self {
            left,
            shapes: Vec::new(),
            reels: Vec::new(),
            hits: Vec::new(),
            names: Vec::new(),
        }
    }

    fn add(&mut self, stage: &Stage<'_>, session: &Session, place: usize, is_on_card: bool) {
        let mood = stage.sessions.mood_of(session);
        let step = if stage.settings.mascots {
            let top = PILL_HEIGHT - height_for(FIGURE_WIDTH);
            if !is_on_card {
                let figure = stage.figure_of(session);
                self.reels
                    .push(figure.reel(self.left, top, FIGURE_WIDTH, place));
            }
            FIGURE_STEP
        } else {
            let center = Point {
                x: self.left + DOT_RADIUS,
                y: MIDDLE,
            };
            draw_dot(&mut self.shapes, center, mood, stage.palette);
            DOT_STEP
        };
        let area = Area::new(self.left, 0.0, step, PILL_HEIGHT);
        let request = stage.sessions.requests.first_of(&session.id);
        if let Some(command) = command_of(request.map(|waiting| waiting.id), is_on_card) {
            let name = format!(
                "{}: {}",
                session.name(),
                activity(session, mood, stage.locale)
            );
            self.names.push((area, name));
            self.hits.push(HitArea {
                area,
                action: Action::Claude(command),
            });
        }
        self.left += step;
    }

    /// Where the drawing of the last figure ends, past its step.
    fn right(&self) -> f32 {
        if self.reels.is_empty() {
            self.left
        } else {
            self.left + FIGURE_WIDTH - FIGURE_STEP
        }
    }
}

fn command_of(request: Option<RequestId>, is_on_card: bool) -> Option<ClaudeCommand> {
    if is_on_card {
        return Some(ClaudeCommand::HideCard);
    }
    request.map(ClaudeCommand::ShowRequest)
}

fn draw_lines(
    shapes: &mut Vec<Shape>,
    stage: &Stage<'_>,
    [first, second]: &[String; 2],
    mood: Option<Mood>,
    left: f32,
) -> f32 {
    let palette = stage.palette;
    let color = if mood.is_some_and(Mood::needs_the_user) {
        palette.amber_text
    } else {
        palette.text()
    };
    let lines = [
        (first, style(13.0, Weight::Semibold, color)),
        (second, style(11.0, Weight::Regular, palette.secondary())),
    ];
    let sizes = lines.map(|(line, style)| stage.metrics.measure(line, style));
    let mut top = (MIDDLE - f32::midpoint(sizes[0].height, sizes[1].height)).round();
    for ((line, style), size) in lines.into_iter().zip(sizes) {
        shapes.push(Shape::Text {
            origin: Point {
                x: left + TEXT_GAP,
                y: top,
            },
            text: line.clone(),
            style,
            max_width: Some(TEXT_WIDTH),
        });
        top += size.height;
    }
    let is_quiet = mood.is_none_or(|mood| mood == Mood::Resting);
    let widest = sizes[0].width.max(sizes[1].width).ceil();
    TEXT_GAP
        + if is_quiet {
            widest.min(TEXT_WIDTH)
        } else {
            TEXT_WIDTH
        }
}

#[cfg(test)]
mod tests {
    use refined_windows_core::claude::News;

    use super::*;
    use crate::account_view::tests::texts;
    use crate::claude_view::tests::{command, finished, report, works};
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;

    fn drawn(sessions: &Sessions, settings: &ClaudeSettings, locale: Locale) -> PillView {
        let stage = Stage {
            sessions,
            settings,
            limit_is_back: Some("a las 21:40".to_owned()),
            palette: &Palette::dark(),
            metrics: &FixedWidthText,
            locale,
        };
        claude_pill(&stage, None)
    }

    fn sessions(news: &[News]) -> Sessions {
        let mut sessions = Sessions::default();
        for (index, news) in news.iter().enumerate() {
            sessions.hear(report(&format!("s{index}"), news.clone()));
        }
        sessions
    }

    #[test]
    fn it_says_first_what_the_user_has_to_know() {
        let settings = ClaudeSettings::default();
        let lines = |sessions: &Sessions| texts(&drawn(sessions, &settings, SPANISH).scene);
        assert_eq!(lines(&Sessions::default()), ["Claude", "Sin sesiones"]);
        assert_eq!(
            lines(&sessions(&[News::Started])),
            ["Claude", "1 en reposo"]
        );
        assert_eq!(
            lines(&sessions(&[works(), works()])),
            ["2 trabajando", "Pensando"]
        );
        assert_eq!(
            lines(&sessions(&[works(), finished()])),
            ["Task of s1", "Ha terminado"]
        );
        assert_eq!(
            lines(&sessions(&[News::ReachedTheLimit])),
            ["Límite agotado", "Vuelve a las 21:40"]
        );
        let mut waiting = sessions(&[works(), finished()]);
        waiting.ask(RequestId(1), report("s0", works()), command("npm test"));
        assert_eq!(lines(&waiting), ["Task of s0", "Necesita tu permiso"]);
        waiting.ask(RequestId(2), report("s1", works()), command("npm test"));
        assert_eq!(lines(&waiting), ["2 te esperan", "Task of s0"]);
    }

    #[test]
    fn it_says_it_in_english_too() {
        let settings = ClaudeSettings::default();
        let pill = drawn(&sessions(&[works(), works()]), &settings, ENGLISH);
        assert_eq!(pill.name, "Claude sessions: 2 working, Thinking");
    }

    #[test]
    fn many_sessions_take_the_place_of_four() {
        let settings = ClaudeSettings::default();
        let many = vec![works(); 10];
        let pill = drawn(&sessions(&many), &settings, SPANISH);
        assert_eq!(pill.scene.reels.len(), 3);
        assert_eq!(texts(&pill.scene)[0], "+7");
        let four = drawn(&sessions(&many[..4]), &settings, SPANISH);
        assert_eq!(four.scene.reels.len(), 4);
    }

    #[test]
    fn only_the_ones_that_wait_have_a_click_of_their_own() {
        let settings = ClaudeSettings::default();
        let mut open = sessions(&[works(), works()]);
        open.ask(RequestId(9), report("s1", works()), command("npm test"));
        let pill = drawn(&open, &settings, SPANISH);
        let actions: Vec<&Action> = pill.scene.hits.iter().map(|hit| &hit.action).collect();
        assert_eq!(
            actions,
            [&Action::Claude(ClaudeCommand::ShowRequest(RequestId(9)))]
        );
    }

    #[test]
    fn without_mascots_each_session_is_a_dot() {
        let settings = ClaudeSettings {
            mascots: false,
            ..ClaudeSettings::default()
        };
        let pill = drawn(&sessions(&[works(), finished()]), &settings, SPANISH);
        assert_eq!(pill.scene.reels, []);
        let is_dot =
            |shape: &&Shape| matches!(shape, Shape::Circle { .. } | Shape::CircleOutline { .. });
        assert_eq!(pill.scene.shapes.iter().filter(is_dot).count(), 2);
    }

    #[test]
    fn its_size_does_not_change_with_what_a_session_does() {
        let settings = ClaudeSettings::default();
        let width = |news: News| {
            let pill = drawn(&sessions(&[works(), news]), &settings, SPANISH);
            pill.scene.size.width
        };
        assert!((width(works()) - width(finished())).abs() < 0.01);
    }
}
