use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use refined_windows_core::media::Artwork;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::core::{GUID, HSTRING};

use crate::app_icons;
use crate::app_names::file_description;
use crate::media::store_display_name;
use crate::open_windows::AppSource;
use crate::package_logo::decode_image;
use crate::process_windows::ProcessWindows;
use crate::taskbar_automation::{TaskbarButton, area_of};
use crate::tray_registry::{IconIdentity, IconSettings, RegisteredIcon, TrayKey, clean_tooltip};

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
    /// Unlike `name`, it never holds what the icon says at the moment.
    pub(crate) program: String,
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
    places: HashMap<(TrayKey, u32), IconHandle>,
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
        let mut places = HashMap::new();
        for icon in &self.icons {
            let asked_at = Instant::now();
            let found = find_icons(icon, &self.places, &self.windows);
            if asked_at.elapsed() > SLOW_ANSWER {
                return None;
            }
            if found.is_empty() {
                continue;
            }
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
            let image = self
                .images
                .get(&icon.key)
                .and_then(|picture| picture.artwork.clone());
            for (index, place) in found.into_iter().enumerate() {
                let key = key_of(icon, index, place.process);
                shown.insert(key.clone(), place.handle);
                places.insert((icon.key.clone(), place.process), place.handle);
                let tooltip = live_tooltip(buttons, place.area);
                items.push(TrayItem {
                    key,
                    name: name_of(icon, tooltip, description.as_deref()),
                    program: program_name(icon, description.as_deref()),
                    image: image.clone(),
                    executable: icon.executable.clone(),
                    promoted: icon.promoted,
                });
            }
        }
        self.images.retain(|key, _| shown.contains_key(key));
        self.shown = shown;
        self.places = places;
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
        if !self.settings.as_ref().is_some_and(IconSettings::watch) {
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

struct IconPlace {
    process: u32,
    handle: IconHandle,
    area: ScreenArea,
}

/// Windows registers a program once, however many copies of it are running with an icon each.
fn find_icons(
    icon: &RegisteredIcon,
    last_places: &HashMap<(TrayKey, u32), IconHandle>,
    windows: &ProcessWindows,
) -> Vec<IconPlace> {
    let running = windows.running(&icon.executable);
    let place = |process: u32, handle: IconHandle| {
        Some(IconPlace {
            process,
            handle,
            area: area_of_icon(handle)?,
        })
    };
    match icon.identity {
        IconIdentity::Guid(guid) => running
            .first()
            .and_then(|&process| place(process, IconHandle::Guid(guid)))
            .into_iter()
            .collect(),
        IconIdentity::Number(number) => running
            .into_iter()
            .filter_map(|process| {
                last_places
                    .get(&(icon.key.clone(), process))
                    .and_then(|&handle| place(process, handle))
                    .or_else(|| {
                        windows.of(process).find_map(|window| {
                            place(process, IconHandle::Window(window.0 as isize, number))
                        })
                    })
            })
            .collect(),
    }
}

fn key_of(icon: &RegisteredIcon, index: usize, process: u32) -> TrayKey {
    if index == 0 {
        icon.key.clone()
    } else {
        TrayKey(format!("{}:{process}", icon.key.0))
    }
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
        .unwrap_or_else(|| file_name_of(icon))
}

fn program_name(icon: &RegisteredIcon, description: Option<&str>) -> String {
    description
        .map(clean_tooltip)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| file_name_of(icon))
}

fn file_name_of(icon: &RegisteredIcon) -> String {
    let stem = icon.executable.file_stem();
    stem.map_or_default(|stem| stem.to_string_lossy().into_owned())
}

fn describe(executable: &Path, windows: &ProcessWindows) -> Option<String> {
    windows
        .package_app(executable)
        .and_then(|app| store_display_name(&HSTRING::from(app)))
        .filter(|name| !name.is_empty())
        .or_else(|| file_description(executable))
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
    fn the_name_of_the_program_never_holds_what_the_icon_said() {
        let registered = icon("Example Chat: 2 messages");
        assert_eq!(
            program_name(&registered, Some("Example Chat")),
            "Example Chat"
        );
        assert_eq!(program_name(&registered, None), "Chat");
    }

    #[test]
    fn copies_of_a_program_get_a_key_each() {
        let registered = icon("");
        assert_eq!(key_of(&registered, 0, 700), registered.key);
        assert_eq!(key_of(&registered, 1, 900), TrayKey("42:900".to_owned()));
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
