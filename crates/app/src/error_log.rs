use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;

use refined_windows_core::time::{Clock, SystemClock};

use crate::local_time::to_local;
use crate::paths;

const FILE_NAME: &str = "errors.log";
const OLDER_FILE_NAME: &str = "errors.old.log";
const LARGEST_FILE: u64 = 64 * 1024;
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// People attach this file to public reports. It only takes kinds of errors and codes, never what
/// a service answered or what the user has open.
#[derive(Debug, Clone)]
pub(crate) struct ErrorLog {
    folder: PathBuf,
}

impl ErrorLog {
    pub(crate) fn in_folder(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
        }
    }

    pub(crate) fn of_this_user() -> io::Result<Self> {
        paths::data_folder().map(|folder| Self { folder })
    }

    pub(crate) fn write(&self, part: &str, error: impl Display) {
        let _written = self.append(&line(part, &error.to_string()));
    }

    /// For the thread that draws, which never waits for the disk.
    pub(crate) fn write_aside(&self, part: &'static str, error: impl Display) {
        let log = self.clone();
        let error = error.to_string();
        let _started = thread::Builder::new()
            .name("error-log".to_owned())
            .spawn(move || log.write(part, error));
    }

    fn append(&self, line: &str) -> io::Result<()> {
        let path = self.folder.join(FILE_NAME);
        if fs::metadata(&path).is_ok_and(|file| file.len() > LARGEST_FILE) {
            fs::rename(&path, self.folder.join(OLDER_FILE_NAME))?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?
            .write_all(line.as_bytes())
    }
}

/// The text of a panic may quote what the app was drawing, so only its place is written.
pub(crate) fn log_panics() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let (Ok(log), Some(place)) = (ErrorLog::of_this_user(), panic.location()) {
            log.write(
                "Crash",
                format!("{}:{}", within_the_project(place.file()), place.line()),
            );
        }
        report(panic);
    }));
}

/// The path of a dependency starts with the folder of whoever built the app.
fn within_the_project(file: &str) -> String {
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let start = parts
        .iter()
        .rposition(|part| *part == "src")
        .map_or(0, |source| source.saturating_sub(1));
    parts[start..].join("/")
}

fn line(part: &str, error: &str) -> String {
    let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
    let when = to_local(SystemClock.now()).map_or_default(|now| {
        format!(
            "{}-{:02}-{:02} {:02}:{:02}",
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute()
        )
    });
    format!("{when}  {VERSION}  {part}: {error}\n")
}

/// Repeated failures are written once, and so is the moment when they end.
#[derive(Default)]
pub(crate) struct Incidents {
    log: Option<ErrorLog>,
    open: Vec<(&'static str, String)>,
}

impl Incidents {
    pub(crate) const fn new(log: ErrorLog) -> Self {
        Self {
            log: Some(log),
            open: Vec::new(),
        }
    }

    pub(crate) fn failed(&mut self, part: &'static str, error: impl Display) {
        let error = error.to_string();
        if self.open.iter().any(|open| *open == (part, error.clone())) {
            return;
        }
        self.write(part, &error);
        self.open.retain(|(known, _)| *known != part);
        self.open.push((part, error));
    }

    pub(crate) fn worked(&mut self, part: &'static str) {
        let open = self.open.len();
        self.open.retain(|(known, _)| *known != part);
        if self.open.len() < open {
            self.write(part, "works again");
        }
    }

    pub(crate) fn write(&self, part: &str, error: impl Display) {
        if let Some(log) = &self.log {
            log.write(part, error);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn logged(folder: &Path) -> Vec<String> {
        let text = fs::read_to_string(folder.join(FILE_NAME)).unwrap_or_default();
        text.lines()
            .map(|line| line.splitn(3, "  ").last().unwrap_or_default().to_owned())
            .collect()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("refined-windows-log-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).expect("temp folder");
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _removed = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_line_says_when_which_version_and_what() {
        let line = line("GitHub", "HTTP status\r\n502");
        let parts: Vec<&str> = line.split("  ").collect();
        assert_eq!(parts[0].len(), "2026-12-28 19:03".len());
        assert_eq!(parts[1..], [VERSION, "GitHub: HTTP status 502\n"]);
    }

    #[test]
    fn a_failure_that_repeats_is_written_once() {
        let folder = Folder::new("repeats");
        let mut incidents = Incidents::new(ErrorLog::in_folder(&folder.0));
        incidents.worked("GitHub");
        incidents.failed("GitHub", "offline");
        incidents.failed("GitHub", "offline");
        incidents.failed("GitLab", "refused");
        incidents.failed("GitHub", "HTTP status 502");
        incidents.worked("GitHub");
        incidents.worked("GitHub");
        incidents.failed("GitHub", "offline");
        assert_eq!(
            logged(&folder.0),
            [
                "GitHub: offline",
                "GitLab: refused",
                "GitHub: HTTP status 502",
                "GitHub: works again",
                "GitHub: offline"
            ]
        );
    }

    #[test]
    fn a_large_log_makes_room_and_keeps_the_one_before() {
        let folder = Folder::new("large");
        let log = ErrorLog::in_folder(&folder.0);
        let large = vec![b'x'; 64 * 1024 + 1];
        fs::write(folder.0.join(FILE_NAME), &large).expect("seeded");
        fs::write(folder.0.join(OLDER_FILE_NAME), "older").expect("seeded");
        log.write("Cache", "disk full");
        assert_eq!(logged(&folder.0), ["Cache: disk full"]);
        assert_eq!(
            fs::read(folder.0.join(OLDER_FILE_NAME)).expect("kept"),
            large
        );
    }

    #[test]
    fn the_place_of_a_crash_names_no_folder_of_the_user() {
        assert_eq!(
            within_the_project(r"C:\Users\ana\.cargo\registry\src\index-1\toml-1.2.3\src\de.rs"),
            "toml-1.2.3/src/de.rs"
        );
        assert_eq!(
            within_the_project(r"crates\app\src\view.rs"),
            "app/src/view.rs"
        );
    }
}
