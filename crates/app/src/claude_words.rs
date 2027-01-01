use std::time::Duration;

use refined_windows_core::claude::{Doing, Mascot, Mood, Place, plainly};
use refined_windows_core::claude_sessions::{Session, Sessions};

use crate::language::Locale;

/// What a session does, in a few words.
pub(crate) fn activity(session: &Session, mood: Mood, locale: Locale) -> String {
    let text = match mood {
        Mood::Working => return work(&session.doing, locale),
        Mood::Asking => locale.pick("Tiene una pregunta", "Has a question"),
        Mood::WantsPermission => locale.pick("Necesita tu permiso", "Needs your permission"),
        Mood::Finished => locale.pick("Ha terminado", "Has finished"),
        Mood::OutOfLimit => locale.pick("Espera al límite", "Waits for the limit"),
        Mood::Resting => locale.pick("Espera tu mensaje", "Waits for your message"),
    };
    text.to_owned()
}

fn work(doing: &Doing, locale: Locale) -> String {
    let with = |spanish: &str, english: &str, name: &str| {
        format!("{} {}", locale.pick(spanish, english), plainly(name))
    };
    let text = match doing {
        Doing::Editing(file) => return with("Editando", "Editing", file),
        Doing::Reading(file) => return with("Leyendo", "Reading", file),
        Doing::Using(tool) => return with("Usando", "Using", tool),
        Doing::Thinking => locale.pick("Pensando", "Thinking"),
        Doing::RunningACommand => locale.pick("Ejecutando un comando", "Running a command"),
        Doing::SearchingTheProject => {
            locale.pick("Buscando en el proyecto", "Searching the project")
        }
        Doing::SearchingTheWeb => locale.pick("Buscando en internet", "Searching the web"),
        Doing::LeadingAgents => locale.pick("Dirigiendo a sus agentes", "Leading its agents"),
        Doing::WaitingForItsTasks => locale.pick("Esperando a sus tareas", "Waiting for its tasks"),
    };
    text.to_owned()
}

/// The two lines next to the mascots.
pub(crate) fn summary(
    sessions: &Sessions,
    limit_is_back: Option<&str>,
    locale: Locale,
) -> [String; 2] {
    let order = sessions.in_order();
    let claude = || "Claude".to_owned();
    let Some(first) = order.first() else {
        return [
            claude(),
            locale.pick("Sin sesiones", "No sessions").to_owned(),
        ];
    };
    let count = |mood: Mood| {
        order
            .iter()
            .filter(|session| sessions.mood_of(session) == mood)
            .count()
    };
    let mood = sessions.mood_of(first);
    let alone = || [plainly(first.name()), activity(first, mood, locale)];
    let several = |number: usize, spanish: &str, english: &str, second: String| {
        [
            format!("{number} {}", locale.pick(spanish, english)),
            second,
        ]
    };
    match mood {
        Mood::Asking | Mood::WantsPermission => {
            match count(Mood::Asking) + count(Mood::WantsPermission) {
                0 | 1 => alone(),
                waiting => several(waiting, "te esperan", "wait for you", plainly(first.name())),
            }
        }
        Mood::Finished => alone(),
        Mood::Working => match count(Mood::Working) {
            0 | 1 => alone(),
            working => several(
                working,
                "trabajando",
                "working",
                activity(first, mood, locale),
            ),
        },
        Mood::OutOfLimit => [
            locale.pick("Límite agotado", "Out of limit").to_owned(),
            limit_is_back.map_or_else(
                || activity(first, mood, locale),
                |when| format!("{} {when}", locale.pick("Vuelve", "Back")),
            ),
        ],
        Mood::Resting => several_resting(order.len(), locale),
    }
}

fn several_resting(count: usize, locale: Locale) -> [String; 2] {
    [
        "Claude".to_owned(),
        format!("{count} {}", locale.pick("en reposo", "resting")),
    ]
}

/// The title of the sessions that are in the same state.
pub(crate) fn group(mood: Mood, limit_is_back: Option<&str>, locale: Locale) -> String {
    let text = match mood {
        Mood::Asking | Mood::WantsPermission => locale.pick("Te esperan", "Waiting for you"),
        Mood::Finished => locale.pick("Han terminado", "Finished"),
        Mood::Working => locale.pick("Trabajando", "Working"),
        Mood::Resting => locale.pick("En reposo", "Resting"),
        Mood::OutOfLimit => {
            let title = locale.pick("Límite agotado", "Out of limit");
            return limit_is_back.map_or_else(
                || title.to_owned(),
                |when| format!("{title}, {} {when}", locale.pick("vuelve", "back")),
            );
        }
    };
    text.to_owned()
}

/// Where the session is and, while it works, for how long.
pub(crate) fn place(place: &Place, worked: Option<Duration>) -> String {
    let place = match place {
        Place::Terminal => "Terminal",
        Place::App(_) => "App",
        Place::Editor => "Editor",
    };
    match worked.map(|worked| worked.as_secs() / 60) {
        None | Some(0) => place.to_owned(),
        Some(minutes @ 1..60) => format!("{place} · {minutes} min"),
        Some(minutes) => format!("{place} · {} h", minutes / 60),
    }
}

pub(crate) const fn mascot_name(mascot: Mascot, locale: Locale) -> &'static str {
    match mascot {
        Mascot::Flame => locale.pick("Chispa", "Spark"),
        Mascot::Cat => locale.pick("Gato", "Cat"),
        Mascot::Fox => locale.pick("Zorro", "Fox"),
        Mascot::Ghost => locale.pick("Fantasma", "Ghost"),
    }
}

/// The animals come in types, and the rest only in colors.
pub(crate) fn look_name(mascot: Mascot, look: usize, locale: Locale) -> Option<&'static str> {
    let names: &[[&'static str; 2]] = match mascot {
        Mascot::Flame | Mascot::Ghost => &[],
        Mascot::Cat => &[
            ["Naranja", "Orange"],
            ["Esmoquin", "Tuxedo"],
            ["Siamés", "Siamese"],
            ["Tricolor", "Calico"],
            ["Gris", "Gray"],
            ["Romano", "Tabby"],
        ],
        Mascot::Fox => &[
            ["Rojo", "Red"],
            ["Ártico", "Arctic"],
            ["Plateado", "Silver"],
            ["Dorado", "Golden"],
        ],
    };
    let [spanish, english] = *names.get(look)?;
    Some(locale.pick(spanish, english))
}
