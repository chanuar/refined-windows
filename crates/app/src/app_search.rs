use crate::installed_apps::InstalledApp;

const SHORTEST_INSIDE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Whole,
    Start,
    Word,
    Program,
    Inside,
}

/// The best matches first, and by name when they match as well.
pub(crate) fn search<'a>(
    apps: &'a [InstalledApp],
    text: &str,
    most: usize,
) -> Vec<&'a InstalledApp> {
    let wanted = plain(text.trim());
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(Match, String, &InstalledApp)> = apps
        .iter()
        .filter_map(|app| {
            let name = plain(&app.name);
            Some((matches(app, &name, &wanted)?, name, app))
        })
        .collect();
    found.sort_by(|first, second| (first.0, &first.1).cmp(&(second.0, &second.1)));
    found
        .into_iter()
        .take(most)
        .map(|(_, _, app)| app)
        .collect()
}

pub(crate) fn starts_with(name: &str, text: &str) -> bool {
    plain(name).starts_with(plain(text).trim())
}

pub(crate) fn has_word_with(name: &str, text: &str) -> bool {
    let name = plain(name);
    let text = plain(text);
    let mut wanted = words(&text).peekable();
    wanted.peek().is_some()
        && wanted.all(|wanted| words(&name).any(|word| word.starts_with(wanted)))
}

pub(crate) fn sort_by_name(apps: &mut [InstalledApp]) {
    apps.sort_by_cached_key(|app| plain(&app.name));
}

/// The letter an app is listed under. Signs and digits share one.
pub(crate) fn letter_of(name: &str) -> char {
    plain(name)
        .chars()
        .next()
        .filter(|first| first.is_alphabetic())
        .map_or('#', |first| first.to_uppercase().next().unwrap_or(first))
}

fn matches(app: &InstalledApp, name: &str, wanted: &str) -> Option<Match> {
    if name == wanted {
        return Some(Match::Whole);
    }
    if name.starts_with(wanted) {
        return Some(Match::Start);
    }
    let all_words = wanted
        .split_whitespace()
        .all(|wanted| words(name).any(|word| word.starts_with(wanted)));
    if all_words {
        return Some(Match::Word);
    }
    let program = app
        .executable
        .as_deref()
        .and_then(|path| path.file_stem())
        .and_then(|stem| stem.to_str());
    if program.is_some_and(|program| plain(program).starts_with(wanted)) {
        return Some(Match::Program);
    }
    (wanted.chars().count() >= SHORTEST_INSIDE && name.contains(wanted)).then_some(Match::Inside)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// Lower case and without accents, so "musica" finds "Música".
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|character| !('\u{300}'..='\u{36F}').contains(character))
        .map(without_accent)
        .collect()
}

const fn without_accent(character: char) -> char {
    match character {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn apps(names: &[(&str, &str)]) -> Vec<InstalledApp> {
        names
            .iter()
            .map(|(name, program)| InstalledApp {
                id: (*name).to_owned(),
                name: (*name).to_owned(),
                executable: Some(PathBuf::from(format!(r"C:\Apps\{program}.exe"))),
            })
            .collect()
    }

    fn names(apps: &[InstalledApp], text: &str) -> Vec<String> {
        search(apps, text, 5)
            .into_iter()
            .map(|app| app.name.clone())
            .collect()
    }

    #[test]
    fn better_matches_come_first() {
        let apps = apps(&[
            ("Fast Calculator", "fast"),
            ("Local Tools", "local"),
            ("Calendar", "calendar"),
            ("Calc", "sheet"),
            ("Numbers", "calcnum"),
        ]);
        assert_eq!(names(&apps, "calc"), ["Calc", "Fast Calculator", "Numbers"]);
        assert_eq!(
            names(&apps, "cal").first().map(String::as_str),
            Some("Calc")
        );
        assert_eq!(
            names(&apps, "cal").last().map(String::as_str),
            Some("Local Tools")
        );
    }

    #[test]
    fn accents_and_capitals_do_not_matter() {
        let apps = apps(&[("Configuración", "settings"), ("Música", "music")]);
        assert_eq!(names(&apps, "CONFIGURACION"), ["Configuración"]);
        assert_eq!(names(&apps, "músi"), ["Música"]);
        assert_eq!(names(&apps, "settings"), ["Configuración"]);
        assert_eq!(names(&apps, "  "), Vec::<String>::new());
    }

    #[test]
    fn words_can_be_shortened_and_in_any_order() {
        let apps = apps(&[("Visual Studio Code", "code"), ("Studio One", "one")]);
        assert_eq!(names(&apps, "code vis"), ["Visual Studio Code"]);
        assert!(has_word_with("Kitchen budget.ods", "bud"));
        assert!(!has_word_with("Kitchen budget.ods", "get"));
        assert!(has_word_with("Kitchen budget.ods", "budget.ods"));
        assert!(has_word_with("IMG_2024-05.png", "img_2024"));
        assert!(!has_word_with("Kitchen budget.ods", "--"));
    }

    #[test]
    fn signs_and_digits_share_a_letter() {
        assert_eq!(letter_of("ñandú"), 'N');
        assert_eq!(letter_of("Água"), 'A');
        assert_eq!(letter_of("7-Zip"), '#');
        assert_eq!(letter_of(""), '#');
    }
}
