use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::CodexError;
use super::session::{SessionLimits, parse_session_tail};

pub(super) const SESSION_TAIL_BYTES: u64 = 256 * 1024;

const DAY_FOLDERS_TO_COMPARE: usize = 2;
const SESSIONS_TO_COMPARE: usize = 8;
const SESSION_EXTENSION: &str = "jsonl";

pub fn sessions_folder() -> Option<PathBuf> {
    sessions_folder_from(env::var_os("CODEX_HOME"), env::var_os("USERPROFILE"))
}

fn sessions_folder_from(
    codex_home: Option<OsString>,
    user_profile: Option<OsString>,
) -> Option<PathBuf> {
    let absolute = |value: OsString| Some(PathBuf::from(value)).filter(|path| path.is_absolute());
    let home = codex_home.and_then(absolute).or_else(|| {
        user_profile
            .and_then(absolute)
            .map(|profile| profile.join(".codex"))
    })?;
    Some(home.join("sessions"))
}

pub fn read_newest_session(sessions: &Path) -> Result<SessionLimits, CodexError> {
    newest_limits_in(&session_files_newest_first(
        sessions,
        DAY_FOLDERS_TO_COMPARE,
    ))
}

pub(super) fn read_newest_session_of_any_day(sessions: &Path) -> Result<SessionLimits, CodexError> {
    newest_limits_in(&session_files_newest_first(sessions, usize::MAX))
}

fn newest_limits_in(newest_first: &[PathBuf]) -> Result<SessionLimits, CodexError> {
    let mut newest: Option<SessionLimits> = None;
    let mut failure = CodexError::NoSessionFile;
    for path in newest_first.iter().take(SESSIONS_TO_COMPARE) {
        match read_session_file(path) {
            Ok(read)
                if newest
                    .as_ref()
                    .is_none_or(|kept| read.recorded_at > kept.recorded_at) =>
            {
                newest = Some(read);
            }
            Ok(_) => {}
            Err(error) => failure = error,
        }
    }
    newest.ok_or(failure)
}

pub(super) fn read_session_file(path: &Path) -> Result<SessionLimits, CodexError> {
    let tail = read_tail(path, SESSION_TAIL_BYTES).map_err(CodexError::SessionRead)?;
    parse_session_tail(&tail)
}

fn session_files_newest_first(sessions: &Path, days: usize) -> Vec<PathBuf> {
    let mut files = session_files_of_last_days(sessions, days);
    files.sort_by(|(path, modified), (other_path, other_modified)| {
        (other_modified, other_path).cmp(&(modified, path))
    });
    files.into_iter().map(|(path, _)| path).collect()
}

fn session_files_of_last_days(sessions: &Path, days: usize) -> Vec<(PathBuf, SystemTime)> {
    numbered_folders_newest_first(sessions)
        .iter()
        .flat_map(|year| numbered_folders_newest_first(year))
        .flat_map(|month| numbered_folders_newest_first(&month))
        .map(|day| session_files_in(&day))
        .filter(|files| !files.is_empty())
        .take(days)
        .flatten()
        .collect()
}

fn numbered_folders_newest_first(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut folders: Vec<(u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let number = entry.file_name().to_str()?.parse().ok()?;
            Some((number, entry.path()))
        })
        .collect();
    folders.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
    folders.into_iter().map(|(_, path)| path).collect()
}

fn session_files_in(day: &Path) -> Vec<(PathBuf, SystemTime)> {
    let Ok(entries) = fs::read_dir(day) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == SESSION_EXTENSION)
        })
        .filter_map(|entry| {
            let metadata = fs::metadata(entry.path()).ok()?;
            let modified = metadata.modified().ok()?;
            metadata.is_file().then(|| (entry.path(), modified))
        })
        .collect()
}

fn read_tail(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let start = length.saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    file.take(limit).read_to_end(&mut tail)?;
    if start > 0 {
        let first_line_end = tail
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(tail.len(), |index| index + 1);
        tail.drain(..first_line_end);
    }
    Ok(tail)
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::time::Duration;

    use super::*;

    const LIMITS_LINE: &str = r#"{"timestamp":"2030-03-17T09:15:30Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":42,"window_minutes":300,"resets_at":1900000000}}}}"#;

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let path = env::temp_dir().join(format!(
                "refined-windows-sessions-{name}-{}",
                std::process::id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).expect("temp folder");
            Self(path)
        }

        fn session(&self, day: &str, name: &str, age: Duration) -> PathBuf {
            let folder = self.0.join(day);
            fs::create_dir_all(&folder).expect("day folder");
            let path = folder.join(name);
            fs::write(&path, format!("{LIMITS_LINE}\n")).expect("session file");
            let modified = SystemTime::now() - age;
            File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_times(FileTimes::new().set_modified(modified)))
                .expect("set modified time");
            path
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn minutes(count: u64) -> Duration {
        Duration::from_mins(count)
    }

    #[test]
    fn codex_home_wins_over_the_user_profile() {
        let folder = sessions_folder_from(
            Some(OsString::from(r"D:\CodexHome")),
            Some(OsString::from(r"C:\Users\Someone")),
        );
        assert_eq!(folder, Some(PathBuf::from(r"D:\CodexHome\sessions")));
    }

    #[test]
    fn without_codex_home_the_profile_folder_is_used() {
        let expected = Some(PathBuf::from(r"C:\Users\Someone\.codex\sessions"));
        let profile = || Some(OsString::from(r"C:\Users\Someone"));
        assert_eq!(sessions_folder_from(None, profile()), expected);
        assert_eq!(
            sessions_folder_from(Some(OsString::new()), profile()),
            expected
        );
        assert_eq!(
            sessions_folder_from(Some(OsString::from("relative")), profile()),
            expected
        );
    }

    #[test]
    fn no_known_home_gives_no_folder() {
        assert_eq!(sessions_folder_from(None, None), None);
        assert_eq!(sessions_folder_from(None, Some(OsString::from("x"))), None);
    }

    #[test]
    fn the_most_recently_written_file_of_the_newest_days_wins() {
        let sessions = TempFolder::new("newest");
        sessions.session(r"2030\03\16", "rollout-a.jsonl", minutes(30));
        let long_running = sessions.session(r"2030\03\16", "rollout-b.jsonl", minutes(1));
        sessions.session(r"2030\03\17", "rollout-c.jsonl", minutes(10));
        sessions.session(r"2030\03\17", "notes.txt", Duration::ZERO);
        assert_eq!(
            session_files_newest_first(&sessions.0, DAY_FOLDERS_TO_COMPARE).first(),
            Some(&long_running)
        );
    }

    #[test]
    fn folders_compare_as_numbers_and_older_days_are_not_scanned() {
        let sessions = TempFolder::new("numeric");
        sessions.session(r"2029\12\31", "rollout-old.jsonl", Duration::ZERO);
        sessions.session(r"2030\9\29", "rollout-older.jsonl", Duration::ZERO);
        sessions.session(r"2030\9\30", "rollout-mid.jsonl", minutes(20));
        let newest_day = sessions.session(r"2030\10\01", "rollout-new.jsonl", minutes(10));
        fs::create_dir_all(sessions.0.join(r"2030\11\01")).expect("empty day");
        fs::create_dir_all(sessions.0.join("archive")).expect("unrelated folder");
        assert_eq!(
            session_files_newest_first(&sessions.0, DAY_FOLDERS_TO_COMPARE).first(),
            Some(&newest_day)
        );
    }

    #[test]
    fn a_resumed_session_of_an_older_day_is_found_when_every_day_is_read() {
        let sessions = TempFolder::new("resumed");
        sessions.session(r"2030\03\17", "rollout-c.jsonl", minutes(30));
        sessions.session(r"2030\03\16", "rollout-b.jsonl", minutes(60));
        let resumed = sessions.session(r"2029\11\02", "rollout-a.jsonl", minutes(1));
        let later_limits = LIMITS_LINE
            .replace("09:15:30", "09:40:00")
            .replace("\"used_percent\":42", "\"used_percent\":57");
        fs::write(&resumed, later_limits).expect("later limits");
        let used = |read: Result<SessionLimits, CodexError>| {
            let limits = read.expect("limits").limits.limits;
            limits.short.map(|window| window.used.value())
        };
        assert_eq!(used(read_newest_session(&sessions.0)), Some(42.0));
        assert_eq!(
            used(read_newest_session_of_any_day(&sessions.0)),
            Some(57.0)
        );
    }

    #[test]
    fn an_empty_or_missing_folder_has_no_session_file() {
        let sessions = TempFolder::new("empty");
        assert!(matches!(
            read_newest_session(&sessions.0),
            Err(CodexError::NoSessionFile)
        ));
        assert!(matches!(
            read_newest_session(&sessions.0.join("missing")),
            Err(CodexError::NoSessionFile)
        ));
    }

    #[test]
    fn only_the_tail_of_a_large_file_is_read() {
        let sessions = TempFolder::new("tail");
        let path = sessions.0.join("rollout-large.jsonl");
        let filler = format!("{}\n", "x".repeat(1023));
        let mut contents = filler.repeat(4);
        contents.push_str(LIMITS_LINE);
        contents.push('\n');
        fs::write(&path, &contents).expect("large file");

        let reaches_into_the_last_filler = u64::try_from(LIMITS_LINE.len() + 101).expect("small");
        let tail = read_tail(&path, reaches_into_the_last_filler).expect("tail");
        assert_eq!(tail, format!("{LIMITS_LINE}\n").into_bytes());
        let whole = read_tail(&path, 1 << 20).expect("whole file");
        assert_eq!(whole.len(), contents.len());
    }

    #[test]
    fn the_newest_session_is_parsed() {
        let sessions = TempFolder::new("parse");
        sessions.session(r"2030\03\17", "rollout-a.jsonl", Duration::ZERO);
        let parsed = read_newest_session(&sessions.0).expect("limits");
        assert_eq!(
            parsed.limits.limits.short.map(|w| w.used.value()),
            Some(42.0)
        );
    }

    #[test]
    fn the_latest_limits_win_over_the_latest_written_file() {
        let sessions = TempFolder::new("latest-limits");
        let older_write = sessions.session(r"2030\03\17", "rollout-a.jsonl", minutes(5));
        let later_limits = LIMITS_LINE
            .replace("09:15:30", "09:40:00")
            .replace("\"used_percent\":42", "\"used_percent\":57");
        fs::write(&older_write, later_limits).expect("later limits");
        File::options()
            .write(true)
            .open(&older_write)
            .and_then(|file| {
                let modified = SystemTime::now() - minutes(5);
                file.set_times(FileTimes::new().set_modified(modified))
            })
            .expect("set modified time");
        sessions.session(r"2030\03\17", "rollout-b.jsonl", minutes(1));
        let without_limits = sessions.session(r"2030\03\17", "rollout-c.jsonl", Duration::ZERO);
        fs::write(&without_limits, "{}\n").expect("session without limits");
        let read = read_newest_session(&sessions.0).expect("limits");
        assert_eq!(
            read.limits.limits.short.map(|window| window.used.value()),
            Some(57.0)
        );
    }

    #[test]
    fn a_missing_file_is_a_read_error() {
        let sessions = TempFolder::new("missing-file");
        assert!(matches!(
            read_session_file(&sessions.0.join("gone.jsonl")),
            Err(CodexError::SessionRead(_))
        ));
    }

    #[test]
    #[ignore = "needs local Codex session files"]
    fn finds_limits_in_the_newest_real_session_file() {
        let sessions = sessions_folder().expect("a Codex home folder");
        let outcome = read_newest_session(&sessions);
        println!(
            "newest session file has limits: {} (short window present: {}, weekly window present: {})",
            outcome.is_ok(),
            outcome
                .as_ref()
                .is_ok_and(|read| read.limits.limits.short.is_some()),
            outcome
                .as_ref()
                .is_ok_and(|read| read.limits.limits.weekly.is_some())
        );
        if let Err(error) = &outcome {
            println!("reason: {error}");
        }
    }
}
