use std::path::{Path, PathBuf};

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{Interface, PWSTR, Result};

use crate::open_windows::AppSource;

const DOCUMENTS: [&str; 8] = ["chm", "htm", "html", "ini", "pdf", "rtf", "txt", "url"];
const UNINSTALLERS: [&str; 3] = ["unins", "uninst", "desinst"];

/// An app as Windows lists it in its own menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstalledApp {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) executable: Option<PathBuf>,
}

impl InstalledApp {
    pub(crate) fn launch(&self) -> String {
        format!("shell:AppsFolder\\{}", self.id)
    }

    pub(crate) fn icon_source(&self) -> AppSource {
        AppSource {
            user_model_id: Some(self.id.clone()),
            executable: self.executable.clone(),
        }
    }

    /// Some ids are only the path of the program, and its windows do not carry them.
    pub(crate) fn window_source(&self) -> AppSource {
        AppSource {
            user_model_id: (!self.id.contains('\\')).then(|| self.id.clone()),
            executable: self.executable.clone(),
        }
    }
}

pub(crate) fn list() -> Option<Vec<InstalledApp>> {
    let items = apps_folder_items().ok()?;
    let mut apps = Vec::new();
    while let Some(item) = next(&items) {
        if let Some(app) = read(&item).filter(is_an_app) {
            apps.push(app);
        }
    }
    Some(apps)
}

fn apps_folder_items() -> Result<IEnumShellItems> {
    // SAFETY: the folder id is a static GUID and no token is passed.
    let folder: IShellItem =
        unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }?;
    // SAFETY: `folder` is a live shell folder and the handler is the one for its items.
    unsafe { folder.BindToHandler(None, &BHID_EnumItems) }
}

fn next(items: &IEnumShellItems) -> Option<IShellItem> {
    let mut found = [None];
    // SAFETY: `found` has room for the one item asked for.
    unsafe { items.Next(&mut found, None) }.ok()?;
    let [item] = found;
    item
}

fn read(item: &IShellItem) -> Option<InstalledApp> {
    let details: IShellItem2 = item.cast().ok()?;
    // SAFETY: the key is a constant and `details` is a live item.
    let target = unsafe { details.GetString(&PKEY_Link_TargetParsingPath) };
    Some(InstalledApp {
        id: display_name(item, SIGDN_PARENTRELATIVEPARSING)?,
        name: display_name(item, SIGDN_NORMALDISPLAY)?,
        executable: target.ok().and_then(owned).map(PathBuf::from),
    })
}

fn display_name(item: &IShellItem, form: SIGDN) -> Option<String> {
    // SAFETY: `item` is a live shell item.
    unsafe { item.GetDisplayName(form) }.ok().and_then(owned)
}

fn owned(text: PWSTR) -> Option<String> {
    // SAFETY: the shell gives a text that ends in a nul.
    let copy = unsafe { text.to_string() }.ok();
    // SAFETY: the shell gave the text to this caller, who has copied it.
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    copy.filter(|copy| !copy.trim().is_empty())
}

fn is_an_app(app: &InstalledApp) -> bool {
    let target = app.executable.as_deref().unwrap_or(Path::new(&app.id));
    let is_document = target
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENTS
                .iter()
                .any(|document| extension.eq_ignore_ascii_case(document))
        });
    let is_uninstaller = target
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| {
            let stem = stem.to_lowercase();
            UNINSTALLERS.iter().any(|start| stem.starts_with(start))
        });
    let is_page = app.id.contains("://");
    !(is_document || is_uninstaller || is_page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, executable: Option<&str>) -> InstalledApp {
        InstalledApp {
            id: id.to_owned(),
            name: "Example".to_owned(),
            executable: executable.map(PathBuf::from),
        }
    }

    #[test]
    fn manuals_pages_and_uninstallers_are_not_apps() {
        for other in [
            app("Example.Manual", Some(r"C:\Apps\Manual.CHM")),
            app("https://example.com/help", None),
            app(
                r"{6D809377}\Tool\unins000.exe",
                Some(r"C:\Tool\unins000.exe"),
            ),
            app("Example.Remove", Some(r"C:\Tool\Uninstall.exe")),
            app(r"{6D809377}\Tool\readme.txt", None),
        ] {
            assert!(!is_an_app(&other), "{other:?}");
        }
        for real in [
            app("Example.App_abc!Main", None),
            app("Editor", Some(r"C:\Apps\Editor.exe")),
            app("Microsoft.Windows.Explorer", None),
        ] {
            assert!(is_an_app(&real), "{real:?}");
        }
    }

    #[test]
    fn an_id_that_is_a_path_is_not_looked_for_in_windows() {
        let tool = app(r"{6D809377}\Tool\tool.exe", Some(r"C:\Tool\tool.exe"));
        assert_eq!(tool.window_source().user_model_id, None);
        assert!(tool.window_source().executable.is_some());
        let store = app("Example.App_abc!Main", None);
        assert_eq!(
            store.window_source().user_model_id.as_deref(),
            Some("Example.App_abc!Main")
        );
    }
}
