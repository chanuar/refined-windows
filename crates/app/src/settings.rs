use std::io;
use std::path::Path;

use refined_windows_core::claude::{ClaudeOption, Mascot};
use refined_windows_core::claude_tasks::TaskPlace;
use refined_windows_core::hotkey::{Hotkey, Shortcut};
use toml::{Table, Value};

use crate::durable_file;
use crate::language::LanguageChoice;

const MAX_BROKEN_COPIES: u32 = 100;
const FLAGS: [&str; 16] = [
    "start_with_windows",
    "usage_alerts",
    "own_taskbar",
    "taskbar_islands",
    "count_notifications",
    "show_calendar",
    "windows_key_opens_start",
    "show_recent_files",
    "check_for_updates",
    "windows_pins_pending",
    "start_pins_pending",
    "claude_sessions",
    "claude_mascots",
    "claude_motion",
    "claude_cards",
    "claude_finish_cards",
];
const LISTS: [&str; 3] = ["hidden_pills", "pinned_apps", "start_pins"];
const HOTKEYS: [(&str, Shortcut); 3] = [
    ("hotkey", Shortcut::FirstPanel),
    ("clipboard_hotkey", Shortcut::Clipboard),
    ("claude_hotkey", Shortcut::ClaudeTask),
];
const LANGUAGE: &str = "language";
const CLAUDE_MASCOT: &str = "claude_mascot";
const CLAUDE_LOOK: &str = "claude_look";
const CLAUDE_OPENS_IN: &str = "claude_opens_in";

/// How the sessions of Claude are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent on or off setting in the file"
)]
pub(crate) struct ClaudeSettings {
    pub(crate) is_on: bool,
    pub(crate) mascots: bool,
    pub(crate) motion: bool,
    pub(crate) cards: bool,
    pub(crate) finish_cards: bool,
    pub(crate) mascot: Mascot,
    /// Without one, each project has its own.
    pub(crate) look: Option<usize>,
    pub(crate) opens_in: TaskPlace,
}

impl Default for ClaudeSettings {
    fn default() -> Self {
        Self {
            is_on: false,
            mascots: true,
            motion: true,
            cards: true,
            finish_cards: true,
            mascot: Mascot::default(),
            look: None,
            opens_in: TaskPlace::default(),
        }
    }
}

impl ClaudeSettings {
    pub(crate) const fn has(&self, option: ClaudeOption) -> bool {
        match option {
            ClaudeOption::Mascots => self.mascots,
            ClaudeOption::Motion => self.motion,
            ClaudeOption::Cards => self.cards,
            ClaudeOption::FinishCards => self.finish_cards,
        }
    }

    pub(crate) const fn switch(&mut self, option: ClaudeOption) {
        let flag = match option {
            ClaudeOption::Mascots => &mut self.mascots,
            ClaudeOption::Motion => &mut self.motion,
            ClaudeOption::Cards => &mut self.cards,
            ClaudeOption::FinishCards => &mut self.finish_cards,
        };
        *flag = !*flag;
    }

    fn to_toml(self) -> String {
        format!(
            "claude_sessions = {}\nclaude_mascots = {}\nclaude_motion = {}\nclaude_cards = {}\nclaude_finish_cards = {}\n{CLAUDE_MASCOT} = {}\n{CLAUDE_OPENS_IN} = {}\n{}",
            self.is_on,
            self.mascots,
            self.motion,
            self.cards,
            self.finish_cards,
            quoted(self.mascot.id()),
            quoted(id_of_place(self.opens_in)),
            self.look
                .map_or_else(String::new, |look| format!("{CLAUDE_LOOK} = {look}\n")),
        )
    }

    fn from_table(table: &Table) -> Self {
        let mut settings = Self::default();
        for (key, flag) in [
            ("claude_sessions", &mut settings.is_on),
            ("claude_mascots", &mut settings.mascots),
            ("claude_motion", &mut settings.motion),
            ("claude_cards", &mut settings.cards),
            ("claude_finish_cards", &mut settings.finish_cards),
        ] {
            read_flag(table, key, flag);
        }
        if let Some(mascot) = table.get(CLAUDE_MASCOT).and_then(mascot_of) {
            settings.mascot = mascot;
        }
        if let Some(place) = table.get(CLAUDE_OPENS_IN).and_then(place_of) {
            settings.opens_in = place;
        }
        settings.look = table
            .get(CLAUDE_LOOK)
            .and_then(look_of)
            .filter(|look| *look < settings.mascot.looks());
        settings
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent on or off setting in the file"
)]
pub(crate) struct Settings {
    pub(crate) start_with_windows: bool,
    pub(crate) usage_alerts: bool,
    pub(crate) own_taskbar: bool,
    pub(crate) taskbar_islands: bool,
    pub(crate) count_notifications: bool,
    pub(crate) show_calendar: bool,
    pub(crate) windows_key_opens_start: bool,
    pub(crate) show_recent_files: bool,
    pub(crate) check_for_updates: bool,
    pub(crate) language: LanguageChoice,
    pub(crate) hotkey: String,
    pub(crate) clipboard_hotkey: String,
    pub(crate) claude_hotkey: String,
    pub(crate) hidden_pills: Vec<String>,
    pub(crate) pinned_apps: Option<Vec<String>>,
    pub(crate) windows_pins_pending: bool,
    pub(crate) start_pins_pending: bool,
    /// The apps of the Start menu. `None` until those of Windows have been read.
    pub(crate) start_pins: Option<Vec<String>>,
    pub(crate) claude: ClaudeSettings,
    /// The lines of a newer version, written back so that going back to an older one loses nothing.
    pub(crate) unknown_lines: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            usage_alerts: true,
            own_taskbar: true,
            taskbar_islands: false,
            count_notifications: false,
            show_calendar: true,
            windows_key_opens_start: true,
            show_recent_files: true,
            check_for_updates: true,
            language: LanguageChoice::default(),
            hotkey: Hotkey::DEFAULT.to_string(),
            clipboard_hotkey: Shortcut::Clipboard.default_hotkey().to_string(),
            claude_hotkey: Shortcut::ClaudeTask.default_hotkey().to_string(),
            hidden_pills: Vec::new(),
            pinned_apps: None,
            windows_pins_pending: true,
            start_pins_pending: true,
            start_pins: None,
            claude: ClaudeSettings::default(),
            unknown_lines: String::new(),
        }
    }
}

impl Settings {
    pub(crate) const FILE_NAME: &str = "settings.toml";

    pub(crate) fn load_or_create(path: &Path) -> io::Result<Loaded> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let loaded = Self::parse_bytes(&bytes);
                if loaded.broken {
                    let _retried_before_saving = keep_broken_copy(path, &bytes);
                }
                Ok(loaded)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let _created = Self::default().save(path);
                Ok(Loaded {
                    settings: Self::default(),
                    broken: false,
                })
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_language(path: &Path) -> LanguageChoice {
        std::fs::read(path).map_or_default(|bytes| Self::parse_bytes(&bytes).settings.language)
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        keep_a_copy_if_broken(path)?;
        durable_file::replace(path, self.to_toml().as_bytes())
    }

    pub(crate) fn hotkey(&self, shortcut: Shortcut) -> Hotkey {
        let text = match shortcut {
            Shortcut::FirstPanel => &self.hotkey,
            Shortcut::Clipboard => &self.clipboard_hotkey,
            Shortcut::ClaudeTask => &self.claude_hotkey,
        };
        Hotkey::parse(text).unwrap_or(shortcut.default_hotkey())
    }

    /// Tells whether it was another one.
    pub(crate) fn set_hotkey(&mut self, shortcut: Shortcut, hotkey: Hotkey) -> bool {
        let text = hotkey.to_string();
        let before = std::mem::replace(self.hotkey_text(shortcut), text);
        before != *self.hotkey_text(shortcut)
    }

    const fn hotkey_text(&mut self, shortcut: Shortcut) -> &mut String {
        match shortcut {
            Shortcut::FirstPanel => &mut self.hotkey,
            Shortcut::Clipboard => &mut self.clipboard_hotkey,
            Shortcut::ClaudeTask => &mut self.claude_hotkey,
        }
    }

    pub(crate) fn shows_pill(&self, id: &str) -> bool {
        !self.hidden_pills.iter().any(|hidden| hidden == id)
    }

    pub(crate) fn set_pill_shown(&mut self, id: &str, shown: bool) {
        self.hidden_pills.retain(|hidden| hidden != id);
        if !shown {
            self.hidden_pills.push(id.to_owned());
        }
    }

    fn to_toml(&self) -> String {
        let hidden: Vec<String> = self.hidden_pills.iter().map(|id| quoted(id)).collect();
        let pinned = self
            .pinned_apps
            .as_ref()
            .map_or_else(String::new, |pinned| {
                let pinned: Vec<String> = pinned.iter().map(|launch| quoted(launch)).collect();
                let pending = if self.windows_pins_pending {
                    "windows_pins_pending = true\n"
                } else {
                    ""
                };
                format!("pinned_apps = [{}]\n{pending}", pinned.join(", "))
            });
        let start_pins = self.start_pins.as_ref().map_or_else(String::new, |pins| {
            let pins: Vec<String> = pins.iter().map(|id| quoted(id)).collect();
            let pending = if self.start_pins_pending {
                "start_pins_pending = true\n"
            } else {
                ""
            };
            format!("start_pins = [{}]\n{pending}", pins.join(", "))
        });
        format!(
            "start_with_windows = {}\nusage_alerts = {}\nown_taskbar = {}\ntaskbar_islands = {}\ncount_notifications = {}\nshow_calendar = {}\nwindows_key_opens_start = {}\nshow_recent_files = {}\ncheck_for_updates = {}\nlanguage = {}\nhotkey = {}\nclipboard_hotkey = {}\nclaude_hotkey = {}\nhidden_pills = [{}]\n{pinned}{start_pins}{}{}",
            self.start_with_windows,
            self.usage_alerts,
            self.own_taskbar,
            self.taskbar_islands,
            self.count_notifications,
            self.show_calendar,
            self.windows_key_opens_start,
            self.show_recent_files,
            self.check_for_updates,
            quoted(self.language.id()),
            quoted(&self.hotkey),
            quoted(&self.clipboard_hotkey),
            quoted(&self.claude_hotkey),
            hidden.join(", "),
            self.claude.to_toml(),
            self.unknown_lines
        )
    }

    fn parse_bytes(bytes: &[u8]) -> Loaded {
        let text = String::from_utf8_lossy(bytes);
        let readable = std::str::from_utf8(bytes).is_ok();
        let parsed = Self::parse(&text);
        Loaded {
            broken: parsed.broken || !readable || is_blank(bytes),
            ..parsed
        }
    }

    fn parse(text: &str) -> Loaded {
        let (table, broken) = match text.parse::<Table>() {
            Ok(table) => {
                let broken = has_unusable_values(&table);
                (table, broken)
            }
            Err(_) => (readable_lines(text), true),
        };
        Loaded {
            settings: Self {
                unknown_lines: unknown_lines(text),
                ..Self::from_table(&table)
            },
            broken,
        }
    }

    fn from_table(table: &Table) -> Self {
        let mut settings = Self::default();
        read_flag(
            table,
            "start_with_windows",
            &mut settings.start_with_windows,
        );
        read_flag(table, "usage_alerts", &mut settings.usage_alerts);
        read_flag(table, "own_taskbar", &mut settings.own_taskbar);
        read_flag(table, "taskbar_islands", &mut settings.taskbar_islands);
        read_flag(
            table,
            "count_notifications",
            &mut settings.count_notifications,
        );
        read_flag(table, "show_calendar", &mut settings.show_calendar);
        read_flag(
            table,
            "windows_key_opens_start",
            &mut settings.windows_key_opens_start,
        );
        read_flag(table, "show_recent_files", &mut settings.show_recent_files);
        read_flag(table, "check_for_updates", &mut settings.check_for_updates);
        if let Some(pins) = text_list(table, "start_pins") {
            settings.start_pins = Some(pins);
            settings.start_pins_pending = false;
            read_flag(
                table,
                "start_pins_pending",
                &mut settings.start_pins_pending,
            );
        }
        if let Some(language) = table.get(LANGUAGE).and_then(language_choice) {
            settings.language = language;
        }
        for (key, shortcut) in HOTKEYS {
            if let Some(hotkey) = table.get(key).and_then(Value::as_str) {
                hotkey.clone_into(settings.hotkey_text(shortcut));
            }
        }
        if let Some(hidden) = text_list(table, "hidden_pills") {
            settings.hidden_pills = hidden;
        }
        if let Some(pinned) = text_list(table, "pinned_apps") {
            settings.pinned_apps = Some(pinned);
            settings.windows_pins_pending = false;
            read_flag(
                table,
                "windows_pins_pending",
                &mut settings.windows_pins_pending,
            );
        }
        settings.claude = ClaudeSettings::from_table(table);
        settings
    }
}

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) settings: Settings,
    pub(crate) broken: bool,
}

fn is_blank(bytes: &[u8]) -> bool {
    bytes.trim_ascii().is_empty()
}

fn keep_a_copy_if_broken(path: &Path) -> io::Result<()> {
    match std::fs::read(path) {
        Ok(bytes) if Settings::parse_bytes(&bytes).broken => keep_broken_copy(path, &bytes),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn keep_broken_copy(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if is_blank(bytes) {
        return Ok(());
    }
    for number in 1..=MAX_BROKEN_COPIES {
        let copy = path.with_file_name(broken_copy_name(number));
        match std::fs::read(&copy) {
            Ok(kept) if kept == bytes => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return std::fs::write(&copy, bytes).inspect_err(|_| {
                    let _removed = std::fs::remove_file(&copy);
                });
            }
            Ok(_) | Err(_) => {}
        }
    }
    Err(io::Error::other("every name for a copy is taken"))
}

fn has_unusable_values(table: &Table) -> bool {
    let unusable =
        |key: &str, usable: fn(&Value) -> bool| table.get(key).is_some_and(|value| !usable(value));
    FLAGS.iter().any(|key| unusable(key, Value::is_bool))
        || LISTS.iter().any(|key| unusable(key, is_text_list))
        || HOTKEYS.iter().any(|(key, _)| unusable(key, is_hotkey))
        || unusable(LANGUAGE, |value| language_choice(value).is_some())
        || unusable(CLAUDE_MASCOT, |value| mascot_of(value).is_some())
        || unusable(CLAUDE_LOOK, |value| look_of(value).is_some())
        || unusable(CLAUDE_OPENS_IN, |value| place_of(value).is_some())
}

fn language_choice(value: &Value) -> Option<LanguageChoice> {
    LanguageChoice::from_id(value.as_str()?)
}

fn mascot_of(value: &Value) -> Option<Mascot> {
    Mascot::from_id(value.as_str()?)
}

fn look_of(value: &Value) -> Option<usize> {
    usize::try_from(value.as_integer()?).ok()
}

const fn id_of_place(place: TaskPlace) -> &'static str {
    match place {
        TaskPlace::App => "app",
        TaskPlace::Terminal => "terminal",
    }
}

fn place_of(value: &Value) -> Option<TaskPlace> {
    [TaskPlace::App, TaskPlace::Terminal]
        .into_iter()
        .find(|place| value.as_str() == Some(id_of_place(*place)))
}

fn is_text_list(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_str))
}

fn is_hotkey(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| Hotkey::parse(text).is_ok())
}

fn broken_copy_name(number: u32) -> String {
    match number {
        1 => "settings.invalid.toml".to_owned(),
        _ => format!("settings.invalid-{number}.toml"),
    }
}

fn readable_lines(text: &str) -> Table {
    text.lines()
        .filter_map(|line| line.parse::<Table>().ok())
        .flatten()
        .collect()
}

/// Every version writes one setting per line, which is what makes this enough.
fn unknown_lines(text: &str) -> String {
    text.lines()
        .filter(|line| {
            line.parse::<Table>()
                .is_ok_and(|table| !table.is_empty() && !table.keys().any(|key| is_known(key)))
        })
        .flat_map(|line| [line, "\n"])
        .collect()
}

fn is_known(key: &str) -> bool {
    FLAGS.contains(&key)
        || LISTS.contains(&key)
        || HOTKEYS.iter().any(|(known, _)| *known == key)
        || [LANGUAGE, CLAUDE_MASCOT, CLAUDE_LOOK, CLAUDE_OPENS_IN].contains(&key)
}

fn read_flag(table: &Table, key: &str, flag: &mut bool) {
    if let Some(value) = table.get(key).and_then(Value::as_bool) {
        *flag = value;
    }
}

fn text_list(table: &Table, key: &str) -> Option<Vec<String>> {
    let items = table.get(key)?.as_array()?;
    Some(
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

fn quoted(text: &str) -> String {
    let escaped: String = text
        .chars()
        .filter(|character| !character.is_control())
        .flat_map(|character| match character {
            '"' | '\\' => vec!['\\', character],
            other => vec![other],
        })
        .collect();
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Settings {
        Settings::parse(text).settings
    }

    #[test]
    fn default_file_parses_to_the_defaults() {
        assert_eq!(parsed(&Settings::default().to_toml()), Settings::default());
    }

    #[test]
    fn start_with_windows_is_read() {
        let settings = parsed("start_with_windows = true");
        assert!(settings.start_with_windows);
    }

    #[test]
    fn the_hotkey_is_read_as_written() {
        let settings = parsed("hotkey = \"Win+Shift+F9\"");
        assert_eq!(settings.hotkey, "Win+Shift+F9");
    }

    #[test]
    fn saving_and_loading_keeps_every_setting() {
        let mut settings = Settings {
            start_with_windows: true,
            usage_alerts: false,
            own_taskbar: false,
            taskbar_islands: true,
            count_notifications: true,
            show_calendar: false,
            windows_key_opens_start: false,
            show_recent_files: false,
            check_for_updates: false,
            language: LanguageChoice::English,
            hotkey: "Ctrl+Shift+\"odd\\".to_owned(),
            clipboard_hotkey: "Ctrl+Alt+V".to_owned(),
            claude_hotkey: "Ctrl+Alt+C".to_owned(),
            hidden_pills: Vec::new(),
            pinned_apps: Some(vec![
                r"C:\Apps\Editor.lnk".to_owned(),
                "shell:AppsFolder\\Example!App".to_owned(),
            ]),
            windows_pins_pending: true,
            start_pins_pending: true,
            start_pins: Some(vec!["Example.App_abc!Main".to_owned()]),
            claude: ClaudeSettings {
                is_on: true,
                mascots: false,
                motion: false,
                cards: false,
                finish_cards: false,
                mascot: Mascot::Cat,
                look: Some(5),
                opens_in: TaskPlace::Terminal,
            },
            unknown_lines: "clock_seconds = true\n".to_owned(),
        };
        settings.set_pill_shown("github", false);
        settings.set_pill_shown("limits", false);
        settings.set_pill_shown("limits", true);
        assert_eq!(parsed(&settings.to_toml()), settings);
        assert!(!settings.shows_pill("github"));
        assert!(settings.shows_pill("limits"));
    }

    #[test]
    fn pins_from_before_are_complete_unless_the_file_says_otherwise() {
        assert!(!parsed("pinned_apps = []").windows_pins_pending);
        assert!(parsed("pinned_apps = []\nwindows_pins_pending = true").windows_pins_pending);
        assert!(parsed("").windows_pins_pending);
        assert!(!parsed("start_pins = []").start_pins_pending);
        assert!(parsed("start_pins = []\nstart_pins_pending = true").start_pins_pending);
        assert!(parsed("").start_pins_pending);
    }

    #[test]
    fn an_unreadable_hotkey_falls_back_to_the_default() {
        let settings = parsed("hotkey = \"Shift+B\"\nclipboard_hotkey = \"V\"");
        assert_eq!(settings.hotkey(Shortcut::FirstPanel), Hotkey::DEFAULT);
        assert_eq!(
            settings.hotkey(Shortcut::Clipboard),
            Shortcut::Clipboard.default_hotkey()
        );
    }

    #[test]
    fn the_own_taskbar_starts_on_and_islands_off() {
        let settings = Settings::default();
        assert!(settings.own_taskbar);
        assert!(!settings.taskbar_islands);
    }

    #[test]
    fn missing_keys_take_their_default() {
        assert_eq!(parsed(""), Settings::default());
    }

    #[test]
    fn what_a_newer_version_wrote_is_written_back() {
        let newer = "clock_seconds = true\nstart_with_windows = true\n\n# a note\naccents = [\"blue\", \"red\"]";
        let mut settings = parsed(newer);
        assert!(settings.start_with_windows);
        settings.usage_alerts = false;
        let saved = settings.to_toml();
        assert!(saved.ends_with("clock_seconds = true\naccents = [\"blue\", \"red\"]\n"));
        assert_eq!(parsed(&saved), settings);
        assert_eq!(parsed(&saved).to_toml(), saved);
    }

    #[test]
    fn a_broken_file_also_keeps_what_a_newer_version_wrote() {
        let parsed = Settings::parse("clock_seconds = true\nhotkey = \"Ctrl+");
        assert!(parsed.broken);
        assert!(
            parsed
                .settings
                .to_toml()
                .ends_with("clock_seconds = true\n")
        );
    }

    #[test]
    fn every_setting_the_file_holds_is_known() {
        let settings = Settings {
            pinned_apps: Some(Vec::new()),
            start_pins: Some(Vec::new()),
            claude: ClaudeSettings {
                look: Some(1),
                ..ClaudeSettings::default()
            },
            ..Settings::default()
        };
        let table: Table = settings.to_toml().parse().expect("valid file");
        assert_eq!(table.len(), FLAGS.len() + LISTS.len() + HOTKEYS.len() + 4);
        assert!(table.keys().all(|key| is_known(key)));
    }

    #[test]
    fn a_mascot_only_takes_a_look_it_has() {
        let look = |mascot: &str| {
            parsed(&format!("claude_mascot = \"{mascot}\"\nclaude_look = 5"))
                .claude
                .look
        };
        assert_eq!(look("cat"), Some(5));
        assert_eq!(look("fox"), None);
        assert!(Settings::parse("claude_mascot = \"dragon\"").broken);
    }

    #[test]
    fn a_value_of_the_wrong_type_keeps_only_that_default() {
        let settings =
            parsed("start_with_windows = \"yes\"\nusage_alerts = false\nown_taskbar = false");
        assert!(!settings.start_with_windows);
        assert!(!settings.usage_alerts);
        assert!(!settings.own_taskbar);
    }

    #[test]
    fn a_broken_line_keeps_the_readable_lines() {
        let parsed = Settings::parse(
            "usage_alerts = false\nstart_with_windows = \nhidden_pills = [\"github\"]\nhotkey = \"Ctrl+Alt+K",
        );
        assert!(parsed.broken);
        assert!(!parsed.settings.usage_alerts);
        assert!(!parsed.settings.start_with_windows);
        assert!(!parsed.settings.shows_pill("github"));
        assert_eq!(parsed.settings.hotkey, Hotkey::DEFAULT.to_string());
    }

    #[test]
    fn a_valid_file_is_not_broken() {
        assert!(!Settings::parse(&Settings::default().to_toml()).broken);
    }

    #[test]
    fn a_broken_file_is_copied_before_anything_overwrites_it() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-broken-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let broken = "own_taskbar = false\nhotkey = \"Ctrl+\n";
        std::fs::write(&path, broken).expect("seeded");

        let settings = Settings::load_or_create(&path).expect("read").settings;

        assert!(!settings.own_taskbar);
        assert_eq!(
            std::fs::read_to_string(folder.join(broken_copy_name(1))).expect("copied"),
            broken
        );
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_second_broken_file_keeps_the_first_copy() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-twice-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        for broken in [
            "hotkey = \"first\n",
            "hotkey = \"second\n",
            "hotkey = \"second\n",
        ] {
            std::fs::write(&path, broken).expect("seeded");
            assert!(Settings::load_or_create(&path).expect("read").broken);
        }

        let copy = |number| std::fs::read_to_string(folder.join(broken_copy_name(number)));
        assert_eq!(copy(1).expect("first"), "hotkey = \"first\n");
        assert_eq!(copy(2).expect("second"), "hotkey = \"second\n");
        assert!(copy(3).is_err());
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_broken_file_is_not_replaced_until_a_copy_exists() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-no-copy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let broken = "hotkey = \"first\n";
        std::fs::write(&path, broken).expect("seeded");
        for number in 1..=MAX_BROKEN_COPIES {
            std::fs::write(folder.join(broken_copy_name(number)), "taken").expect("seeded");
        }

        assert!(Settings::default().save(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("kept"), broken);

        std::fs::remove_file(folder.join(broken_copy_name(7))).expect("freed");
        Settings::default().save(&path).expect("saved");
        assert_eq!(
            std::fs::read_to_string(folder.join(broken_copy_name(7))).expect("copied"),
            broken
        );
        assert!(!Settings::load_or_create(&path).expect("read").broken);
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_value_that_cannot_be_used_counts_as_broken() {
        for text in [
            "usage_alerts = \"yes\"",
            "hotkey = \"Shift+B\"",
            "pinned_apps = \"C:/app.exe\"",
            "hidden_pills = [1]",
            "language = \"fr\"",
        ] {
            assert!(Settings::parse(text).broken, "{text}");
        }
        assert!(!Settings::parse("theme = 3").broken);
    }

    #[test]
    fn a_file_in_another_encoding_keeps_the_readable_lines_and_a_copy() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-ansi-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let ansi = b"own_taskbar = false\npinned_apps = ['C:\\Dise\xF1o\\app.exe']\n";
        std::fs::write(&path, ansi).expect("seeded");

        let settings = Settings::load_or_create(&path).expect("read").settings;

        assert!(!settings.own_taskbar);
        assert_eq!(
            std::fs::read(folder.join(broken_copy_name(1))).expect("copy"),
            ansi
        );
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_utf16_file_loads_the_defaults_and_keeps_a_copy() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-utf16-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let utf16: Vec<u8> = "\u{FEFF}own_taskbar = false\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&path, &utf16).expect("seeded");

        let settings = Settings::load_or_create(&path).expect("read").settings;

        assert_eq!(settings, Settings::default());
        assert!(folder.join(broken_copy_name(1)).exists());
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_valid_file_leaves_no_copy() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-valid-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        std::fs::write(&path, "own_taskbar = false\n").expect("seeded");

        let _settings = Settings::load_or_create(&path).expect("read").settings;

        assert!(!folder.join(broken_copy_name(1)).exists());
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn an_empty_file_counts_as_broken_and_leaves_no_copy() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-empty-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        for empty in ["", " \r\n"] {
            std::fs::write(&path, empty).expect("seeded");

            let loaded = Settings::load_or_create(&path).expect("read");

            assert!(loaded.broken);
            assert_eq!(loaded.settings, Settings::default());
            assert_eq!(std::fs::read_to_string(&path).expect("kept"), empty);
        }
        assert!(!folder.join(broken_copy_name(1)).exists());
        Settings::default().save(&path).expect("saved");
        assert!(!Settings::load_or_create(&path).expect("read").broken);
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn a_byte_order_mark_does_not_break_the_file() {
        let loaded = Settings::parse_bytes("\u{FEFF}own_taskbar = false\n".as_bytes());
        assert!(!loaded.broken);
        assert!(!loaded.settings.own_taskbar);
    }

    #[test]
    fn a_missing_file_is_created_with_the_defaults() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let _ = std::fs::remove_file(&path);

        let settings = Settings::load_or_create(&path).expect("created").settings;

        assert_eq!(settings, Settings::default());
        assert_eq!(
            std::fs::read_to_string(&path).expect("written"),
            Settings::default().to_toml()
        );
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn an_existing_file_is_read_and_left_untouched() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-keep-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        std::fs::write(&path, "start_with_windows = true\n").expect("seeded");

        let settings = Settings::load_or_create(&path).expect("read").settings;

        assert!(settings.start_with_windows);
        assert_eq!(
            std::fs::read_to_string(&path).expect("still there"),
            "start_with_windows = true\n"
        );
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }
}
