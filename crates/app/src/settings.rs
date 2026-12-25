use std::io;
use std::path::Path;

use refined_windows_core::hotkey::Hotkey;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) start_with_windows: bool,
    pub(crate) hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            hotkey: Hotkey::DEFAULT.to_string(),
        }
    }
}

impl Settings {
    pub(crate) const FILE_NAME: &str = "settings.toml";
    const DEFAULT_FILE: &str = "start_with_windows = false\nhotkey = \"Ctrl+Alt+B\"\n";

    pub(crate) fn load_or_create(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse_or_default(&text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                std::fs::write(path, Self::DEFAULT_FILE)?;
                Ok(Self::default())
            }
            Err(error) => Err(error),
        }
    }

    fn parse_or_default(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses_to_the_defaults() {
        assert_eq!(
            Settings::parse_or_default(Settings::DEFAULT_FILE),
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
            Settings::DEFAULT_FILE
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
