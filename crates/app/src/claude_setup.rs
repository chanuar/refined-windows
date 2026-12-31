use std::ffi::OsString;
use std::fs;
use std::io;
use std::ops::Range;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::core::HSTRING;

use crate::language::Locale;
use crate::toast::{self, Popup};
use crate::{durable_file, paths, statusline, terminal};

const SETTINGS_FILE_NAME: &str = "settings.json";
const BACKUP_SUFFIX: &str = ".refined-windows-backup";
const HOOKS_BACKUP_SUFFIX: &str = ".refined-windows-hooks-backup";
const PREVIOUS_FILE_NAME: &str = "statusline-previous.json";
const PREVIOUS_VERSION: u32 = 1;
const STATUS_LINE_KEY: &str = "statusLine";
const OUR_EXECUTABLE_NAME: &str = "refined-windows.exe";
const OUR_SUBCOMMAND: &str = "statusline";
const MAX_PATH_CHARACTERS: usize = 1024;
const LONGEST_FOLDER_IN_NAME: usize = 120;
const WRITE_ATTEMPTS: usize = 3;
const UTF8_BOM: &str = "\u{feff}";

pub(crate) fn install_command() -> ExitCode {
    let locale = Locale::of_settings_file();
    let outcome = locations()
        .and_then(|locations| Ok((locations, our_command()?)))
        .and_then(|(locations, command)| install(&locations, &command));
    report(outcome.map(|outcome| outcome.message(locale)), locale)
}

pub(crate) fn uninstall_command() -> ExitCode {
    let locale = Locale::of_settings_file();
    report(
        locations()
            .and_then(|locations| uninstall(&locations))
            .map(|outcome| outcome.message(locale)),
        locale,
    )
}

pub(crate) fn previous_command() -> Option<String> {
    previous_command_in(&locations().ok()?)
}

fn previous_command_in(locations: &Locations) -> Option<String> {
    let previous = locations.read_previous().ok()??.status_line?;
    command_of(&previous).map(str::to_owned)
}

struct Locations {
    settings: PathBuf,
    previous: PathBuf,
    /// Before 0.4.1 every folder of Claude Code shared this one.
    shared_previous: PathBuf,
}

impl Locations {
    fn new(config_folder: &Path, own_config: bool, data_folder: &Path) -> Self {
        let name = if own_config {
            format!("statusline-previous-{}.json", name_for_file(config_folder))
        } else {
            PREVIOUS_FILE_NAME.to_owned()
        };
        Self {
            settings: config_folder.join(SETTINGS_FILE_NAME),
            previous: data_folder.join(name),
            shared_previous: data_folder.join(PREVIOUS_FILE_NAME),
        }
    }

    fn read_previous(&self) -> Result<Option<PreviousRecord>, SetupError> {
        match read_previous(&self.previous)? {
            Some(record) => Ok(Some(record)),
            None => read_previous(&self.shared_previous),
        }
    }
}

fn name_for_file(folder: &Path) -> String {
    let path = folder.to_string_lossy().to_lowercase();
    let first = path.chars().count().saturating_sub(LONGEST_FOLDER_IN_NAME);
    path.trim_end_matches(['/', '\\'])
        .chars()
        .skip(first)
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum InstallOutcome {
    Installed { kept_previous: bool },
    AlreadyInstalled,
}

impl InstallOutcome {
    const fn message(self, locale: Locale) -> &'static str {
        match self {
            Self::Installed {
                kept_previous: false,
            } => locale.pick(
                "Listo: Claude Code enviará sus límites a Refined Windows.",
                "Done: Claude Code will send its limits to Refined Windows.",
            ),
            Self::Installed {
                kept_previous: true,
            } => {
                locale.pick(
                "Listo: Claude Code enviará sus límites a Refined Windows y seguirá mostrando tu línea de estado anterior.",
                "Done: Claude Code will send its limits to Refined Windows and keep showing your previous status line.",
            )
            }
            Self::AlreadyInstalled => {
                locale.pick(
                "Ya estaba instalado: Claude Code envía sus límites a Refined Windows.",
                "It was already installed: Claude Code sends its limits to Refined Windows.",
            )
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum UninstallOutcome {
    Restored,
    Removed,
    NotInstalled,
}

impl UninstallOutcome {
    const fn message(self, locale: Locale) -> &'static str {
        match self {
            Self::Restored => locale.pick(
                "Listo: se ha restaurado tu línea de estado anterior.",
                "Done: your previous status line is back.",
            ),
            Self::Removed => locale.pick(
                "Listo: Claude Code ya no envía sus límites a Refined Windows.",
                "Done: Claude Code no longer sends its limits to Refined Windows.",
            ),
            Self::NotInstalled => {
                locale.pick(
                "No había nada que quitar: la línea de estado de Claude Code no es la de Refined Windows.",
                "There was nothing to remove: the status line of Claude Code is not the one from Refined Windows.",
            )
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum SetupError {
    NoConfigFolder,
    NoDataFolder(io::Error),
    NoExecutablePath(io::Error),
    ReadSettings(io::Error),
    InvalidSettings,
    SettingsChanged,
    WriteSettings(io::Error),
    Backup(io::Error),
    Previous(io::Error),
}

impl SetupError {
    /// The kind of failure, for the log.
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoConfigFolder => "no folder of Claude Code",
            Self::NoDataFolder(_) => "no data folder",
            Self::NoExecutablePath(_) => "no path of the program",
            Self::ReadSettings(_) => "its settings could not be read",
            Self::InvalidSettings => "its settings are not valid",
            Self::SettingsChanged => "its settings keep changing",
            Self::WriteSettings(_) => "its settings could not be saved",
            Self::Backup(_) => "no copy of its settings",
            Self::Previous(_) => "the previous status line failed",
        }
    }

    fn text(&self, locale: Locale) -> String {
        let (what, cause) = match self {
            Self::NoConfigFolder => (
                locale.pick(
                    "no se encontró la carpeta de Claude Code porque USERPROFILE no está definido",
                    "the folder of Claude Code was not found because USERPROFILE is not set",
                ),
                None,
            ),
            Self::InvalidSettings => (
                locale.pick(
                    "settings.json no es un objeto JSON válido; corrígelo y vuelve a intentarlo",
                    "settings.json is not a valid JSON object; fix it and try again",
                ),
                None,
            ),
            Self::SettingsChanged => (
                locale.pick(
                    "otro programa está cambiando settings.json; vuelve a intentarlo",
                    "another program is changing settings.json; try again",
                ),
                None,
            ),
            Self::NoDataFolder(error) => (
                locale.pick(
                    "no se pudo abrir la carpeta de datos de Refined Windows",
                    "the data folder of Refined Windows could not be opened",
                ),
                Some(error),
            ),
            Self::NoExecutablePath(error) => (
                locale.pick(
                    "no se pudo saber dónde está refined-windows.exe",
                    "the location of refined-windows.exe could not be found",
                ),
                Some(error),
            ),
            Self::ReadSettings(error) => (
                locale.pick(
                    "no se pudo leer settings.json",
                    "settings.json could not be read",
                ),
                Some(error),
            ),
            Self::WriteSettings(error) => (
                locale.pick(
                    "no se pudo guardar settings.json",
                    "settings.json could not be saved",
                ),
                Some(error),
            ),
            Self::Backup(error) => (
                locale.pick(
                    "no se pudo crear la copia de seguridad de settings.json",
                    "the backup of settings.json could not be created",
                ),
                Some(error),
            ),
            Self::Previous(error) => (
                locale.pick(
                    "no se pudo guardar o leer la línea de estado anterior",
                    "the previous status line could not be saved or read",
                ),
                Some(error),
            ),
        };
        cause.map_or_else(|| what.to_owned(), |error| format!("{what} ({error})"))
    }
}

#[derive(Serialize, Deserialize)]
struct PreviousRecord {
    version: u32,
    status_line: Option<Value>,
}

fn report(outcome: Result<&str, SetupError>, locale: Locale) -> ExitCode {
    match outcome {
        Ok(message) => {
            if terminal::print(message).is_err() {
                show_as_toast(message.to_owned(), locale);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let message = format!(
                "{}: {}.",
                locale.pick(
                    "No se pudo cambiar la configuración de Claude Code",
                    "The settings of Claude Code could not be changed"
                ),
                error.text(locale)
            );
            if terminal::print_error(&message).is_err() {
                show_as_toast(message, locale);
            }
            ExitCode::FAILURE
        }
    }
}

fn show_as_toast(message: String, locale: Locale) {
    let _shown = std::thread::spawn(move || {
        toast::show_message(
            locale.pick("Línea de estado de Claude Code", "Claude Code status line"),
            &message,
            Popup::Shown,
        )
    })
    .join();
}

pub(crate) fn settings_of_claude() -> Result<PathBuf, SetupError> {
    locations().map(|locations| locations.settings)
}

fn locations() -> Result<Locations, SetupError> {
    let data_folder = paths::data_folder().map_err(SetupError::NoDataFolder)?;
    let usual = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".claude"));
    let chosen = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|chosen| Some(chosen) != usual.as_ref());
    let own_config = chosen.is_some();
    let config_folder = chosen.or(usual).ok_or(SetupError::NoConfigFolder)?;
    Ok(Locations::new(&config_folder, own_config, &data_folder))
}

fn our_command() -> Result<String, SetupError> {
    let executable = std::env::current_exe().map_err(SetupError::NoExecutablePath)?;
    if statusline::git_bash().is_some() {
        return Ok(command_for_bash(&executable));
    }
    let short = short_folder(&executable)
        .map(|folder| folder.join(OUR_EXECUTABLE_NAME))
        .filter(|short| short.is_file());
    Ok(command_for_powershell(&executable, short.as_deref()))
}

fn command_for_bash(executable: &Path) -> String {
    let path = with_forward_slashes(executable);
    let word = if is_plain(&path) {
        path
    } else {
        quoted_for_bash(&path)
    };
    format!("{word} {OUR_SUBCOMMAND}")
}

fn command_for_powershell(executable: &Path, short: Option<&Path>) -> String {
    let path = with_forward_slashes(executable);
    let plain = [Some(path.clone()), short.map(with_forward_slashes)]
        .into_iter()
        .flatten()
        .find(|path| is_plain(path));
    let word = plain.unwrap_or_else(|| format!("& '{}'", path.replace('\'', "''")));
    format!("{word} {OUR_SUBCOMMAND}")
}

fn with_forward_slashes(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('\\', "/")
}

fn is_plain(path: &str) -> bool {
    path.chars()
        .all(|character| character.is_ascii_alphanumeric() || "/:._-~".contains(character))
}

fn short_folder(executable: &Path) -> Option<PathBuf> {
    let folder = HSTRING::from(executable.parent()?.as_os_str());
    let mut short = vec![0; MAX_PATH_CHARACTERS];
    // SAFETY: `folder` is a NUL-terminated wide string and `short` is writable for its whole
    // length; both outlive the call.
    let length = unsafe { GetShortPathNameW(&folder, Some(&mut short)) };
    let written = short.get(..usize::try_from(length).ok()?)?;
    (!written.is_empty()).then(|| PathBuf::from(OsString::from_wide(written)))
}

fn quoted_for_bash(path: &str) -> String {
    let escaped: String = path
        .chars()
        .flat_map(|character| {
            let escape = matches!(character, '"' | '$' | '`' | '\\').then_some('\\');
            escape.into_iter().chain([character])
        })
        .collect();
    format!("\"{escaped}\"")
}

fn our_status_line(command: &str, current: Option<&Value>) -> Value {
    let mut status_line = current
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    status_line.insert("type".to_owned(), Value::from("command"));
    status_line.insert("command".to_owned(), Value::from(command));
    Value::Object(status_line)
}

fn command_of(status_line: &Value) -> Option<&str> {
    (status_line.get("type")?.as_str()? == "command")
        .then(|| status_line.get("command")?.as_str())
        .flatten()
}

fn is_ours(status_line: &Value) -> bool {
    command_of(status_line).is_some_and(is_our_command)
}

fn is_our_command(command: &str) -> bool {
    our_part(command).is_some()
}

/// The same line from the folder of today, with whatever the user wrote around our command.
fn moved_to(command: &str, current: &str) -> Option<String> {
    let ours = our_part(current)?;
    Some(format!(
        "{}{command}{}",
        &current[..ours.start],
        &current[ours.end..]
    ))
}

fn our_part(command: &str) -> Option<Range<usize>> {
    let current = std::env::current_exe().ok();
    let current = current
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    [Some(OUR_EXECUTABLE_NAME), current]
        .into_iter()
        .flatten()
        .find_map(|name| status_line_part(command, name))
}

/// The user may have added arguments, or other commands before or after ours.
fn status_line_part(command: &str, executable: &str) -> Option<Range<usize>> {
    let lowercase = command.to_ascii_lowercase();
    let executable = executable.to_ascii_lowercase();
    lowercase.match_indices(&executable).find_map(|(at, _)| {
        let is_whole_name = lowercase[..at]
            .chars()
            .next_back()
            .is_none_or(|before| r#"/\"'&;|( "#.contains(before));
        let rest = &lowercase[at + executable.len()..];
        let after = rest.trim_start_matches(['"', '\'']);
        let subcommand = after.trim_start();
        let runs = is_whole_name
            && subcommand.len() < after.len()
            && subcommand
                .strip_prefix(OUR_SUBCOMMAND)
                .is_some_and(|rest| !rest.starts_with(|next: char| next.is_alphanumeric()));
        let quote = rest.chars().next().filter(|next| "\"'".contains(*next));
        runs.then(|| {
            let end = lowercase.len() - subcommand.len() + OUR_SUBCOMMAND.len();
            start_of_path(&command[..at], quote)..end
        })
    })
}

/// PowerShell needs its `&` before a path in quotes, which is part of our command too.
fn start_of_path(before: &str, quote: Option<char>) -> usize {
    let Some(quote) = quote else {
        return before
            .rfind(|character: char| character.is_whitespace() || "&;|(".contains(character))
            .map_or(0, |at| at + 1);
    };
    let opening = before.rfind(quote).unwrap_or_default();
    let outside = before[..opening].trim_end();
    match outside.strip_suffix('&') {
        Some(call) if quote == '\'' && !call.ends_with('&') => call.len(),
        _ => opening,
    }
}

/// Claude Code writes the same file, so a change made meanwhile is read again and kept.
pub(crate) fn while_settings_change<T>(
    attempt: impl Fn() -> Result<T, SetupError>,
) -> Result<T, SetupError> {
    let mut outcome = attempt();
    for _ in 1..WRITE_ATTEMPTS {
        if !matches!(outcome, Err(SetupError::SettingsChanged)) {
            break;
        }
        outcome = attempt();
    }
    outcome
}

fn install(locations: &Locations, command: &str) -> Result<InstallOutcome, SetupError> {
    while_settings_change(|| install_once(locations, command))
}

fn uninstall(locations: &Locations) -> Result<UninstallOutcome, SetupError> {
    while_settings_change(|| uninstall_once(locations))
}

fn install_once(locations: &Locations, command: &str) -> Result<InstallOutcome, SetupError> {
    let existing = read_settings(&locations.settings)?;
    let mut settings = existing
        .as_ref()
        .map_or_default(|existing| existing.values.clone());
    let current = settings.get(STATUS_LINE_KEY).cloned();
    let runs_ours = current
        .as_ref()
        .and_then(command_of)
        .is_some_and(|current| is_our_command(current) && current.contains(command));
    let wanted = our_status_line(
        &current
            .as_ref()
            .and_then(command_of)
            .and_then(|current| moved_to(command, current))
            .unwrap_or_else(|| command.to_owned()),
        current.as_ref(),
    );
    if runs_ours {
        return Ok(InstallOutcome::AlreadyInstalled);
    }
    let kept_previous = match current.filter(|status_line| !is_ours(status_line)) {
        Some(previous) => {
            write_previous(&locations.previous, Some(previous))?;
            true
        }
        None if settings.contains_key(STATUS_LINE_KEY) => locations
            .read_previous()?
            .is_some_and(|record| record.status_line.is_some()),
        None => {
            write_previous(&locations.previous, None)?;
            false
        }
    };
    if let Some(existing) = &existing {
        back_up(&locations.settings, &existing.bytes)?;
    }
    settings.insert(STATUS_LINE_KEY.to_owned(), wanted);
    write_settings(&locations.settings, existing.as_ref(), &settings)?;
    Ok(InstallOutcome::Installed { kept_previous })
}

fn uninstall_once(locations: &Locations) -> Result<UninstallOutcome, SetupError> {
    let Some(existing) = read_settings(&locations.settings)? else {
        return Ok(UninstallOutcome::NotInstalled);
    };
    let mut settings = existing.values.clone();
    let installed = settings.get(STATUS_LINE_KEY).is_some_and(is_ours);
    if !installed {
        return Ok(UninstallOutcome::NotInstalled);
    }
    let previous = locations
        .read_previous()?
        .and_then(|record| record.status_line);
    let outcome = if let Some(previous) = previous {
        settings.insert(STATUS_LINE_KEY.to_owned(), previous);
        UninstallOutcome::Restored
    } else {
        settings.shift_remove(STATUS_LINE_KEY);
        UninstallOutcome::Removed
    };
    write_settings(&locations.settings, Some(&existing), &settings)?;
    remove_previous(&locations.previous)?;
    Ok(outcome)
}

pub(crate) struct ExistingSettings {
    pub(crate) bytes: Vec<u8>,
    pub(crate) values: Map<String, Value>,
}

pub(crate) fn read_settings(path: &Path) -> Result<Option<ExistingSettings>, SetupError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(SetupError::ReadSettings(error)),
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| SetupError::InvalidSettings)?;
    let text = text.strip_prefix(UTF8_BOM).unwrap_or(text);
    let values = if text.trim().is_empty() {
        Map::new()
    } else if let Ok(Value::Object(values)) = serde_json::from_str(text) {
        values
    } else {
        return Err(SetupError::InvalidSettings);
    };
    Ok(Some(ExistingSettings { bytes, values }))
}

pub(crate) fn write_settings(
    path: &Path,
    existing: Option<&ExistingSettings>,
    settings: &Map<String, Value>,
) -> Result<(), SetupError> {
    let mut bytes = serde_json::to_vec_pretty(settings).map_err(io::Error::other);
    if let Ok(bytes) = &mut bytes {
        bytes.push(b'\n');
    }
    let is_the_one_read = match (fs::read(path), existing) {
        (Ok(now), Some(existing)) => now == existing.bytes,
        (Err(error), None) => error.kind() == io::ErrorKind::NotFound,
        _ => false,
    };
    if !is_the_one_read {
        return Err(SetupError::SettingsChanged);
    }
    bytes
        .and_then(|bytes| write_atomically(path, &bytes))
        .map_err(SetupError::WriteSettings)
}

fn back_up(settings: &Path, bytes: &[u8]) -> Result<(), SetupError> {
    let backup = beside(settings, BACKUP_SUFFIX);
    if backup.try_exists().map_err(SetupError::Backup)? {
        return Ok(());
    }
    durable_file::replace(&backup, bytes).map_err(SetupError::Backup)
}

/// The settings as they were the last time the hooks were added.
pub(crate) fn back_up_before_hooks(settings: &Path, bytes: &[u8]) -> Result<(), SetupError> {
    durable_file::replace(&beside(settings, HOOKS_BACKUP_SUFFIX), bytes).map_err(SetupError::Backup)
}

fn beside(settings: &Path, suffix: &str) -> PathBuf {
    let mut name = settings.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn read_previous(path: &Path) -> Result<Option<PreviousRecord>, SetupError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(SetupError::Previous(error)),
    };
    let record: PreviousRecord = serde_json::from_slice(&bytes)
        .map_err(|error| SetupError::Previous(io::Error::other(error)))?;
    Ok((record.version == PREVIOUS_VERSION).then_some(record))
}

fn write_previous(path: &Path, status_line: Option<Value>) -> Result<(), SetupError> {
    let record = PreviousRecord {
        version: PREVIOUS_VERSION,
        status_line,
    };
    serde_json::to_vec_pretty(&record)
        .map_err(io::Error::other)
        .and_then(|bytes| write_atomically(path, &bytes))
        .map_err(SetupError::Previous)
}

fn remove_previous(path: &Path) -> Result<(), SetupError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(SetupError::Previous(error)),
        _ => Ok(()),
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let linked = fs::canonicalize(path);
    durable_file::replace(linked.as_deref().unwrap_or(path), bytes)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const COMMAND: &str = "C:/Fixture/refined-windows.exe statusline";

    struct Sandbox {
        root: PathBuf,
        locations: Locations,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "refined-windows-claude-setup-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("claude")).unwrap();
            fs::create_dir_all(root.join("data")).unwrap();
            let locations = Locations::new(&root.join("claude"), false, &root.join("data"));
            Self { root, locations }
        }

        fn with_settings(name: &str, settings: &Value) -> Self {
            let sandbox = Self::new(name);
            fs::write(
                &sandbox.locations.settings,
                serde_json::to_vec_pretty(settings).unwrap(),
            )
            .unwrap();
            sandbox
        }

        fn settings(&self) -> Value {
            serde_json::from_slice(&fs::read(&self.locations.settings).unwrap()).unwrap()
        }

        fn remembered(&self) -> Option<Value> {
            read_previous(&self.locations.previous)
                .unwrap()
                .expect("a remembered record")
                .status_line
        }

        fn backup(&self) -> PathBuf {
            self.root
                .join("claude")
                .join("settings.json.refined-windows-backup")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn previous_line() -> Value {
        json!({"type": "command", "command": "bash ~/fixture-status.sh", "padding": 1})
    }

    #[test]
    fn install_without_a_previous_status_line_adds_ours_and_keeps_other_keys() {
        let sandbox = Sandbox::with_settings("fresh", &json!({"theme": "dark", "model": "x"}));
        let outcome = install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(
            outcome,
            InstallOutcome::Installed {
                kept_previous: false
            }
        );
        assert_eq!(
            sandbox.settings(),
            json!({
                "theme": "dark",
                "model": "x",
                "statusLine": {"type": "command", "command": COMMAND}
            })
        );
        assert_eq!(sandbox.remembered(), None);
    }

    #[test]
    fn the_order_of_the_settings_survives_install_and_uninstall() {
        let original = json!({
            "theme": "dark",
            "env": {"Z": "1", "A": "2"},
            "model": "x"
        });
        let sandbox = Sandbox::with_settings("order", &original);
        let keys = |settings: &Value| -> Vec<String> {
            settings.as_object().unwrap().keys().cloned().collect()
        };
        install(&sandbox.locations, COMMAND).unwrap();
        let installed = sandbox.settings();
        assert_eq!(keys(&installed), ["theme", "env", "model", "statusLine"]);
        assert_eq!(keys(&installed["env"]), ["Z", "A"]);
        uninstall(&sandbox.locations).unwrap();
        assert_eq!(keys(&sandbox.settings()), ["theme", "env", "model"]);
    }

    #[test]
    fn install_with_a_previous_status_line_remembers_it() {
        let sandbox = Sandbox::with_settings(
            "previous",
            &json!({"theme": "dark", "statusLine": previous_line()}),
        );
        let outcome = install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(
            outcome,
            InstallOutcome::Installed {
                kept_previous: true
            }
        );
        assert_eq!(
            sandbox.settings()["statusLine"],
            json!({"type": "command", "command": COMMAND, "padding": 1})
        );
        assert_eq!(sandbox.remembered(), Some(previous_line()));
        assert_eq!(
            previous_command_in(&sandbox.locations).as_deref(),
            Some("bash ~/fixture-status.sh")
        );
    }

    #[test]
    fn each_folder_of_claude_code_remembers_its_own_line() {
        let sandbox = Sandbox::with_settings("folders", &json!({"statusLine": previous_line()}));
        let work = sandbox.root.join("work");
        fs::create_dir_all(&work).unwrap();
        let other = json!({"statusLine": {"type": "command", "command": "other"}});
        fs::write(work.join(SETTINGS_FILE_NAME), other.to_string()).unwrap();
        let work = Locations::new(&work, true, &sandbox.root.join("data"));
        install(&sandbox.locations, COMMAND).unwrap();
        install(&work, COMMAND).unwrap();
        assert_eq!(previous_command_in(&work).as_deref(), Some("other"));
        assert_eq!(
            previous_command_in(&sandbox.locations).as_deref(),
            Some("bash ~/fixture-status.sh")
        );
        uninstall(&work).unwrap();
        assert_eq!(sandbox.remembered(), Some(previous_line()));
    }

    #[test]
    fn an_edited_line_that_runs_ours_is_left_alone() {
        let edited =
            json!({"statusLine": {"type": "command", "command": format!("{COMMAND} | head -1")}});
        let sandbox = Sandbox::with_settings("edited", &edited);
        let outcome = install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(outcome, InstallOutcome::AlreadyInstalled);
        assert_eq!(sandbox.settings(), edited);
    }

    #[test]
    fn a_moved_executable_keeps_what_the_user_wrote_around_ours() {
        let moved = "\"C:/New Place/refined-windows.exe\" statusline";
        for (old, new) in [
            (
                "C:/old/refined-windows.exe statusline | head -1",
                format!("{moved} | head -1"),
            ),
            (
                "date && \"C:/Old Place/refined-windows.exe\" statusline; echo",
                format!("date && {moved}; echo"),
            ),
            (
                "Get-Date; & 'C:/Old Place/refined-windows.exe' statusline",
                format!("Get-Date; {moved}"),
            ),
            ("refined-windows.exe statusline", moved.to_owned()),
        ] {
            assert_eq!(moved_to(moved, old), Some(new));
        }
        assert_eq!(moved_to(moved, "other statusline"), None);
        let edited = json!({"statusLine": {"type": "command", "command": "C:/old/refined-windows.exe statusline | head -1"}});
        let sandbox = Sandbox::with_settings("moved-edited", &edited);
        install(&sandbox.locations, moved).unwrap();
        assert_eq!(
            sandbox.settings()["statusLine"]["command"],
            json!(format!("{moved} | head -1"))
        );
    }

    #[test]
    fn settings_changed_meanwhile_are_not_overwritten() {
        let sandbox = Sandbox::with_settings("meanwhile", &json!({"theme": "dark"}));
        let path = &sandbox.locations.settings;
        let read = read_settings(path).unwrap().unwrap();
        fs::write(path, r#"{"theme":"light"}"#).unwrap();
        let written = write_settings(path, Some(&read), &read.values);
        assert!(matches!(written, Err(SetupError::SettingsChanged)));
        assert_eq!(sandbox.settings(), json!({"theme": "light"}));
    }

    #[test]
    fn there_is_no_previous_command_without_a_previous_line() {
        let sandbox = Sandbox::with_settings("no-command", &json!({}));
        assert_eq!(previous_command_in(&sandbox.locations), None);
        install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(previous_command_in(&sandbox.locations), None);
    }

    #[test]
    fn install_creates_the_settings_file_when_missing() {
        let sandbox = Sandbox::new("missing");
        install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(
            sandbox.settings(),
            json!({"statusLine": {"type": "command", "command": COMMAND}})
        );
        assert!(!sandbox.backup().exists());
    }

    #[test]
    fn install_twice_changes_nothing_the_second_time() {
        let sandbox = Sandbox::with_settings("twice", &json!({"statusLine": previous_line()}));
        install(&sandbox.locations, COMMAND).unwrap();
        let after_first = fs::read(&sandbox.locations.settings).unwrap();
        let outcome = install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(outcome, InstallOutcome::AlreadyInstalled);
        assert_eq!(fs::read(&sandbox.locations.settings).unwrap(), after_first);
        assert_eq!(sandbox.remembered(), Some(previous_line()));
    }

    #[test]
    fn install_from_a_moved_executable_keeps_the_original_previous_line() {
        let sandbox = Sandbox::with_settings("moved", &json!({"statusLine": previous_line()}));
        install(&sandbox.locations, COMMAND).unwrap();
        let moved = "\"C:/New Place/refined-windows.exe\" statusline";
        let outcome = install(&sandbox.locations, moved).unwrap();
        assert_eq!(
            outcome,
            InstallOutcome::Installed {
                kept_previous: true
            }
        );
        assert_eq!(sandbox.settings()["statusLine"]["command"], json!(moved));
        assert_eq!(sandbox.remembered(), Some(previous_line()));
    }

    #[test]
    fn uninstall_restores_the_previous_status_line() {
        let original = json!({"theme": "dark", "statusLine": previous_line()});
        let sandbox = Sandbox::with_settings("restore", &original);
        install(&sandbox.locations, COMMAND).unwrap();
        let outcome = uninstall(&sandbox.locations).unwrap();
        assert_eq!(outcome, UninstallOutcome::Restored);
        assert_eq!(sandbox.settings(), original);
        assert!(!sandbox.locations.previous.exists());
    }

    #[test]
    fn uninstall_removes_the_key_when_there_was_no_previous_line() {
        let original = json!({"theme": "dark"});
        let sandbox = Sandbox::with_settings("remove", &original);
        install(&sandbox.locations, COMMAND).unwrap();
        let outcome = uninstall(&sandbox.locations).unwrap();
        assert_eq!(outcome, UninstallOutcome::Removed);
        assert_eq!(sandbox.settings(), original);
    }

    #[test]
    fn uninstall_leaves_a_status_line_that_is_not_ours() {
        let original = json!({"statusLine": previous_line()});
        let sandbox = Sandbox::with_settings("foreign", &original);
        let before = fs::read(&sandbox.locations.settings).unwrap();
        let outcome = uninstall(&sandbox.locations).unwrap();
        assert_eq!(outcome, UninstallOutcome::NotInstalled);
        assert_eq!(fs::read(&sandbox.locations.settings).unwrap(), before);
    }

    #[test]
    fn the_backup_holds_the_original_file_and_is_never_overwritten() {
        let sandbox = Sandbox::with_settings("backup", &json!({"statusLine": previous_line()}));
        let original = fs::read(&sandbox.locations.settings).unwrap();
        install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(fs::read(sandbox.backup()).unwrap(), original);
        uninstall(&sandbox.locations).unwrap();
        fs::write(&sandbox.locations.settings, br#"{"theme":"light"}"#).unwrap();
        install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(fs::read(sandbox.backup()).unwrap(), original);
    }

    #[test]
    fn invalid_settings_are_left_untouched() {
        let sandbox = Sandbox::new("invalid");
        fs::write(&sandbox.locations.settings, b"{ not json").unwrap();
        assert!(matches!(
            install(&sandbox.locations, COMMAND),
            Err(SetupError::InvalidSettings)
        ));
        assert_eq!(
            fs::read(&sandbox.locations.settings).unwrap(),
            b"{ not json"
        );
        assert!(!sandbox.backup().exists());
        assert!(!sandbox.locations.previous.exists());
    }

    #[test]
    fn a_byte_order_mark_does_not_stop_the_install() {
        let sandbox = Sandbox::new("bom");
        fs::write(&sandbox.locations.settings, "\u{feff}{\"theme\":\"dark\"}").unwrap();
        install(&sandbox.locations, COMMAND).unwrap();
        assert_eq!(sandbox.settings()["theme"], json!("dark"));
    }

    #[test]
    fn our_command_uses_forward_slashes_and_quotes_only_when_needed() {
        assert_eq!(
            command_for_bash(Path::new(r"C:\Tools\refined-windows.exe")),
            "C:/Tools/refined-windows.exe statusline"
        );
        assert_eq!(
            command_for_bash(Path::new(r"C:\Program Files (x86)\RW\refined-windows.exe")),
            "\"C:/Program Files (x86)/RW/refined-windows.exe\" statusline"
        );
        assert_eq!(
            command_for_bash(Path::new(r"\\?\C:\Tools\refined-windows.exe")),
            "C:/Tools/refined-windows.exe statusline"
        );
        assert_eq!(
            command_for_bash(Path::new(r"C:\Odd$Name\refined-windows.exe")),
            "\"C:/Odd\\$Name/refined-windows.exe\" statusline"
        );
    }

    #[test]
    fn without_git_bash_the_command_works_in_powershell() {
        let plain = Path::new(r"C:\Tools\refined-windows.exe");
        assert_eq!(
            command_for_powershell(plain, None),
            "C:/Tools/refined-windows.exe statusline"
        );
        let spaced = Path::new(r"C:\Ana's Apps\refined-windows.exe");
        let short = Path::new(r"C:\ANA'SA~1\refined-windows.exe");
        assert_eq!(
            command_for_powershell(spaced, Some(Path::new(r"C:\ANASAP~1\refined-windows.exe"))),
            "C:/ANASAP~1/refined-windows.exe statusline"
        );
        for command in [
            command_for_powershell(spaced, None),
            command_for_powershell(spaced, Some(short)),
        ] {
            assert_eq!(command, "& 'C:/Ana''s Apps/refined-windows.exe' statusline");
            assert!(is_our_command(&command));
        }
    }

    #[test]
    fn powershell_runs_a_program_in_a_folder_with_spaces() {
        let sandbox = Sandbox::new("with spaces it's");
        let program = sandbox.root.join("copy.exe");
        fs::copy(r"C:\Windows\System32\hostname.exe", &program).unwrap();
        let command = command_for_powershell(&program, None);
        let word = command.strip_suffix(OUR_SUBCOMMAND).unwrap();
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", word])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(short_folder(&program).is_some());
    }

    #[test]
    fn our_commands_are_recognised_wherever_the_executable_lives() {
        assert!(is_our_command("C:/Tools/refined-windows.exe statusline"));
        assert!(is_our_command(
            "\"C:\\Program Files\\RW\\Refined-Windows.EXE\" statusline"
        ));
        for edited in [
            "C:/Tools/refined-windows.exe statusline --compact",
            "cat | \"C:/My Tools/Refined-Windows.exe\" statusline | head -1",
            "& 'C:/My Tools/refined-windows.exe' statusline; echo done",
        ] {
            assert!(is_our_command(edited), "{edited}");
        }
        assert!(status_line_part("C:/Tools/bar.exe statusline", "Bar.exe").is_some());
        assert!(!is_our_command(
            "C:/Tools/not-refined-windows.exe statusline"
        ));
        assert!(!is_our_command("C:/Tools/refined-windows.exe statuslines"));
        assert!(!is_our_command("C:/Tools/refined-windows.exe"));
        assert!(!is_our_command("bash ~/statusline"));
        assert!(!is_our_command("C:/Tools/other.exe statusline"));
    }
}
