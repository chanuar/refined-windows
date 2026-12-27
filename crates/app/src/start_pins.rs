use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::installed_apps::InstalledApp;
use crate::open_windows::AppSource;
use crate::pinned_apps;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const LONGEST_EXPORT: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(50);
const EXPORT_VARIABLE: &str = "REFINED_WINDOWS_START_LAYOUT";

#[derive(Debug, Clone, PartialEq, Eq)]
enum WindowsPin {
    Id(String),
    Shortcut(String),
}

/// The apps pinned in the menu of Windows, in its order. `None` when they cannot be read now.
pub(crate) fn import(apps: &[InstalledApp]) -> Option<Vec<String>> {
    let pins = pins_in(&exported_layout()?)?;
    let mut ids: Vec<String> = Vec::new();
    for pin in pins {
        if let Some(id) = installed_id(&pin, apps, pinned_apps::source_of)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    Some(ids)
}

/// Windows only gives this list through its own command, which is asked once.
fn exported_layout() -> Option<String> {
    let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
    let powershell = windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let file =
        std::env::temp_dir().join(format!("refined-windows-start-{}.json", std::process::id()));
    let exported = export_to(&powershell, &file);
    let layout = std::fs::read_to_string(&file).ok();
    let _removed = std::fs::remove_file(&file);
    layout.filter(|_| exported)
}

fn export_to(powershell: &Path, file: &Path) -> bool {
    let script = format!("Export-StartLayout -Path $env:{EXPORT_VARIABLE}");
    let Ok(mut child) = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env(EXPORT_VARIABLE, file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    else {
        return false;
    };
    let started = Instant::now();
    while started.elapsed() < LONGEST_EXPORT {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(LOOK_EVERY),
            Err(_) => break,
        }
    }
    let _ended = child.kill();
    let _waited = child.wait();
    false
}

fn pins_in(layout: &str) -> Option<Vec<WindowsPin>> {
    let layout: Value = serde_json::from_str(layout.trim_start_matches('\u{FEFF}')).ok()?;
    let pins = layout.get("pinnedList")?.as_array()?;
    Some(pins.iter().filter_map(pin_in).collect())
}

fn pin_in(entry: &Value) -> Option<WindowsPin> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
    text("packagedAppId")
        .or_else(|| text("desktopAppId"))
        .map(WindowsPin::Id)
        .or_else(|| text("desktopAppLink").map(WindowsPin::Shortcut))
}

fn installed_id(
    pin: &WindowsPin,
    apps: &[InstalledApp],
    source_of: impl Fn(&str) -> Option<AppSource>,
) -> Option<String> {
    let with_id = |id: &str| apps.iter().find(|app| app.id.eq_ignore_ascii_case(id));
    let found = match pin {
        WindowsPin::Id(id) => with_id(id),
        WindowsPin::Shortcut(link) => {
            let link = with_folders(link, |name| std::env::var(name).ok());
            let source = source_of(&link);
            let id = source
                .as_ref()
                .and_then(|source| source.user_model_id.as_deref());
            let program = source
                .as_ref()
                .and_then(|source| source.executable.as_deref());
            id.and_then(with_id)
                .or_else(|| {
                    let name = Path::new(&link).file_stem()?.to_str()?;
                    apps.iter().find(|app| app.name.eq_ignore_ascii_case(name))
                })
                .or_else(|| {
                    let program = program?;
                    apps.iter().find(|app| {
                        app.executable
                            .as_deref()
                            .is_some_and(|own| is_same(own, program))
                    })
                })
        }
    };
    found.map(|app| app.id.clone())
}

fn is_same(first: &Path, second: &Path) -> bool {
    first.as_os_str().eq_ignore_ascii_case(second.as_os_str())
}

/// The layout names folders as `%APPDATA%`.
fn with_folders(path: &str, value_of: impl Fn(&str) -> Option<String>) -> String {
    let Some((name, rest)) = path.strip_prefix('%').and_then(|path| path.split_once('%')) else {
        return path.to_owned();
    };
    value_of(name).map_or_else(|| path.to_owned(), |folder| format!("{folder}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: &str = r#"{"pinnedList":[
        {"packagedAppId":"Example.Mail_abc!App"},
        {"desktopAppLink":"%APPDATA%\\Start Menu\\Editor.lnk"},
        {"secondaryTile":{"tileId":"x"}},
        {"desktopAppId":"Example.Explorer"}]}"#;

    fn app(id: &str, name: &str, executable: Option<&str>) -> InstalledApp {
        InstalledApp {
            id: id.to_owned(),
            name: name.to_owned(),
            executable: executable.map(PathBuf::from),
        }
    }

    #[test]
    fn the_layout_of_windows_gives_ids_and_shortcuts_in_order() {
        assert_eq!(
            pins_in(LAYOUT),
            Some(vec![
                WindowsPin::Id("Example.Mail_abc!App".to_owned()),
                WindowsPin::Shortcut(r"%APPDATA%\Start Menu\Editor.lnk".to_owned()),
                WindowsPin::Id("Example.Explorer".to_owned()),
            ])
        );
        assert_eq!(pins_in("nothing"), None);
        assert_eq!(pins_in("{}"), None);
    }

    #[test]
    fn a_shortcut_is_known_by_its_id_its_name_or_its_program() {
        let apps = [
            app(
                "Example.Editor",
                "Editor de texto",
                Some(r"C:\Apps\editor.exe"),
            ),
            app("Example.Paint", "Paint", None),
        ];
        let link = |name: &str| WindowsPin::Shortcut(format!(r"C:\Menu\{name}.lnk"));
        let source = |id: Option<&str>, program: Option<&str>| {
            Some(AppSource {
                user_model_id: id.map(str::to_owned),
                executable: program.map(PathBuf::from),
            })
        };
        let by_id = installed_id(&link("Other"), &apps, |_| {
            source(Some("example.editor"), None)
        });
        assert_eq!(by_id.as_deref(), Some("Example.Editor"));
        let by_name = installed_id(&link("Paint"), &apps, |_| None);
        assert_eq!(by_name.as_deref(), Some("Example.Paint"));
        let by_program = installed_id(&link("Other"), &apps, |_| {
            source(None, Some(r"c:\apps\EDITOR.exe"))
        });
        assert_eq!(by_program.as_deref(), Some("Example.Editor"));
        assert_eq!(installed_id(&link("Gone"), &apps, |_| None), None);
    }

    #[test]
    fn folder_names_are_replaced_only_when_they_are_known() {
        let folder = |name: &str| (name == "APPDATA").then(|| r"C:\Data".to_owned());
        assert_eq!(with_folders(r"%APPDATA%\a.lnk", folder), r"C:\Data\a.lnk");
        assert_eq!(with_folders(r"%OTHER%\a.lnk", folder), r"%OTHER%\a.lnk");
        assert_eq!(with_folders(r"C:\a.lnk", folder), r"C:\a.lnk");
    }
}
