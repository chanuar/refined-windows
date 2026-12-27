use std::collections::{HashMap, HashSet};
use std::path::Path;

use refined_windows_core::dock::AppId;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::dock_loader::{DockLoader, Request};
use crate::language::Locale;
use crate::media::friendly_app_name;
use crate::open_windows::AppSource;

const CHARACTER: usize = 1;

#[derive(Default)]
pub(crate) struct AppNames(HashMap<AppId, Option<String>>);

impl AppNames {
    pub(crate) fn name(
        &mut self,
        app: &AppId,
        source: Option<&AppSource>,
        loader: Option<&DockLoader>,
        locale: Locale,
    ) -> String {
        if let Some(source) = source
            && !self.0.contains_key(app)
            && loader
                .is_some_and(|loader| loader.request(Request::AppName(app.clone(), source.clone())))
        {
            self.0.insert(app.clone(), None);
        }
        self.0
            .get(app)
            .cloned()
            .flatten()
            .or_else(|| file_name(source?))
            .unwrap_or_else(|| locale.pick("Aplicación", "App").to_owned())
    }

    pub(crate) fn accept(&mut self, app: AppId, name: Option<String>) {
        self.0.insert(app, name);
    }

    pub(crate) fn keep_only(&mut self, apps: &HashSet<&AppId>) {
        self.0.retain(|app, _| apps.contains(app));
    }
}

pub(crate) fn load(source: &AppSource) -> Option<String> {
    source
        .user_model_id
        .as_deref()
        .and_then(|id| not_empty(&friendly_app_name(&HSTRING::from(id))))
        .or_else(|| not_empty(&file_description(source.executable.as_deref()?)?))
}

fn not_empty(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn file_name(source: &AppSource) -> Option<String> {
    let stem = source.executable.as_deref()?.file_stem()?.to_str()?;
    Some(stem.to_owned())
}

pub(crate) fn file_description(executable: &Path) -> Option<String> {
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
    use std::path::PathBuf;

    use super::*;
    use crate::language::tests::SPANISH;

    fn editor() -> AppSource {
        AppSource {
            user_model_id: None,
            executable: Some(PathBuf::from(r"C:\Apps\editor.exe")),
        }
    }

    #[test]
    fn the_file_names_the_app_until_a_better_name_loads() {
        let app = AppId::new(r"C:\Apps\editor.exe");
        let mut names = AppNames::default();
        assert_eq!(names.name(&app, Some(&editor()), None, SPANISH), "editor");
        names.accept(app.clone(), Some("Editor de textos".to_owned()));
        assert_eq!(
            names.name(&app, Some(&editor()), None, SPANISH),
            "Editor de textos"
        );
        names.keep_only(&HashSet::new());
        assert_eq!(names.name(&app, Some(&editor()), None, SPANISH), "editor");
    }

    #[test]
    fn a_window_without_a_program_still_gets_a_name() {
        let mut names = AppNames::default();
        assert_eq!(
            names.name(&AppId::new("window"), None, None, SPANISH),
            "Aplicación"
        );
    }
}
