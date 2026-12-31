use refined_windows_core::claude::{ClaudeCommand, plainly};
use refined_windows_core::claude_tasks::{Failure, TaskPlace, folder_name};
use refined_windows_core::corners;
use refined_windows_core::scene::{Action, Area, Scene, Weight};

use crate::claude_panel::{
    NOTE_GAP, PADDING_BOTTOM, WIDTH, checked_hit, column_of, draw_title_with_back,
    draw_two_lines_in,
};
use crate::claude_pill::Stage;
use crate::claude_tasks::Tasks;
use crate::clipboard_scenes::glyph_of;
use crate::panel_rows::{ROW_INSET, row_area};
use crate::panel_scenes::Column;
use crate::text_box::{draw_text_line, named_hit};
use crate::theme::style;

const MOST_ROWS: usize = 5;
const FIELD_HEIGHT: f32 = 40.0;
const FIELD_INSET: f32 = 14.0;
const FIELD_ALPHA: u8 = 28;
const HEADING_GAP: f32 = 12.0;
const FOLDER_HEIGHT: f32 = 46.0;
const LINK_HEIGHT: f32 = 38.0;
const GLYPH: f32 = 16.0;
const TEXT_GAP: f32 = 12.0;
const ENTER_GLYPH: f32 = 12.0;
const FIRST_ALPHA: u8 = 18;
const PLACES_HEIGHT: f32 = 46.0;
const PLACE_HEIGHT: f32 = 26.0;
const PLACE_PADDING: f32 = 12.0;
const PLACES_INSET: f32 = 3.0;
const PLACES_ALPHA: u8 = 20;
const CHOSEN_ALPHA: u8 = 41;

const FOLDER: char = '\u{E8B7}';
const OTHER_FOLDER: char = '\u{E838}';
const ENTER: char = '\u{E751}';

pub(crate) fn new_task(stage: &Stage<'_>, tasks: &Tasks) -> Scene {
    let locale = stage.locale;
    let mut column = column_of(stage);
    draw_title_with_back(&mut column, locale.pick("Nueva tarea", "New task"), locale);
    column.gap(NOTE_GAP);
    draw_field(&mut column, stage, tasks);
    column.gap(HEADING_GAP);
    column.line(
        locale.pick("Dónde", "Where"),
        style(12.0, Weight::Semibold, column.palette.secondary()),
    );
    column.gap(4.0);
    draw_folders(&mut column, stage, tasks, None);
    if tasks.places.has_both() {
        column.gap(NOTE_GAP);
        column.divider();
        draw_places(&mut column, stage);
    }
    let mut scene = column.into_scene(WIDTH, PADDING_BOTTOM);
    scene.typed = Some(tasks.field.text().to_owned());
    scene
}

pub(crate) fn ask_folder(stage: &Stage<'_>, tasks: &Tasks, failure: &Failure) -> Scene {
    let locale = stage.locale;
    let mut column = column_of(stage);
    let title = locale.pick("Arreglar con Claude", "Fix with Claude");
    draw_title_with_back(&mut column, title, locale);
    column.gap(NOTE_GAP);
    let project = plainly(failure.project());
    let (before, after) = locale.pick(
        ("¿En qué carpeta tienes ", "?"),
        ("Which folder is ", " in?"),
    );
    let palette = column.palette;
    column.line(
        &format!("{before}{project}{after}"),
        style(13.0, Weight::Semibold, palette.text()),
    );
    column.gap(2.0);
    column.line(
        locale.pick(
            "Se queda guardada para la próxima vez.",
            "It is kept for the next time.",
        ),
        style(12.0, Weight::Regular, palette.secondary()),
    );
    column.gap(NOTE_GAP);
    draw_folders(&mut column, stage, tasks, Some(failure));
    column.into_scene(WIDTH, PADDING_BOTTOM)
}

fn draw_field(column: &mut Column<'_>, stage: &Stage<'_>, tasks: &Tasks) {
    let hint = stage
        .locale
        .pick("¿Qué quieres que haga?", "What should it do?");
    let area = Area::new(column.left, column.y, column.width(), FIELD_HEIGHT);
    let fill = column.palette.ink(FIELD_ALPHA);
    column.fill(area, corners::CARD, fill);
    let line = Area::new(
        area.left + FIELD_INSET,
        area.top,
        area.width - FIELD_INSET * 2.0,
        area.height,
    );
    draw_text_line(column, &tasks.field, hint, line);
    let edit = Action::Claude(ClaudeCommand::EditTask);
    named_hit(column, area, hint.to_owned(), edit);
    column.y = area.top + FIELD_HEIGHT;
}

fn draw_folders(
    column: &mut Column<'_>,
    stage: &Stage<'_>,
    tasks: &Tasks,
    failure: Option<&Failure>,
) {
    for (index, folder) in tasks.folders.all().iter().take(MOST_ROWS).enumerate() {
        let is_for_return = index == 0 && failure.is_none();
        draw_folder(column, folder, is_for_return, failure);
    }
    let top = column.y;
    let palette = column.palette;
    let area = row_area(column, top, LINK_HEIGHT);
    let name = stage.locale.pick("Otra carpeta…", "Another folder…");
    let glyph = Area::new(column.left, top, GLYPH, LINK_HEIGHT);
    glyph_of(column, OTHER_FOLDER, GLYPH, glyph, palette.secondary());
    let text_style = style(13.0, Weight::Regular, palette.text());
    let height = column.measure(name, text_style).height;
    column.y = top + (LINK_HEIGHT - height) / 2.0;
    column.text_at(name, text_style, column.left + GLYPH + TEXT_GAP, None);
    let choose = ClaudeCommand::ChooseFolder(failure.cloned());
    named_hit(column, area, name.to_owned(), Action::Claude(choose));
    column.y = top + LINK_HEIGHT;
}

fn draw_folder(
    column: &mut Column<'_>,
    folder: &str,
    is_for_return: bool,
    failure: Option<&Failure>,
) {
    let top = column.y;
    let palette = column.palette;
    let area = row_area(column, top, FOLDER_HEIGHT);
    let enter = Area::new(column.right - ENTER_GLYPH, top, ENTER_GLYPH, FOLDER_HEIGHT);
    if is_for_return {
        column.fill(area, corners::ROW, palette.ink(FIRST_ALPHA));
        glyph_of(column, ENTER, ENTER_GLYPH, enter, palette.secondary());
    }
    let glyph = Area::new(column.left, top, GLYPH, FOLDER_HEIGHT);
    glyph_of(column, FOLDER, GLYPH, glyph, palette.secondary());
    let name = plainly(folder_name(folder));
    let path = plainly(folder);
    let left = column.left + GLYPH + TEXT_GAP;
    let room = enter.left - ROW_INSET - left;
    draw_two_lines_in(
        column,
        (&name, &path),
        (left, Some(room)),
        (top, FOLDER_HEIGHT),
    );
    let start = ClaudeCommand::StartTaskIn(folder.to_owned(), failure.cloned());
    let spoken = format!("{name}. {path}");
    named_hit(column, area, spoken, Action::Claude(start));
    column.y = top + FOLDER_HEIGHT;
}

fn draw_places(column: &mut Column<'_>, stage: &Stage<'_>) {
    let locale = stage.locale;
    let palette = column.palette;
    let top = column.y;
    let label = locale.pick("Abrir en", "Open in");
    let label_style = style(13.0, Weight::Regular, palette.label());
    let height = column.measure(label, label_style).height;
    column.y = top + (PLACES_HEIGHT - height) / 2.0;
    column.text_at(label, label_style, column.left, None);
    let text_style = |is_chosen| {
        let color = if is_chosen {
            palette.text()
        } else {
            palette.secondary()
        };
        style(13.0, Weight::Regular, color)
    };
    let places = [
        (TaskPlace::App, locale.pick("La app", "The app")),
        (
            TaskPlace::Terminal,
            locale.pick("El terminal", "The terminal"),
        ),
    ]
    .map(|(place, name)| {
        let size = column.measure(name, text_style(true));
        (place, name, size)
    });
    let width: f32 = places
        .iter()
        .map(|(.., size)| size.width + PLACE_PADDING * 2.0)
        .sum();
    let mut left = column.right - width - PLACES_INSET;
    let row = top + (PLACES_HEIGHT - PLACE_HEIGHT) / 2.0;
    let track = Area::new(
        left - PLACES_INSET,
        row - PLACES_INSET,
        width + PLACES_INSET * 2.0,
        PLACE_HEIGHT + PLACES_INSET * 2.0,
    );
    column.fill(track, corners::CARD, palette.ink(PLACES_ALPHA));
    for (place, name, size) in places {
        let is_chosen = place == stage.settings.opens_in;
        let area = Area::new(left, row, size.width + PLACE_PADDING * 2.0, PLACE_HEIGHT);
        if is_chosen {
            column.fill(area, corners::ROW, palette.ink(CHOSEN_ALPHA));
        }
        column.y = row + (PLACE_HEIGHT - size.height) / 2.0;
        column.text_at(name, text_style(is_chosen), left + PLACE_PADDING, None);
        let choose = ClaudeCommand::OpenTasksIn(place);
        checked_hit(column, area, &format!("{label}: {name}"), is_chosen, choose);
        left += area.width;
    }
    column.y = top + PLACES_HEIGHT;
}

#[cfg(test)]
mod tests {
    use refined_windows_core::claude_sessions::Sessions;

    use super::*;
    use crate::claude_tasks::Places;
    use crate::claude_tasks::tests::failure;
    use crate::claude_view::tests::all_texts;
    use crate::language::Locale;
    use crate::language::tests::{ENGLISH, SPANISH};
    use crate::pill_scenes::tests::FixedWidthText;
    use crate::settings::ClaudeSettings;
    use crate::theme::Palette;

    const PALETTE: Palette = Palette::dark();

    fn drawn(locale: Locale, draw: impl Fn(&Stage<'_>) -> Scene) -> Scene {
        draw(&Stage {
            sessions: &Sessions::default(),
            settings: &ClaudeSettings::default(),
            limit_is_back: None,
            palette: &PALETTE,
            metrics: &FixedWidthText,
            locale,
        })
    }

    fn with_folders(count: usize) -> Tasks {
        let mut tasks = Tasks::default();
        let folders = (0..count).map(|index| format!(r"C:\work\project-{index}"));
        tasks.folders.add_older(folders);
        tasks
    }

    fn commands(scene: &Scene) -> Vec<ClaudeCommand> {
        let command = |action: &Action| match action {
            Action::Claude(command) => Some(command.clone()),
            _ => None,
        };
        scene
            .hits
            .iter()
            .filter_map(|hit| command(&hit.action))
            .collect()
    }

    #[test]
    fn a_task_has_its_text_the_last_folders_and_where_it_opens() {
        let tasks = with_folders(8);
        for locale in [SPANISH, ENGLISH] {
            let scene = drawn(locale, |stage| new_task(stage, &tasks));
            assert_eq!(scene.typed.as_deref(), Some(""));
            let commands = commands(&scene);
            let is_folder =
                |command: &&ClaudeCommand| matches!(command, ClaudeCommand::StartTaskIn(_, None));
            assert_eq!(commands.iter().filter(is_folder).count(), MOST_ROWS);
            for command in [
                ClaudeCommand::ShowList,
                ClaudeCommand::EditTask,
                ClaudeCommand::ChooseFolder(None),
                ClaudeCommand::OpenTasksIn(TaskPlace::Terminal),
            ] {
                assert!(commands.contains(&command), "{command:?}");
            }
            for hit in &scene.hits {
                assert!(scene.labels.iter().any(|label| label.area == hit.area));
            }
        }
    }

    #[test]
    fn with_one_place_there_is_nothing_to_choose() {
        let mut tasks = with_folders(0);
        tasks.places = Places {
            app: true,
            terminal: false,
        };
        let scene = drawn(SPANISH, |stage| new_task(stage, &tasks));
        let commands = commands(&scene);
        assert!(!commands.contains(&ClaudeCommand::OpenTasksIn(TaskPlace::App)));
        assert!(commands.contains(&ClaudeCommand::ChooseFolder(None)));
    }

    #[test]
    fn a_failure_goes_with_the_folder_the_user_gives() {
        let tasks = with_folders(1);
        let scene = drawn(SPANISH, |stage| ask_folder(stage, &tasks, &failure()));
        let question = "¿En qué carpeta tienes shop?".to_owned();
        assert!(all_texts(&scene.shapes).contains(&question));
        assert_eq!(scene.typed, None);
        let folder = r"C:\work\project-0".to_owned();
        let commands = commands(&scene);
        assert!(commands.contains(&ClaudeCommand::StartTaskIn(folder, Some(failure()))));
        assert!(commands.contains(&ClaudeCommand::ChooseFolder(Some(failure()))));
    }
}
