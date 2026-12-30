use crate::scene::Color;

/// How tall the panel of the history gets.
pub const PANEL_HEIGHT: f32 = 470.0;

const LINES_LOOKED_AT: usize = 20;
const PROGRAMS: [&str; 15] = [
    "cargo", "cd", "curl", "docker", "dotnet", "git", "kubectl", "mkdir", "npm", "npx", "pip",
    "pnpm", "ssh", "sudo", "winget",
];
const CODE_STARTS: [&str; 6] = ["$ ", "PS ", "#!", "const ", "def ", "fn "];
const CODE_ENDS: [char; 3] = [';', '{', '}'];
const CODE_SIGNS: [&str; 8] = ["=>", "::", "();", "</", "!=", "&&", "||", "\": "];

/// Which part of what was copied the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipboardView {
    #[default]
    All,
    Pictures,
    Links,
    Pinned,
}

impl ClipboardView {
    pub const EVERY: [Self; 4] = [Self::All, Self::Pictures, Self::Links, Self::Pinned];

    /// The next one or the one before, going around.
    #[must_use]
    pub fn beside(self, step: Step) -> Self {
        let count = Self::EVERY.len();
        let place = Self::EVERY.iter().position(|view| *view == self);
        let forward = match step {
            Step::Next => 1,
            Step::Previous => count - 1,
        };
        Self::EVERY[(place.unwrap_or_default() + forward) % count]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardCommand {
    EditSearch,
    SetSearch(String),
    Paste {
        item: String,
        /// Only its text, without format.
        plain: bool,
    },
    Delete(String),
    TogglePin(String),
    ShowView(ClipboardView),
    StepView(Step),
    Preview(String),
    /// The preview of the item after the one it shows, or before it.
    StepPreview(Step),
    ClosePreview,
    AskDeleteAll,
    KeepAll,
    DeleteAll,
    ShowMenu(String),
    /// The menu of an item, where the pointer is.
    ShowMenuAt(String, (i32, i32)),
    CloseMenu,
    OpenWindowsSettings,
}

impl ClipboardCommand {
    #[must_use]
    pub fn without_format(&self) -> Self {
        match self {
            Self::Paste { item, .. } => Self::Paste {
                item: item.clone(),
                plain: true,
            },
            other => other.clone(),
        }
    }

    /// The item it does something with.
    pub fn item(&self) -> Option<&str> {
        match self {
            Self::Paste { item, .. }
            | Self::Delete(item)
            | Self::TogglePin(item)
            | Self::Preview(item)
            | Self::ShowMenu(item)
            | Self::ShowMenuAt(item, _) => Some(item),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Plain,
    Link,
    Color(Color),
    Code,
}

impl TextKind {
    /// Windows does not say what a text is, so what is not clear stays plain.
    pub fn of(text: &str) -> Self {
        let text = text.trim();
        if without_scheme(text).is_some() {
            Self::Link
        } else if let Some(color) = color_in(text) {
            Self::Color(color)
        } else if is_code(text) {
            Self::Code
        } else {
            Self::Plain
        }
    }
}

/// The address of a link as it is read.
pub fn without_scheme(text: &str) -> Option<&str> {
    let (scheme, address) = text.split_once("://")?;
    let is_web = ["http", "https"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known));
    (is_web && !address.is_empty() && !text.contains(char::is_whitespace))
        .then(|| address.trim_end_matches('/'))
}

/// Three figures without letters are more often the number of an issue.
fn color_in(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#')?;
    let is_number = digits.len() == 3 && digits.bytes().all(|digit| digit.is_ascii_digit());
    if is_number || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let part = |from: usize, digits: &str| u8::from_str_radix(digits.get(from..from + 2)?, 16).ok();
    let whole = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 | 8 => digits.to_owned(),
        _ => return None,
    };
    Some(Color::rgb(
        part(0, &whole)?,
        part(2, &whole)?,
        part(4, &whole)?,
    ))
}

fn is_code(text: &str) -> bool {
    let lines = || {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(LINES_LOOKED_AT)
    };
    let code = lines().filter(|line| is_line_of_code(line)).count();
    code > 0 && code * 2 >= lines().count()
}

fn is_line_of_code(line: &str) -> bool {
    let runs_a_program = line
        .split_once(' ')
        .is_some_and(|(program, _)| PROGRAMS.contains(&program));
    runs_a_program
        || line.ends_with(CODE_ENDS)
        || CODE_STARTS.iter().any(|start| line.starts_with(start))
        || CODE_SIGNS.iter().any(|sign| line.contains(sign))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_one_web_address_and_nothing_else() {
        for text in ["https://example.com/a", " HTTP://example.com "] {
            assert_eq!(TextKind::of(text), TextKind::Link, "{text}");
        }
        for text in [
            "https://",
            "file://a/b",
            "see https://example.com",
            "example.com",
        ] {
            assert_eq!(TextKind::of(text), TextKind::Plain, "{text}");
        }
        assert_eq!(without_scheme("https://example.com/"), Some("example.com"));
    }

    #[test]
    fn a_color_has_the_digits_of_one() {
        let mint = TextKind::Color(Color::rgb(0x6E, 0xE7, 0xB7));
        for text in ["#6EE7B7", "#6ee7b7", "#6EE7B7FF"] {
            assert_eq!(TextKind::of(text), mint, "{text}");
        }
        let white = TextKind::Color(Color::rgb(255, 255, 255));
        assert_eq!(TextKind::of("#fff"), white);
        for text in ["#123", "#12345", "#hello", "#añb", "#", "6EE7B7"] {
            assert_eq!(TextKind::of(text), TextKind::Plain, "{text}");
        }
    }

    #[test]
    fn code_is_told_apart_from_prose() {
        for text in [
            "git switch -c nueva-rama\ngit push -u origin nueva-rama",
            "fn main() {\n    run();\n}",
            "{\n  \"name\": \"sample\"\n}",
            "<p>Hola</p>",
        ] {
            assert_eq!(TextKind::of(text), TextKind::Code, "{text}");
        }
        for text in [
            "La reunión pasa al jueves a las 10:30, en la sala pequeña.",
            "Lista:\n- pan\n- leche; y huevos",
            "git",
            "",
        ] {
            assert_eq!(TextKind::of(text), TextKind::Plain, "{text}");
        }
    }

    #[test]
    fn the_views_go_around_in_both_directions() {
        let mut view = ClipboardView::default();
        for expected in [
            ClipboardView::Pictures,
            ClipboardView::Links,
            ClipboardView::Pinned,
            ClipboardView::All,
        ] {
            assert_eq!(view.beside(Step::Next), expected);
            assert_eq!(expected.beside(Step::Previous), view);
            view = expected;
        }
    }

    #[test]
    fn only_what_is_pasted_can_lose_its_format() {
        let paste = |plain| ClipboardCommand::Paste {
            item: "one".to_owned(),
            plain,
        };
        assert_eq!(paste(false).without_format(), paste(true));
        assert_eq!(
            ClipboardCommand::DeleteAll.without_format(),
            ClipboardCommand::DeleteAll
        );
    }
}
