use std::path::{Path, PathBuf};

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

const APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";
const WINDOWS_PINS: &str = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
const MAX_PATH_CHARACTERS: usize = 32_768;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinnedApp {
    pub(crate) launch: String,
    pub(crate) source: AppSource,
}

pub(crate) fn windows_pins() -> Vec<String> {
    let Some(folder) =
        std::env::var_os("APPDATA").map(|data| PathBuf::from(data).join(WINDOWS_PINS))
    else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut links: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|path| path.to_str().map(str::to_owned))
        .collect();
    links.sort_by_key(|link| link.to_lowercase());
    links
}

pub(crate) fn resolve_all(launches: &[String]) -> Vec<PinnedApp> {
    launches
        .iter()
        .filter_map(|launch| resolve(launch))
        .collect()
}

fn resolve(launch: &str) -> Option<PinnedApp> {
    let source = if let Some(user_model_id) = launch.strip_prefix(APPS_FOLDER_PREFIX) {
        AppSource {
            user_model_id: Some(user_model_id.to_owned()),
            executable: None,
        }
    } else if Path::new(launch)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
    {
        read_link(launch)?
    } else {
        AppSource {
            user_model_id: None,
            executable: Some(PathBuf::from(launch)),
        }
    };
    source.app_id()?;
    Some(PinnedApp {
        launch: launch.to_owned(),
        source,
    })
}

pub(crate) fn launch_of(source: &AppSource) -> Option<String> {
    launch_for(source, is_in_apps_folder)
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

fn read_link(path: &str) -> Option<AppSource> {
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
        .map(|()| {
            let length = target
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(target.len());
            PathBuf::from(String::from_utf16_lossy(&target[..length]))
        })
        .filter(|path| !path.as_os_str().is_empty());
    let store: Option<IPropertyStore> = link.cast().ok();
    Some(AppSource {
        user_model_id: store.and_then(|store| open_windows::stored_user_model_id(&store)),
        executable,
    })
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
