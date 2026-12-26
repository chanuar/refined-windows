use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use refined_windows_core::media::Artwork;
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::core::{GUID, HSTRING, PCWSTR, w};

use crate::app_icons;
use crate::media::store_display_name;
use crate::open_windows::AppSource;
use crate::package_logo::decode_image;
use crate::process_windows::ProcessWindows;
use crate::taskbar_automation::{TaskbarButton, area_of};
use crate::tray_registry::{IconIdentity, IconSettings, RegisteredIcon, TrayKey, clean_tooltip};

const CHARACTER: usize = 1;
const SLOW_ANSWER: Duration = Duration::from_millis(250);
const SHOWN_BY_THE_STATUS_GROUP: [GUID; 3] = [
    GUID::from_u128(0x7820_ae73_23e3_4229_82c1_e41c_b67d_5b9c),
    GUID::from_u128(0x7820_ae74_23e3_4229_82c1_e41c_b67d_5b9c),
    GUID::from_u128(0x7820_ae76_23e3_4229_82c1_e41c_b67d_5b9c),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ScreenArea {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl ScreenArea {
    const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub(crate) const fn contains_center_of(self, other: Self) -> bool {
        let x = i32::midpoint(other.left, other.right);
        let y = i32::midpoint(other.top, other.bottom);
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrayItem {
    pub(crate) key: TrayKey,
    pub(crate) name: String,
    pub(crate) image: Option<Artwork>,
    pub(crate) executable: PathBuf,
    pub(crate) promoted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconHandle {
    Guid(GUID),
    Window(isize, u32),
}

#[derive(Default)]
pub(crate) struct TrayScanner {
    settings: Option<IconSettings>,
    icons: Vec<RegisteredIcon>,
    shown: HashMap<TrayKey, IconHandle>,
    windows: ProcessWindows,
    descriptions: HashMap<PathBuf, Option<String>>,
    images: HashMap<TrayKey, Picture>,
}

struct Picture {
    snapshot: Option<Arc<[u8]>>,
    artwork: Option<Artwork>,
}

impl Picture {
    fn of(icon: &RegisteredIcon) -> Self {
        let artwork = icon
            .image
            .as_deref()
            .and_then(|bytes| decode_image(bytes, None).ok())
            .or_else(|| {
                app_icons::load(&AppSource {
                    user_model_id: None,
                    executable: Some(icon.executable.clone()),
                })
            });
        Self {
            snapshot: icon.image.clone(),
            artwork,
        }
    }
}

impl TrayScanner {
    pub(crate) fn scan(&mut self, buttons: &[TaskbarButton]) -> Option<Vec<TrayItem>> {
        self.reload_if_changed();
        self.windows.refresh();
        let mut items = Vec::new();
        let mut shown = HashMap::new();
        for icon in &self.icons {
            let asked_at = Instant::now();
            let found = find_icon(icon, self.shown.get(&icon.key).copied(), &self.windows);
            if asked_at.elapsed() > SLOW_ANSWER {
                return None;
            }
            let Some((handle, area)) = found else {
                continue;
            };
            let description = self
                .descriptions
                .entry(icon.executable.clone())
                .or_insert_with(|| describe(&icon.executable, &self.windows));
            if self
                .images
                .get(&icon.key)
                .is_none_or(|picture| picture.snapshot != icon.image)
            {
                self.images.insert(icon.key.clone(), Picture::of(icon));
            }
            shown.insert(icon.key.clone(), handle);
            items.push(TrayItem {
                key: icon.key.clone(),
                name: name_of(icon, live_tooltip(buttons, area), description.as_deref()),
                image: self
                    .images
                    .get(&icon.key)
                    .and_then(|picture| picture.artwork.clone()),
                executable: icon.executable.clone(),
                promoted: icon.promoted,
            });
        }
        self.images.retain(|key, _| shown.contains_key(key));
        self.shown = shown;
        Some(items)
    }

    pub(crate) fn handle_of(&self, key: &TrayKey) -> Option<IconHandle> {
        self.shown.get(key).copied()
    }

    fn reload_if_changed(&mut self) {
        let outdated = self.settings.as_ref().is_none_or(IconSettings::take_change);
        if !outdated {
            return;
        }
        if self.settings.is_none() {
            self.settings = IconSettings::open();
        }
        self.icons = self
            .settings
            .as_ref()
            .map_or_else(Vec::new, IconSettings::icons);
        self.icons.retain(|icon| !is_in_the_status_group(icon));
    }
}

fn is_in_the_status_group(icon: &RegisteredIcon) -> bool {
    matches!(icon.identity, IconIdentity::Guid(guid) if SHOWN_BY_THE_STATUS_GROUP.contains(&guid))
}

fn find_icon(
    icon: &RegisteredIcon,
    last_seen: Option<IconHandle>,
    windows: &ProcessWindows,
) -> Option<(IconHandle, ScreenArea)> {
    let located = |handle: IconHandle| Some((handle, area_of_icon(handle)?));
    last_seen.and_then(located).or_else(|| {
        let mut owners = windows.of(&icon.executable).peekable();
        owners.peek()?;
        match icon.identity {
            IconIdentity::Guid(guid) => located(IconHandle::Guid(guid)),
            IconIdentity::Number(number) => {
                owners.find_map(|window| located(IconHandle::Window(window.0 as isize, number)))
            }
        }
    })
}

pub(crate) fn area_of_icon(handle: IconHandle) -> Option<ScreenArea> {
    let mut identifier = NOTIFYICONIDENTIFIER {
        cbSize: u32::try_from(size_of::<NOTIFYICONIDENTIFIER>()).ok()?,
        ..NOTIFYICONIDENTIFIER::default()
    };
    match handle {
        IconHandle::Guid(guid) => identifier.guidItem = guid,
        IconHandle::Window(window, number) => {
            identifier.hWnd = HWND(window as *mut c_void);
            identifier.uID = number;
        }
    }
    // SAFETY: `identifier` has its size set and outlives the call; an icon that is gone makes it
    // fail.
    let area = unsafe { Shell_NotifyIconGetRect(&raw const identifier) }
        .ok()
        .map(area_of)?;
    (!area.is_empty()).then_some(area)
}

fn live_tooltip(buttons: &[TaskbarButton], area: ScreenArea) -> Option<&str> {
    buttons
        .iter()
        .find(|button| button.area.contains_center_of(area))
        .filter(|button| !button.is_system())
        .map(|button| button.name.as_str())
}

fn name_of(icon: &RegisteredIcon, tooltip: Option<&str>, description: Option<&str>) -> String {
    [tooltip, description, Some(&icon.first_tooltip)]
        .into_iter()
        .flatten()
        .map(clean_tooltip)
        .find(|name| !name.is_empty())
        .or_else(|| {
            let stem = icon.executable.file_stem()?.to_str()?;
            Some(stem.to_owned())
        })
        .unwrap_or_default()
}

fn describe(executable: &Path, windows: &ProcessWindows) -> Option<String> {
    windows
        .package_app(executable)
        .and_then(|app| store_display_name(&HSTRING::from(app)))
        .filter(|name| !name.is_empty())
        .or_else(|| file_description(executable))
}

fn file_description(executable: &Path) -> Option<String> {
    let path = HSTRING::from(executable);
    // SAFETY: `path` outlives the call.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    let mut info = vec![0u32; usize::try_from(size).ok()?.div_ceil(size_of::<u32>())];
    // SAFETY: `info` is writable for `size` bytes and `path` outlives the call.
    unsafe { GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()) }.ok()?;
    let translation = version_value(&info, w!(r"\VarFileInfo\Translation"), size_of::<u16>())?;
    let &[language, code_page, ..] = translation else {
        return None;
    };
    let query = HSTRING::from(format!(
        r"\StringFileInfo\{language:04x}{code_page:04x}\FileDescription"
    ));
    let text = version_value(&info, PCWSTR(query.as_ptr()), CHARACTER)?;
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..end]))
}

fn version_value(info: &[u32], query: PCWSTR, unit_length: usize) -> Option<&[u16]> {
    let mut value = std::ptr::null_mut();
    let mut length = 0;
    // SAFETY: `info` holds a version resource and `query` is null terminated.
    let found =
        unsafe { VerQueryValueW(info.as_ptr().cast(), query, &raw mut value, &raw mut length) };
    if !found.as_bool() || value.is_null() {
        return None;
    }
    let units = usize::try_from(length).ok()? / unit_length;
    // SAFETY: `value` points into `info`, whose words keep it aligned, and the system reports
    // how much of it belongs to the value.
    Some(unsafe { std::slice::from_raw_parts(value.cast::<u16>(), units) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(tooltip: &str) -> RegisteredIcon {
        RegisteredIcon {
            key: TrayKey("42".to_owned()),
            identity: IconIdentity::Number(1),
            executable: PathBuf::from(r"C:\Apps\Chat.exe"),
            first_tooltip: tooltip.to_owned(),
            image: None,
            promoted: false,
        }
    }

    fn button(automation_id: &str, name: &str, left: i32) -> TaskbarButton {
        TaskbarButton {
            automation_id: automation_id.to_owned(),
            name: name.to_owned(),
            help_text: String::new(),
            has_overlay: false,
            area: slot(left),
        }
    }

    const fn slot(left: i32) -> ScreenArea {
        ScreenArea {
            left,
            top: 1040,
            right: left + 32,
            bottom: 1080,
        }
    }

    #[test]
    fn an_area_matches_the_button_under_its_center() {
        assert!(slot(100).contains_center_of(slot(100)));
        assert!(slot(100).contains_center_of(slot(110)));
        assert!(!slot(100).contains_center_of(slot(132)));
        assert!(!ScreenArea::default().contains_center_of(slot(100)));
    }

    #[test]
    fn a_visible_icon_takes_the_tooltip_windows_shows_now() {
        let buttons = [
            button("NotifyItemIcon", "Example Chat: 2 messages", 100),
            button("NotifyItemIcon", "Example Drive", 132),
        ];
        assert_eq!(live_tooltip(&buttons, slot(132)), Some("Example Drive"));
        assert_eq!(live_tooltip(&buttons, slot(300)), None);
    }

    #[test]
    fn a_hidden_icon_does_not_take_the_name_of_the_overflow_button() {
        let buttons = [button("SystemTrayIcon", "Show hidden icons", 100)];
        assert_eq!(live_tooltip(&buttons, slot(100)), None);
    }

    #[test]
    fn the_name_falls_back_from_the_tooltip_to_the_file() {
        let registered = icon("Example Chat - Connecting");
        assert_eq!(
            name_of(&registered, Some("Example Chat: 2"), Some("Example Chat")),
            "Example Chat: 2"
        );
        assert_eq!(
            name_of(&registered, None, Some("Example Chat")),
            "Example Chat"
        );
        assert_eq!(
            name_of(&registered, Some(" "), None),
            "Example Chat - Connecting"
        );
        assert_eq!(name_of(&icon(""), None, Some("")), "Chat");
    }

    #[test]
    fn icons_of_the_status_group_are_left_out() {
        let mut network = icon("");
        network.identity = IconIdentity::Guid(SHOWN_BY_THE_STATUS_GROUP[1]);
        assert!(is_in_the_status_group(&network));
        assert!(!is_in_the_status_group(&icon("")));
    }

    #[test]
    fn system_files_have_a_description() {
        let root = std::env::var_os("SystemRoot").unwrap();
        let description = file_description(&Path::new(&root).join("explorer.exe"));
        assert!(description.is_some_and(|text| !text.is_empty()));
        assert_eq!(file_description(Path::new(r"C:\missing\nothing.exe")), None);
    }
}
