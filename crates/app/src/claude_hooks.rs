use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;

use refined_windows_sources::claude::{
    FOLLOWED_EVENTS, WAITS_FOR_AN_ANSWER, locate_cli, read_version,
};
use serde_json::{Map, Value, json};

use crate::claude_hook;
use crate::claude_setup::{
    SetupError, back_up_before_hooks, read_settings, settings_of_claude, while_settings_change,
    write_settings,
};
use crate::error_log::ErrorLog;
use crate::unfinished::Unfinished;

const HOOKS_KEY: &str = "hooks";
const OUR_NAME: &str = "refined-windows";
const LOG_NAME: &str = "Claude hooks";
/// Claude Code waits for the end of a session, and nothing more, while it closes.
const WAITS_WHILE_CLOSING: &str = "SessionEnd";
/// A question can wait for its answer the whole day.
const LONGEST_WAIT_SECONDS: u32 = 24 * 60 * 60;

static ARE_WANTED: AtomicBool = AtomicBool::new(false);
static APPLYING: Mutex<()> = Mutex::new(());

/// Adds our hooks to the settings of Claude Code, or takes them out. The last one asked for wins.
/// The app waits for `unfinished` before it ends.
pub(crate) fn apply_aside(
    are_wanted: bool,
    log: ErrorLog,
    unfinished: Option<Unfinished>,
    done: impl FnOnce(bool) + Send + 'static,
) {
    ARE_WANTED.store(are_wanted, Ordering::SeqCst);
    let _started = thread::Builder::new()
        .name("claude-hooks".to_owned())
        .spawn(move || {
            let _until_it_ends = unfinished;
            let turn = APPLYING.lock().unwrap_or_else(PoisonError::into_inner);
            let outcome = apply(ARE_WANTED.load(Ordering::SeqCst));
            drop(turn);
            if let Err(error) = &outcome {
                log.write(LOG_NAME, error.kind());
            }
            done(outcome.is_ok());
        });
}

fn apply(are_wanted: bool) -> Result<(), SetupError> {
    let settings = settings_of_claude()?;
    let hooks = if are_wanted {
        let executable = std::env::current_exe().map_err(SetupError::NoExecutablePath)?;
        let version = locate_cli().and_then(|claude| read_version(&claude));
        our_hooks(&executable, version)
    } else {
        Vec::new()
    };
    while_settings_change(|| write_hooks(&settings, &hooks))
}

/// An event that Claude Code does not know yet would show a warning in each session.
fn our_hooks(executable: &Path, version: Option<[u32; 3]>) -> Vec<(&'static str, Value)> {
    let command = executable.to_string_lossy().replace('\\', "/");
    let version = version.unwrap_or([u32::MAX; 3]);
    FOLLOWED_EVENTS
        .into_iter()
        .filter(|(_, since)| version >= *since)
        .map(|(event, _)| {
            let mut hook = json!({
                "type": "command",
                "command": command,
                "args": [claude_hook::COMMAND],
            });
            if event == WAITS_FOR_AN_ANSWER {
                hook["timeout"] = LONGEST_WAIT_SECONDS.into();
            } else if event != WAITS_WHILE_CLOSING {
                hook["async"] = true.into();
            }
            (event, json!({"hooks": [hook]}))
        })
        .collect()
}

fn write_hooks(path: &Path, ours: &[(&'static str, Value)]) -> Result<(), SetupError> {
    let existing = read_settings(path)?;
    let before = existing
        .as_ref()
        .map_or_default(|existing| existing.values.clone());
    let after = with_hooks(&before, ours)?;
    if after == before {
        return Ok(());
    }
    if let Some(existing) = existing.as_ref().filter(|_| !have_ours(&before)) {
        back_up_before_hooks(path, &existing.bytes)?;
    }
    write_settings(path, existing.as_ref(), &after)
}

/// The hooks of the user stay as they are, in their order.
fn with_hooks(
    settings: &Map<String, Value>,
    ours: &[(&'static str, Value)],
) -> Result<Map<String, Value>, SetupError> {
    let mut settings = settings.clone();
    let mut hooks = match settings.get(HOOKS_KEY) {
        Some(Value::Object(hooks)) => hooks.clone(),
        Some(_) => return Err(SetupError::InvalidSettings),
        None => Map::new(),
    };
    let had_ours = have_ours(&settings);
    hooks.retain(|_, groups| {
        let was_ours = holds_ours(groups);
        take_out_ours(groups);
        !(was_ours && groups.as_array().is_some_and(Vec::is_empty))
    });
    for (event, group) in ours {
        let groups = hooks.entry(*event).or_insert_with(|| json!([]));
        groups
            .as_array_mut()
            .ok_or(SetupError::InvalidSettings)?
            .push(group.clone());
    }
    if hooks.is_empty() && had_ours {
        settings.shift_remove(HOOKS_KEY);
    } else if !hooks.is_empty() {
        settings.insert(HOOKS_KEY.to_owned(), hooks.into());
    }
    Ok(settings)
}

fn hooks_of(group: &Value) -> impl Iterator<Item = &Value> {
    group
        .get(HOOKS_KEY)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn have_ours(settings: &Map<String, Value>) -> bool {
    let hooks = settings.get(HOOKS_KEY).and_then(Value::as_object);
    hooks.is_some_and(|hooks| hooks.values().any(holds_ours))
}

fn holds_ours(groups: &Value) -> bool {
    groups
        .as_array()
        .is_some_and(|groups| groups.iter().any(|group| hooks_of(group).any(is_ours)))
}

fn take_out_ours(groups: &mut Value) {
    let Some(groups) = groups.as_array_mut() else {
        return;
    };
    groups.retain_mut(|group| {
        if !hooks_of(group).any(is_ours) {
            return true;
        }
        let Some(hooks) = group.get_mut(HOOKS_KEY).and_then(Value::as_array_mut) else {
            return true;
        };
        hooks.retain(|hook| !is_ours(hook));
        !hooks.is_empty()
    });
}

/// Another program may use the same argument.
fn is_ours(hook: &Value) -> bool {
    hook.get("args") == Some(&json!([claude_hook::COMMAND]))
        && hook
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(runs_this_app)
}

/// Also a copy in another folder, or one with its version or the number of a copy in the name.
fn runs_this_app(command: &str) -> bool {
    let program = command.rsplit(['/', '\\']).next().unwrap_or(command);
    let lowercase = program.to_lowercase();
    let version = lowercase
        .strip_prefix(OUR_NAME)
        .and_then(|rest| rest.strip_suffix(".exe"));
    let is_version = |rest: &str| !rest.contains(|other: char| !is_of_a_version(other));
    let this_one = std::env::current_exe().ok();
    let this_one = this_one.as_deref().and_then(Path::file_name);
    version.is_some_and(is_version)
        || this_one.is_some_and(|name| name.eq_ignore_ascii_case(program))
}

fn is_of_a_version(character: char) -> bool {
    character.is_ascii_digit() || "-. ()".contains(character)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: Option<[u32; 3]> = Some([2, 1, 358]);

    fn object(value: Value) -> Map<String, Value> {
        let Value::Object(object) = value else {
            panic!("an object was expected");
        };
        object
    }

    fn installed(settings: &Map<String, Value>) -> Map<String, Value> {
        let ours = our_hooks(Path::new(r"C:\Fixture\refined-windows.exe"), LATEST);
        with_hooks(settings, &ours).expect("valid settings")
    }

    fn users_own() -> Map<String, Value> {
        object(json!({
            "model": "x",
            "hooks": {
                "Stop": [{"hooks": [{"type": "command", "command": "notify"}]}],
                "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "check"}]}]
            },
            "theme": "dark"
        }))
    }

    #[test]
    fn the_hooks_of_the_user_stay_and_come_back_as_they_were() {
        for settings in [users_own(), Map::new(), object(json!({"hooks": {}}))] {
            let with_ours = installed(&settings);
            assert_ne!(with_ours, settings);
            assert_eq!(installed(&with_ours), with_ours);
            let without = with_hooks(&with_ours, &[]).expect("valid settings");
            let mut expected = settings;
            if expected.get(HOOKS_KEY) == Some(&json!({})) {
                expected.remove(HOOKS_KEY);
            }
            assert_eq!(without, expected);
        }
        let stop = &installed(&users_own())[HOOKS_KEY]["Stop"];
        assert_eq!(stop[0]["hooks"][0]["command"], "notify");
        assert_eq!(stop.as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn the_copy_is_the_last_one_without_our_hooks() {
        let folder = std::env::temp_dir().join(format!("refined-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let path = folder.join("settings.json");
        let copy = folder.join("settings.json.refined-windows-hooks-backup");
        let hooks = |program: &str| our_hooks(Path::new(program), LATEST);
        for theme in ["dark", "light"] {
            let original = format!("{{\"theme\": \"{theme}\"}}");
            std::fs::write(&path, &original).expect("written");
            for program in [
                r"C:\App\refined-windows.exe",
                r"D:\Other\refined-windows.exe",
            ] {
                write_hooks(&path, &hooks(program)).expect("installed");
                assert_eq!(std::fs::read_to_string(&copy).expect("a copy"), original);
            }
            write_hooks(&path, &[]).expect("taken out");
            assert_eq!(std::fs::read_to_string(&copy).expect("a copy"), original);
        }
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn a_program_that_moved_leaves_one_hook() {
        let moved = our_hooks(Path::new(r"D:\Other\refined-windows.exe"), LATEST);
        let settings = with_hooks(&installed(&Map::new()), &moved).expect("valid settings");
        let groups = settings[HOOKS_KEY]["Stop"].as_array().expect("groups");
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0]["hooks"][0]["command"],
            "D:/Other/refined-windows.exe"
        );
    }

    #[test]
    fn a_hook_of_another_program_with_our_argument_stays() {
        let of_others = object(json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": "C:/refined-windows/other.exe", "args": ["claude-hook"]},
            {"type": "command", "command": "other", "args": ["run", "claude-hook"]},
            {"type": "command", "command": "refined-windows.exe", "args": ["x", "claude-hook"]}
        ]}]}}));
        let with_ours = installed(&of_others);
        assert_eq!(
            with_ours[HOOKS_KEY]["Stop"][0],
            of_others[HOOKS_KEY]["Stop"][0]
        );
        let without = with_hooks(&with_ours, &[]).expect("valid settings");
        assert_eq!(without, of_others);
    }

    #[test]
    fn a_copy_of_this_app_is_known_by_its_name() {
        for command in [
            "D:/Apps/refined-windows.exe",
            r"D:\Apps\Refined-Windows-0.11.0.exe",
            "D:/Apps/refined-windows (1).exe",
        ] {
            assert!(runs_this_app(command), "{command}");
        }
        let this_one = std::env::current_exe().expect("a path");
        assert!(runs_this_app(&this_one.to_string_lossy()));
        for command in [
            "D:/refined-windows/other.exe",
            "D:/Apps/refined-windows-helper.exe",
            "D:/Apps/refined-windows.exe.cmd",
        ] {
            assert!(!runs_this_app(command), "{command}");
        }
    }

    #[test]
    fn only_a_request_and_the_end_make_claude_wait() {
        let settings = installed(&Map::new());
        let hook = |event: &str| &settings[HOOKS_KEY][event][0]["hooks"][0];
        assert_eq!(hook("PreToolUse")["async"], true);
        assert_eq!(hook("PermissionRequest").get("async"), None);
        assert_eq!(hook("PermissionRequest")["timeout"], LONGEST_WAIT_SECONDS);
        assert_eq!(hook("SessionEnd").get("async"), None);
    }

    #[test]
    fn an_older_claude_code_gets_only_the_events_it_knows() {
        let events = |version| {
            let hooks = our_hooks(Path::new("a.exe"), version);
            hooks
                .into_iter()
                .map(|(event, _)| event)
                .collect::<Vec<_>>()
        };
        assert!(events(LATEST).contains(&"Interrupt"));
        assert!(!events(Some([2, 1, 300])).contains(&"Interrupt"));
        assert_eq!(events(Some([2, 0, 5])), [""; 0]);
    }

    #[test]
    fn settings_that_are_not_understood_are_left_alone() {
        let strange = object(json!({"hooks": ["x"]}));
        assert!(with_hooks(&strange, &[]).is_err());
    }
}
