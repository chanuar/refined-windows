use std::fmt;

/// What a shortcut of the app opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    FirstPanel,
    Clipboard,
    ClaudeTask,
}

impl Shortcut {
    pub const ALL: [Self; 3] = [Self::FirstPanel, Self::Clipboard, Self::ClaudeTask];

    pub const fn default_hotkey(self) -> Hotkey {
        match self {
            Self::FirstPanel => Hotkey::DEFAULT,
            Self::Clipboard => windows_and_alt('V'),
            Self::ClaudeTask => windows_and_alt('C'),
        }
    }
}

const fn windows_and_alt(letter: char) -> Hotkey {
    Hotkey {
        modifiers: Modifiers::WINDOWS.with(Modifiers::ALT),
        key: Key::Letter(letter),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const ALT: Self = Self(1);
    pub const CONTROL: Self = Self(2);
    pub const SHIFT: Self = Self(4);
    pub const WINDOWS: Self = Self(8);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x0F)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Letter(char),
    Digit(char),
    Function(u8),
    Space,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    Empty,
    UnknownPart(String),
    MissingKey,
    TwoKeys,
    NoModifier,
}

impl Hotkey {
    pub const DEFAULT: Self = Self {
        modifiers: Modifiers::CONTROL.with(Modifiers::ALT),
        key: Key::Letter('B'),
    };

    pub fn parse(text: &str) -> Result<Self, HotkeyError> {
        let parts: Vec<&str> = text
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(HotkeyError::Empty);
        }
        let mut modifiers = Modifiers::default();
        let mut key = None;
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers = modifiers.with(Modifiers::CONTROL),
                "alt" => modifiers = modifiers.with(Modifiers::ALT),
                "shift" | "mayús" | "mayus" => modifiers = modifiers.with(Modifiers::SHIFT),
                "win" | "windows" => modifiers = modifiers.with(Modifiers::WINDOWS),
                _ => {
                    let parsed =
                        parse_key(part).ok_or_else(|| HotkeyError::UnknownPart(part.to_owned()))?;
                    if key.replace(parsed).is_some() {
                        return Err(HotkeyError::TwoKeys);
                    }
                }
            }
        }
        let key = key.ok_or(HotkeyError::MissingKey)?;
        let real_modifier = Modifiers::CONTROL
            .with(Modifiers::ALT)
            .with(Modifiers::WINDOWS);
        if modifiers.bits() & real_modifier.bits() == 0 {
            return Err(HotkeyError::NoModifier);
        }
        Ok(Self { modifiers, key })
    }

    pub fn from_virtual_key(modifiers: Modifiers, virtual_key: u16) -> Result<Self, HotkeyError> {
        let key = match virtual_key {
            0x20 => Key::Space,
            0x30..=0x39 => Key::Digit(char::from(u8::try_from(virtual_key).unwrap_or(b'0'))),
            0x41..=0x5A => Key::Letter(char::from(u8::try_from(virtual_key).unwrap_or(b'A'))),
            0x70..=0x87 => Key::Function(u8::try_from(virtual_key - 0x6F).unwrap_or(1)),
            _ => return Err(HotkeyError::MissingKey),
        };
        let real_modifier = Modifiers::CONTROL
            .with(Modifiers::ALT)
            .with(Modifiers::WINDOWS);
        if modifiers.bits() & real_modifier.bits() == 0 {
            return Err(HotkeyError::NoModifier);
        }
        Ok(Self { modifiers, key })
    }

    pub fn virtual_key(self) -> u16 {
        match self.key {
            Key::Letter(letter) | Key::Digit(letter) => {
                u16::from(u8::try_from(letter).unwrap_or(b'B'))
            }
            Key::Function(number) => 0x6F + u16::from(number),
            Key::Space => 0x20,
        }
    }
}

fn parse_key(part: &str) -> Option<Key> {
    let upper = part.to_ascii_uppercase();
    let mut characters = upper.chars();
    match (characters.next(), characters.next()) {
        (Some(letter), None) if letter.is_ascii_uppercase() => return Some(Key::Letter(letter)),
        (Some(digit), None) if digit.is_ascii_digit() => return Some(Key::Digit(digit)),
        _ => {}
    }
    if upper == "SPACE" || upper == "ESPACIO" {
        return Some(Key::Space);
    }
    let number: u8 = upper.strip_prefix('F')?.parse().ok()?;
    (1..=24).contains(&number).then_some(Key::Function(number))
}

impl fmt::Display for Hotkey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (Modifiers::WINDOWS, "Win"),
            (Modifiers::CONTROL, "Ctrl"),
            (Modifiers::ALT, "Alt"),
            (Modifiers::SHIFT, "Shift"),
        ];
        for (_, name) in names
            .iter()
            .filter(|(modifier, _)| self.modifiers.contains(*modifier))
        {
            write!(formatter, "{name}+")?;
        }
        match self.key {
            Key::Letter(letter) | Key::Digit(letter) => write!(formatter, "{letter}"),
            Key::Function(number) => write!(formatter, "F{number}"),
            Key::Space => write!(formatter, "Space"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_reads_back_as_ctrl_alt_b() {
        assert_eq!(Hotkey::parse("Ctrl+Alt+B"), Ok(Hotkey::DEFAULT));
        assert_eq!(Hotkey::DEFAULT.to_string(), "Ctrl+Alt+B");
    }

    #[test]
    fn parsing_ignores_case_spaces_and_order() {
        assert_eq!(Hotkey::parse(" b + alt+CTRL "), Ok(Hotkey::DEFAULT));
    }

    #[test]
    fn function_keys_and_digits_are_keys() {
        let hotkey = Hotkey::parse("Win+Shift+F9").expect("valid");
        assert_eq!(hotkey.key, Key::Function(9));
        assert_eq!(hotkey.virtual_key(), 0x78);
        assert_eq!(
            Hotkey::parse("Alt+7").expect("valid").virtual_key(),
            u16::from(b'7')
        );
    }

    #[test]
    fn the_windows_key_goes_first() {
        let clipboard = Shortcut::Clipboard.default_hotkey();
        assert_eq!(clipboard.to_string(), "Win+Alt+V");
        assert_eq!(Hotkey::parse("Win+Alt+V"), Ok(clipboard));
    }

    #[test]
    fn virtual_keys_round_trip() {
        for text in ["Ctrl+Alt+B", "Win+Shift+F9", "Alt+7", "Ctrl+Space"] {
            let hotkey = Hotkey::parse(text).expect("valid");
            assert_eq!(
                Hotkey::from_virtual_key(hotkey.modifiers, hotkey.virtual_key()),
                Ok(hotkey)
            );
        }
    }

    #[test]
    fn modifier_keys_alone_are_not_a_hotkey() {
        let control = Modifiers::CONTROL;
        assert_eq!(
            Hotkey::from_virtual_key(control, 0x11),
            Err(HotkeyError::MissingKey)
        );
        assert_eq!(
            Hotkey::from_virtual_key(Modifiers::SHIFT, u16::from(b'B')),
            Err(HotkeyError::NoModifier)
        );
    }

    #[test]
    fn a_hotkey_needs_one_key_and_a_real_modifier() {
        assert_eq!(Hotkey::parse(""), Err(HotkeyError::Empty));
        assert_eq!(Hotkey::parse("Ctrl+Alt"), Err(HotkeyError::MissingKey));
        assert_eq!(Hotkey::parse("Ctrl+A+B"), Err(HotkeyError::TwoKeys));
        assert_eq!(Hotkey::parse("Shift+B"), Err(HotkeyError::NoModifier));
        assert_eq!(
            Hotkey::parse("Ctrl+Pausa"),
            Err(HotkeyError::UnknownPart("Pausa".to_owned()))
        );
    }
}
