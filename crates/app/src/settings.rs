use std::io;
use std::path::Path;

use refined_windows_core::hotkey::Hotkey;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent on or off setting in the file"
)]
pub(crate) struct Settings {
    pub(crate) start_with_windows: bool,
    pub(crate) usage_alerts: bool,
    pub(crate) own_taskbar: bool,
    pub(crate) taskbar_islands: bool,
    pub(crate) hotkey: String,
    pub(crate) hidden_pills: Vec<String>,
    pub(crate) pinned_apps: Option<Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            usage_alerts: true,
            own_taskbar: true,
            taskbar_islands: false,
            hotkey: Hotkey::DEFAULT.to_string(),
            hidden_pills: Vec::new(),
            pinned_apps: None,
        }
    }
}

impl Settings {
    pub(crate) const FILE_NAME: &str = "settings.toml";

    pub(crate) fn load_or_create(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse_or_default(&text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                std::fs::write(path, Self::default().to_toml())?;
                Ok(Self::default())
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        let draft = path.with_extension("toml.new");
        std::fs::write(&draft, self.to_toml())?;
        std::fs::rename(&draft, path)
    }

    pub(crate) fn hotkey(&self) -> Hotkey {
        Hotkey::parse(&self.hotkey).unwrap_or(Hotkey::DEFAULT)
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
                format!("pinned_apps = [{}]\n", pinned.join(", "))
            });
        format!(
            "start_with_windows = {}\nusage_alerts = {}\nown_taskbar = {}\ntaskbar_islands = {}\nhotkey = {}\nhidden_pills = [{}]\n{pinned}",
            self.start_with_windows,
            self.usage_alerts,
            self.own_taskbar,
            self.taskbar_islands,
            quoted(&self.hotkey),
            hidden.join(", ")
        )
    }

    fn parse_or_default(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }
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

    #[test]
    fn default_file_parses_to_the_defaults() {
        assert_eq!(
            Settings::parse_or_default(&Settings::default().to_toml()),
            Settings::default()
        );
    }

    #[test]
    fn start_with_windows_is_read() {
        let settings = Settings::parse_or_default("start_with_windows = true");
        assert!(settings.start_with_windows);
    }

    #[test]
    fn the_hotkey_is_read_as_written() {
        let settings = Settings::parse_or_default("hotkey = \"Win+Shift+F9\"");
        assert_eq!(settings.hotkey, "Win+Shift+F9");
    }

    #[test]
    fn saving_and_loading_keeps_every_setting() {
        let mut settings = Settings {
            start_with_windows: true,
            usage_alerts: false,
            own_taskbar: false,
            taskbar_islands: true,
            hotkey: "Ctrl+Shift+\"odd\\".to_owned(),
            hidden_pills: Vec::new(),
            pinned_apps: Some(vec![
                r"C:\Apps\Editor.lnk".to_owned(),
                "shell:AppsFolder\\Example!App".to_owned(),
            ]),
        };
        settings.set_pill_shown("github", false);
        settings.set_pill_shown("limits", false);
        settings.set_pill_shown("limits", true);
        assert_eq!(Settings::parse_or_default(&settings.to_toml()), settings);
        assert!(!settings.shows_pill("github"));
        assert!(settings.shows_pill("limits"));
    }

    #[test]
    fn an_unreadable_hotkey_falls_back_to_the_default() {
        let settings = Settings::parse_or_default("hotkey = \"Shift+B\"");
        assert_eq!(settings.hotkey(), Hotkey::DEFAULT);
    }

    #[test]
    fn the_own_taskbar_starts_on_and_islands_off() {
        let settings = Settings::default();
        assert!(settings.own_taskbar);
        assert!(!settings.taskbar_islands);
    }

    #[test]
    fn missing_keys_take_their_default() {
        assert_eq!(Settings::parse_or_default(""), Settings::default());
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let settings = Settings::parse_or_default("start_with_windows = true\ntheme = \"dark\"");
        assert!(settings.start_with_windows);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults() {
        assert_eq!(
            Settings::parse_or_default("start_with_windows = "),
            Settings::default()
        );
        assert_eq!(
            Settings::parse_or_default("start_with_windows = \"yes\""),
            Settings::default()
        );
    }

    #[test]
    fn a_missing_file_is_created_with_the_defaults() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let path = folder.join(Settings::FILE_NAME);
        let _ = std::fs::remove_file(&path);

        let settings = Settings::load_or_create(&path).expect("created");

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

        let settings = Settings::load_or_create(&path).expect("read");

        assert!(settings.start_with_windows);
        assert_eq!(
            std::fs::read_to_string(&path).expect("still there"),
            "start_with_windows = true\n"
        );
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }
}
