use std::path::PathBuf;
use std::sync::Arc;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
    REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};

use crate::open_windows::take_co_task_string;

const ICON_SETTINGS: PCWSTR = w!(r"Control Panel\NotifyIconSettings");
const MAX_KEY_NAME_CHARACTERS: usize = 256;
const MAX_VALUE_BYTES: u32 = 1 << 20;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const GUID_DIGITS: usize = 32;
const DASH_POSITIONS: [usize; 4] = [8, 13, 18, 23];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TrayKey(pub(crate) String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconIdentity {
    Guid(GUID),
    Number(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegisteredIcon {
    pub(crate) key: TrayKey,
    pub(crate) identity: IconIdentity,
    pub(crate) executable: PathBuf,
    pub(crate) first_tooltip: String,
    pub(crate) image: Option<Arc<[u8]>>,
    pub(crate) promoted: bool,
}

pub(crate) struct IconSettings {
    key: HKEY,
    changed: HANDLE,
}

impl IconSettings {
    pub(crate) fn open() -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the subkey name is static and `key` is a valid out pointer.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                ICON_SETTINGS,
                None,
                KEY_READ,
                &raw mut key,
            )
        };
        opened.ok().ok()?;
        // SAFETY: an unnamed auto-reset event needs no attributes.
        let Ok(changed) = (unsafe { CreateEventW(None, false, false, None) }) else {
            // SAFETY: `key` was opened above and is not used afterwards.
            let _closed = unsafe { RegCloseKey(key) };
            return None;
        };
        let settings = Self { key, changed };
        let _watched = settings.watch();
        Some(settings)
    }

    /// Fails once Windows has deleted the key, even if it made it again.
    pub(crate) fn watch(&self) -> bool {
        // SAFETY: the key and the event stay open for as long as `self`; closing the key ends
        // the notification.
        let armed = unsafe {
            RegNotifyChangeKeyValue(
                self.key,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.changed),
                true,
            )
        };
        armed == ERROR_SUCCESS
    }

    pub(crate) fn take_change(&self) -> bool {
        // SAFETY: the event is open and a zero timeout never blocks.
        unsafe { WaitForSingleObject(self.changed, 0) == WAIT_OBJECT_0 }
    }

    pub(crate) fn icons(&self) -> Vec<RegisteredIcon> {
        let order = icon_order(&self.binary(None, w!("UIOrderList")).unwrap_or_default());
        let mut icons: Vec<RegisteredIcon> = (0..)
            .map_while(|index| self.subkey(index))
            .filter_map(|name| self.icon(name))
            .collect();
        icons.sort_by_key(|icon| {
            order
                .iter()
                .position(|key| *key == icon.key)
                .unwrap_or(usize::MAX)
        });
        icons
    }

    fn subkey(&self, index: u32) -> Option<String> {
        let mut name = [0u16; MAX_KEY_NAME_CHARACTERS];
        let mut length = u32::try_from(name.len()).ok()?;
        // SAFETY: `name` is writable for `length` characters and the key is open.
        let read = unsafe {
            RegEnumKeyExW(
                self.key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &raw mut length,
                None,
                None,
                None,
                None,
            )
        };
        read.ok().ok()?;
        Some(String::from_utf16_lossy(
            name.get(..usize::try_from(length).ok()?)?,
        ))
    }

    fn icon(&self, name: String) -> Option<RegisteredIcon> {
        let subkey = HSTRING::from(&name);
        let identity = self
            .text(&subkey, w!("IconGuid"))
            .and_then(|guid| parse_guid(&guid))
            .map(IconIdentity::Guid)
            .or_else(|| self.number(&subkey, w!("UID")).map(IconIdentity::Number))?;
        let executable = executable_path(&self.text(&subkey, w!("ExecutablePath"))?);
        if matches!(executable.try_exists(), Ok(false)) {
            return None;
        }
        Some(RegisteredIcon {
            identity,
            executable,
            first_tooltip: self
                .text(&subkey, w!("InitialTooltip"))
                .map_or_else(String::new, |tooltip| clean_tooltip(&tooltip)),
            image: self
                .binary(Some(&subkey), w!("IconSnapshot"))
                .filter(|bytes| bytes.starts_with(&PNG_SIGNATURE))
                .map(Arc::from),
            promoted: self.number(&subkey, w!("IsPromoted")) == Some(1),
            key: TrayKey(name),
        })
    }

    fn text(&self, subkey: &HSTRING, value: PCWSTR) -> Option<String> {
        let bytes = self.value(Some(subkey), value, RRF_RT_REG_SZ)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .take_while(|&unit| unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn number(&self, subkey: &HSTRING, value: PCWSTR) -> Option<u32> {
        let bytes = self.value(Some(subkey), value, RRF_RT_REG_DWORD)?;
        bytes.try_into().ok().map(u32::from_le_bytes)
    }

    fn binary(&self, subkey: Option<&HSTRING>, value: PCWSTR) -> Option<Vec<u8>> {
        self.value(subkey, value, RRF_RT_REG_BINARY)
    }

    fn value(
        &self,
        subkey: Option<&HSTRING>,
        value: PCWSTR,
        kind: REG_ROUTINE_FLAGS,
    ) -> Option<Vec<u8>> {
        let subkey = subkey.map_or(PCWSTR::null(), |subkey| PCWSTR(subkey.as_ptr()));
        let mut size = 0;
        // SAFETY: both names outlive the call and only the size is requested.
        let sized = unsafe {
            RegGetValueW(
                self.key,
                subkey,
                value,
                kind,
                None,
                None,
                Some(&raw mut size),
            )
        };
        if sized != ERROR_SUCCESS || size > MAX_VALUE_BYTES {
            return None;
        }
        let mut bytes = vec![0u8; usize::try_from(size).ok()?];
        // SAFETY: `bytes` is writable for `size` bytes and both names outlive the call.
        let read = unsafe {
            RegGetValueW(
                self.key,
                subkey,
                value,
                kind,
                None,
                Some(bytes.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        read.ok().ok()?;
        bytes.truncate(usize::try_from(size).ok()?);
        Some(bytes)
    }
}

impl Drop for IconSettings {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `open` and is not used after this call.
        let _closed = unsafe { RegCloseKey(self.key) };
        // SAFETY: the event was created by `open` and closing the key ended its last user.
        let _closed = unsafe { CloseHandle(self.changed) };
    }
}

fn icon_order(bytes: &[u8]) -> Vec<TrayKey> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&id| TrayKey(u64::from_le_bytes(id).to_string()))
        .collect()
}

fn executable_path(registered: &str) -> PathBuf {
    expand_known_folder(registered).unwrap_or_else(|| PathBuf::from(registered))
}

pub(crate) fn expand_known_folder(path: &str) -> Option<PathBuf> {
    let (folder, rest) = split_known_folder(path)?;
    Some(known_folder(&folder)?.join(rest))
}

pub(crate) fn known_folder(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: `folder` outlives the call; take_co_task_string frees the returned string.
    let path = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }.ok()?;
    take_co_task_string(path).map(PathBuf::from)
}

fn split_known_folder(path: &str) -> Option<(GUID, &str)> {
    let end = path.find('}')?;
    let folder = parse_guid(path.get(..=end)?)?;
    let rest = path.get(end + 1..)?.strip_prefix('\\')?;
    Some((folder, rest))
}

fn parse_guid(text: &str) -> Option<GUID> {
    let inner = text.strip_prefix('{')?.strip_suffix('}')?;
    let well_formed = inner.len() == GUID_DIGITS + DASH_POSITIONS.len()
        && inner.bytes().enumerate().all(|(position, byte)| {
            if DASH_POSITIONS.contains(&position) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    if !well_formed {
        return None;
    }
    u128::from_str_radix(&inner.replace('-', ""), 16)
        .ok()
        .map(GUID::from_u128)
}

pub(crate) fn clean_tooltip(tooltip: &str) -> String {
    let visible: String = tooltip
        .chars()
        .filter(|character| !is_direction_mark(*character) && *character != '\r')
        .collect();
    visible.trim().to_owned()
}

const fn is_direction_mark(character: char) -> bool {
    matches!(
        character,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const PROGRAM_FILES: &str = "{6D809377-6AF0-444B-8957-A3773F02200E}";

    #[test]
    fn a_guid_is_parsed_only_when_well_formed() {
        assert_eq!(
            parse_guid("{01020304-0506-0708-090a-0B0C0D0E0F10}"),
            Some(GUID::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10))
        );
        for text in [
            "",
            "{}",
            "01020304-0506-0708-090a-0B0C0D0E0F10",
            "{0102030405060708090a0B0C0D0E0F10}",
            "{0102030-40506-0708-090a-0B0C0D0E0F10}",
            "{0102030g-0506-0708-090a-0B0C0D0E0F10}",
            "{+1020304-0506-0708-090a-0B0C0D0E0F10}",
        ] {
            assert_eq!(parse_guid(text), None, "{text}");
        }
    }

    #[test]
    fn a_known_folder_is_split_from_the_rest_of_the_path() {
        let path = format!(r"{PROGRAM_FILES}\Example\chat.exe");
        let (folder, rest) = split_known_folder(&path).unwrap();
        assert_eq!(Some(folder), parse_guid(PROGRAM_FILES));
        assert_eq!(rest, r"Example\chat.exe");
        assert_eq!(split_known_folder(r"C:\Apps\{odd}\chat.exe"), None);
        assert_eq!(split_known_folder(PROGRAM_FILES), None);
    }

    #[test]
    fn a_registered_path_becomes_a_full_path() {
        let expanded = executable_path(&format!(r"{PROGRAM_FILES}\Example\chat.exe"));
        assert!(expanded.is_absolute());
        assert!(expanded.ends_with(r"Example\chat.exe"));
        assert_eq!(
            executable_path(r"C:\Apps\chat.exe"),
            Path::new(r"C:\Apps\chat.exe")
        );
    }

    #[test]
    fn the_order_list_names_the_icons_by_their_key() {
        let mut bytes = Vec::new();
        bytes.extend(18_000_000_000_000_000_001u64.to_le_bytes());
        bytes.extend(42u64.to_le_bytes());
        bytes.push(9);
        assert_eq!(
            icon_order(&bytes),
            [
                TrayKey("18000000000000000001".to_owned()),
                TrayKey("42".to_owned())
            ]
        );
    }

    #[test]
    fn tooltips_lose_direction_marks_and_outer_spaces() {
        assert_eq!(
            clean_tooltip("\u{202a} Example\r\nReady \u{202c}"),
            "Example\nReady"
        );
        assert_eq!(clean_tooltip("\u{200e}"), "");
    }
}
