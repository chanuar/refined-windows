use std::fs::DirEntry;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use refined_windows_core::dock::AppId;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItem, IShellLinkW, KF_FLAG_DEFAULT, SHCreateItemInKnownFolder,
    ShellLink,
};
use windows::core::{HSTRING, Interface};

use crate::open_windows::{self, AppSource};
use crate::paths::data_folder;
use crate::versioned_apps;

const APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";
const WINDOWS_PINS: &str = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
const KEPT_PINS: &str = "Pins";
const MAX_COPIES: u32 = 20;
const MAX_PATH_CHARACTERS: usize = 32_768;
const PIN_APP_PREFIX: &str = "pin:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinnedApp {
    pub(crate) app: AppId,
    pub(crate) launch: String,
    pub(crate) source: AppSource,
    arguments: String,
}

#[cfg(test)]
impl PinnedApp {
    pub(crate) fn for_tests(app: AppId, launch: &str, source: AppSource) -> Self {
        Self {
            app,
            launch: launch.to_owned(),
            source,
            arguments: String::new(),
        }
    }
}

/// `None` when the pins exist but cannot be read now, so nobody takes it for an empty list.
pub(crate) fn windows_pins() -> Option<Vec<String>> {
    let data = std::env::var_os("APPDATA")?;
    links_in(&PathBuf::from(data).join(WINDOWS_PINS))
}

/// Windows deletes its own shortcut when the app is unpinned there, so the bar keeps a copy.
pub(crate) fn keep_shortcuts(launches: &[String]) -> Vec<String> {
    let folders = std::env::var_os("APPDATA")
        .map(|data| PathBuf::from(data).join(WINDOWS_PINS))
        .zip(data_folder().ok().map(|folder| folder.join(KEPT_PINS)));
    let Some((windows, kept)) = folders else {
        return launches.to_vec();
    };
    launches
        .iter()
        .map(|launch| keep_shortcut(launch, &windows, &kept).unwrap_or_else(|| launch.clone()))
        .collect()
}

fn keep_shortcut(launch: &str, windows: &Path, kept: &Path) -> Option<String> {
    let shortcut = Path::new(launch);
    let folder = shortcut.parent()?.to_str()?;
    if !folder.eq_ignore_ascii_case(windows.to_str()?) {
        return None;
    }
    let contents = std::fs::read(shortcut).ok()?;
    std::fs::create_dir_all(kept).ok()?;
    let name = shortcut.file_stem()?.to_str()?;
    let copy = std::iter::once(kept.join(format!("{name}.lnk")))
        .chain((2..=MAX_COPIES).map(|number| kept.join(format!("{name} ({number}).lnk"))))
        .find(|copy| !copy.exists() || std::fs::read(copy).is_ok_and(|kept| kept == contents))?;
    if !copy.exists() {
        std::fs::write(&copy, &contents).ok()?;
    }
    copy.to_str().map(str::to_owned)
}

fn links_in(folder: &Path) -> Option<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let entries: Vec<DirEntry> = entries.collect::<Result<_, _>>().ok()?;
    let mut links: Vec<String> = entries
        .into_iter()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|path| path.to_str().map(str::to_owned))
        .collect();
    links.sort_by_key(|link| link.to_lowercase());
    Some(links)
}

pub(crate) fn resolve_all(launches: &[String]) -> Vec<PinnedApp> {
    let mut pinned: Vec<PinnedApp> = launches
        .iter()
        .filter_map(|launch| resolve(launch))
        .collect();
    tell_apart(&mut pinned);
    pinned
}

fn tell_apart(pinned: &mut [PinnedApp]) {
    for index in 1..pinned.len() {
        let (earlier, rest) = pinned.split_at_mut(index);
        let pin = &mut rest[0];
        let app = pin.app.clone();
        let mut same_app = earlier
            .iter()
            .filter(|other| other.source.app_id().as_ref() == Some(&app))
            .peekable();
        if same_app.peek().is_none() {
            continue;
        }
        pin.app = same_app
            .find(|other| other.arguments == pin.arguments)
            .map_or_else(
                || AppId::new(&format!("{PIN_APP_PREFIX}{}", pin.launch)),
                |twin| twin.app.clone(),
            );
    }
}

fn resolve(launch: &str) -> Option<PinnedApp> {
    let (source, arguments) = if let Some(user_model_id) = launch.strip_prefix(APPS_FOLDER_PREFIX) {
        let source = AppSource {
            user_model_id: Some(user_model_id.to_owned()),
            executable: None,
        };
        (source, String::new())
    } else if Path::new(launch)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
    {
        read_link(launch)?
    } else {
        let source = AppSource {
            user_model_id: None,
            executable: Some(versioned_apps::installed_now(Path::new(launch))),
        };
        (source, String::new())
    };
    Some(PinnedApp {
        app: source.app_id()?,
        launch: launch.to_owned(),
        source,
        arguments,
    })
}

/// Where a shortcut to a file or a folder leads.
pub(crate) fn target_of(link: &str) -> Option<PathBuf> {
    read_link(link)?.0.executable
}

/// The id and the program a shortcut to an app opens.
pub(crate) fn source_of(link: &str) -> Option<AppSource> {
    read_link(link).map(|(source, _)| source)
}

pub(crate) fn launch_of(source: &AppSource) -> Option<String> {
    let launch = launch_for(source, is_in_apps_folder)?;
    Some(with_path(launch, versioned_apps::lasting))
}

/// A program pinned in one version opens in the one that is installed now.
pub(crate) fn launch_now(launch: String) -> String {
    with_path(launch, versioned_apps::installed_now)
}

fn with_path(launch: String, change: impl Fn(&Path) -> PathBuf) -> String {
    if launch.starts_with(APPS_FOLDER_PREFIX) {
        return launch;
    }
    change(Path::new(&launch))
        .into_os_string()
        .into_string()
        .unwrap_or(launch)
}

fn launch_for(source: &AppSource, is_in_apps_folder: impl Fn(&str) -> bool) -> Option<String> {
    let executable = source
        .executable
        .as_deref()
        .filter(|executable| !is_app_host(executable));
    match (source.user_model_id.as_deref(), executable) {
        (Some(id), executable) if executable.is_none() || is_in_apps_folder(id) => {
            Some(format!("{APPS_FOLDER_PREFIX}{id}"))
        }
        (_, executable) => executable?.to_str().map(str::to_owned),
    }
}

fn is_in_apps_folder(user_model_id: &str) -> bool {
    let id = HSTRING::from(user_model_id);
    // SAFETY: the folder id is a static GUID and `id` outlives the call.
    let item: windows::core::Result<IShellItem> =
        unsafe { SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, &id) };
    item.is_ok()
}

fn is_app_host(executable: &Path) -> bool {
    executable
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("ApplicationFrameHost.exe"))
}

fn read_link(path: &str) -> Option<(AppSource, String)> {
    // SAFETY: ShellLink is the in-process shell link class; COM is initialized on this thread.
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    // SAFETY: the path outlives the call.
    unsafe { file.Load(&HSTRING::from(path), STGM_READ) }.ok()?;
    let mut target = vec![0u16; MAX_PATH_CHARACTERS];
    // SAFETY: `target` is writable and its length is passed through the slice; no find data is
    // requested.
    let executable = unsafe { link.GetPath(&mut target, std::ptr::null_mut(), 0) }
        .ok()
        .map(|()| PathBuf::from(text_until_nul(&target)))
        .filter(|path| !path.as_os_str().is_empty());
    let mut arguments = vec![0u16; MAX_PATH_CHARACTERS];
    // SAFETY: `arguments` is writable and its length is passed through the slice.
    let arguments = unsafe { link.GetArguments(&mut arguments) }
        .map_or_default(|()| text_until_nul(&arguments).trim().to_owned());
    let executable = executable.map(|executable| {
        versioned_apps::started_by_updater(&executable, &arguments).unwrap_or(executable)
    });
    let store: Option<IPropertyStore> = link.cast().ok();
    let source = AppSource {
        user_model_id: store.and_then(|store| open_windows::stored_user_model_id(&store)),
        executable,
    };
    Some((source, arguments))
}

fn text_until_nul(units: &[u16]) -> String {
    let length = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_apps_folder_target_pins_a_packaged_app() {
        let pinned = resolve("shell:AppsFolder\\Example.App_abc!Main").expect("resolved");
        assert_eq!(
            pinned.source.user_model_id.as_deref(),
            Some("Example.App_abc!Main")
        );
        assert_eq!(pinned.source.executable, None);
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-pins-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        assert_eq!(links_in(&folder.join("missing")), Some(Vec::new()));
        let shortcut = folder.join("Editor.LNK");
        std::fs::write(&shortcut, "").expect("shortcut");
        std::fs::write(folder.join("desktop.ini"), "").expect("other file");
        let expected = shortcut.to_str().expect("plain path").to_owned();
        assert_eq!(links_in(&folder), Some(vec![expected]));
        assert_eq!(links_in(&shortcut), None);
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn only_the_shortcuts_of_windows_are_copied() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-kept-{}", std::process::id()));
        let (windows, kept) = (folder.join("TaskBar"), folder.join("Pins"));
        std::fs::create_dir_all(&windows).expect("temp folder");
        let shortcut = windows.join("Editor.lnk");
        let launch = shortcut.to_str().expect("plain path");
        let copied = |contents: &str| {
            std::fs::write(&shortcut, contents).expect("shortcut");
            keep_shortcut(launch, &windows, &kept).map(PathBuf::from)
        };
        assert_eq!(copied("first"), Some(kept.join("Editor.lnk")));
        assert_eq!(copied("first"), Some(kept.join("Editor.lnk")));
        assert_eq!(copied("second"), Some(kept.join("Editor (2).lnk")));
        assert_eq!(
            std::fs::read_to_string(kept.join("Editor.lnk")).expect("copy"),
            "first"
        );
        for other in [r"C:\Apps\editor.exe", r"shell:AppsFolder\Example.App!Main"] {
            assert_eq!(keep_shortcut(other, &windows, &kept), None);
        }
        std::fs::remove_file(&shortcut).expect("removed");
        assert_eq!(keep_shortcut(launch, &windows, &kept), None);
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    fn link(name: &str, arguments: &str) -> PinnedApp {
        let mut pinned = resolve(r"C:\Apps\browser.exe").expect("resolved");
        pinned.launch = format!(r"C:\Pins\{name}.lnk");
        arguments.clone_into(&mut pinned.arguments);
        pinned
    }

    #[test]
    fn pins_of_one_executable_with_other_arguments_are_other_apps() {
        let mut pins = [
            link("Work", "--profile=work"),
            link("Home", "--profile=home"),
            link("Plain", ""),
        ];
        tell_apart(&mut pins);
        assert_eq!(pins[0].app, AppId::new(r"C:\Apps\browser.exe"));
        assert_eq!(pins[1].app, AppId::new(r"pin:C:\Pins\Home.lnk"));
        assert_eq!(pins[2].app, AppId::new(r"pin:C:\Pins\Plain.lnk"));
    }

    #[test]
    fn pins_that_start_the_same_thing_are_one_app() {
        let mut pins = [
            link("First", "--profile=work"),
            link("Second", "--profile=home"),
            link("Copy", "--profile=home"),
        ];
        tell_apart(&mut pins);
        assert_eq!(pins[1].app, pins[2].app);
    }

    #[test]
    fn a_plain_path_pins_an_executable() {
        let pinned = resolve(r"C:\Apps\Editor\editor.exe").expect("resolved");
        assert_eq!(
            pinned.source.executable,
            Some(PathBuf::from(r"C:\Apps\Editor\editor.exe"))
        );
    }

    #[test]
    fn desktop_apps_relaunch_from_their_executable() {
        let source = AppSource {
            user_model_id: Some("Example.Editor".to_owned()),
            executable: Some(PathBuf::from(r"C:\Apps\editor.exe")),
        };
        assert_eq!(
            launch_for(&source, |_| false).as_deref(),
            Some(r"C:\Apps\editor.exe")
        );
    }

    #[test]
    fn a_web_app_relaunches_as_itself_and_not_as_its_browser() {
        let source = AppSource {
            user_model_id: Some("Browser.WebApp.Mail".to_owned()),
            executable: Some(PathBuf::from(r"C:\Apps\browser.exe")),
        };
        assert_eq!(
            launch_for(&source, |id| id == "Browser.WebApp.Mail").as_deref(),
            Some("shell:AppsFolder\\Browser.WebApp.Mail")
        );
    }

    #[test]
    fn a_window_without_an_app_id_relaunches_its_executable() {
        let source = AppSource {
            user_model_id: None,
            executable: Some(PathBuf::from(r"C:\Apps\tool.exe")),
        };
        assert_eq!(
            launch_for(&source, |_| true).as_deref(),
            Some(r"C:\Apps\tool.exe")
        );
    }

    #[test]
    fn an_app_that_does_not_exist_is_not_in_the_apps_folder() {
        assert!(!is_in_apps_folder("Refined.Windows.Test.Missing!App"));
    }

    #[test]
    fn packaged_apps_relaunch_through_the_apps_folder() {
        let source = AppSource {
            user_model_id: Some("Example.App_abc!Main".to_owned()),
            executable: Some(PathBuf::from(
                r"C:\Windows\System32\ApplicationFrameHost.exe",
            )),
        };
        assert_eq!(
            launch_for(&source, |_| false).as_deref(),
            Some("shell:AppsFolder\\Example.App_abc!Main")
        );
    }
}
