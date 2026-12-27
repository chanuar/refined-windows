use windows::Win32::Globalization::{GetLocaleInfoEx, GetUserDefaultUILanguage, LOCALE_SSHORTTIME};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{PCWSTR, w};

use crate::paths;
use crate::settings::Settings;

const PRIMARY_LANGUAGE_BITS: u16 = 0x3FF;
const SPANISH: u16 = 0x0A;
const LONGEST_TIME_FORMAT: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    Spanish,
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hours {
    Twelve,
    TwentyFour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Locale {
    pub(crate) language: Language,
    pub(crate) hours: Hours,
}

impl Locale {
    pub(crate) fn of_windows() -> Self {
        Self {
            language: language_of_windows(),
            hours: hours_of_windows(),
        }
    }

    pub(crate) fn of_settings_file() -> Self {
        let choice = paths::data_folder()
            .map_or_default(|folder| Settings::read_language(&folder.join(Settings::FILE_NAME)));
        Self::of_windows().with(choice)
    }

    pub(crate) const fn with(self, choice: LanguageChoice) -> Self {
        let language = match choice {
            LanguageChoice::Automatic => self.language,
            LanguageChoice::Spanish => Language::Spanish,
            LanguageChoice::English => Language::English,
        };
        Self { language, ..self }
    }

    pub(crate) const fn pick<T: Copy>(self, spanish: T, english: T) -> T {
        match self.language {
            Language::Spanish => spanish,
            Language::English => english,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum LanguageChoice {
    #[default]
    Automatic,
    Spanish,
    English,
}

impl LanguageChoice {
    const ALL: [Self; 3] = [Self::Automatic, Self::Spanish, Self::English];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Automatic => "auto",
            Self::Spanish => "es",
            Self::English => "en",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }

    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Automatic => Self::Spanish,
            Self::Spanish => Self::English,
            Self::English => Self::Automatic,
        }
    }

    pub(crate) const fn name(self, locale: Locale) -> &'static str {
        match self {
            Self::Automatic => locale.pick("Automático", "Automatic"),
            Self::Spanish => "Español",
            Self::English => "English",
        }
    }
}

fn language_of_windows() -> Language {
    // SAFETY: the function takes no arguments and only reads the settings of the user.
    language_of(unsafe { GetUserDefaultUILanguage() })
}

const fn language_of(id: u16) -> Language {
    if id & PRIMARY_LANGUAGE_BITS == SPANISH {
        Language::Spanish
    } else {
        Language::English
    }
}

fn hours_of_windows() -> Hours {
    let format = chosen_time_format().unwrap_or_else(time_format_of_the_language);
    hours_of(&format)
}

/// `GetLocaleInfoEx` keeps the format the program started with, so a change is only seen here.
fn chosen_time_format() -> Option<String> {
    let mut format = [0u16; LONGEST_TIME_FORMAT];
    let mut size = u32::try_from(size_of_val(&format)).ok()?;
    // SAFETY: the names are static and `format` is writable for `size` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\International"),
            w!("sShortTime"),
            RRF_RT_REG_SZ,
            None,
            Some(format.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    read.ok().ok()?;
    let end = format.iter().position(|&unit| unit == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&format[..end]))
}

fn time_format_of_the_language() -> String {
    let mut format = [0; LONGEST_TIME_FORMAT];
    // SAFETY: a null name asks for the locale of the user, and `format` is writable for its
    // whole length.
    let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut format)) };
    let written = usize::try_from(length)
        .ok()
        .and_then(|length| format.get(..length))
        .unwrap_or_default();
    String::from_utf16_lossy(written)
}

fn hours_of(time_format: &str) -> Hours {
    if time_format.contains('h') {
        Hours::Twelve
    } else {
        Hours::TwentyFour
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SPANISH: Locale = Locale {
        language: Language::Spanish,
        hours: Hours::TwentyFour,
    };

    pub(crate) const ENGLISH: Locale = Locale {
        language: Language::English,
        hours: Hours::Twelve,
    };

    #[test]
    fn every_spanish_is_spanish_and_any_other_language_is_english() {
        for spanish in [0x0C0A, 0x040A, 0x080A, 0x540A] {
            assert_eq!(language_of(spanish), Language::Spanish);
        }
        for other in [0x0409, 0x0809, 0x0407, 0x0403] {
            assert_eq!(language_of(other), Language::English);
        }
    }

    #[test]
    fn the_clock_follows_the_time_format_of_windows() {
        assert_eq!(hours_of("h:mm tt"), Hours::Twelve);
        assert_eq!(hours_of("H:mm"), Hours::TwentyFour);
        assert_eq!(hours_of("HH:mm"), Hours::TwentyFour);
        assert_eq!(hours_of(""), Hours::TwentyFour);
    }

    #[test]
    fn automatic_follows_windows_and_a_choice_wins_over_it() {
        assert_eq!(ENGLISH.with(LanguageChoice::Automatic), ENGLISH);
        assert_eq!(
            ENGLISH.with(LanguageChoice::Spanish).language,
            Language::Spanish
        );
        assert_eq!(ENGLISH.with(LanguageChoice::Spanish).hours, Hours::Twelve);
    }

    #[test]
    fn pressing_the_language_goes_through_every_choice() {
        let mut choice = LanguageChoice::default();
        let mut seen = Vec::new();
        for _ in LanguageChoice::ALL {
            seen.push(choice);
            choice = choice.next();
        }
        assert_eq!(seen, LanguageChoice::ALL);
        assert_eq!(choice, LanguageChoice::default());
    }

    #[test]
    fn every_choice_is_read_back_from_its_id() {
        for choice in LanguageChoice::ALL {
            assert_eq!(LanguageChoice::from_id(choice.id()), Some(choice));
        }
        assert_eq!(LanguageChoice::from_id("fr"), None);
    }
}
