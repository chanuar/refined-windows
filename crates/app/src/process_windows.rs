use std::collections::HashMap;
use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW, HWND_MESSAGE};

use crate::open_windows::{WindowProcess, collect, process_of, window_process};

const MAX_MESSAGE_WINDOWS: usize = 10_000;

#[derive(Default)]
pub(crate) struct ProcessWindows {
    processes: HashMap<u32, WindowProcess>,
    windows: Vec<(HWND, u32)>,
}

impl ProcessWindows {
    pub(crate) fn refresh(&mut self) {
        self.windows = top_level_windows()
            .into_iter()
            .chain(message_windows())
            .map(|window| (window, process_of(window)))
            .collect();
        let windows = &self.windows;
        self.processes
            .retain(|known, _| windows.iter().any(|(_, process)| process == known));
        for &(_, process) in windows {
            self.processes
                .entry(process)
                .or_insert_with(|| window_process(process));
        }
    }

    /// Oldest numbers first, so the order does not follow the windows as they come to the front.
    pub(crate) fn running(&self, executable: &Path) -> Vec<u32> {
        let mut found: Vec<u32> = self
            .processes
            .iter()
            .filter(|(_, process)| runs(process, executable))
            .map(|(&id, _)| id)
            .collect();
        found.sort_unstable();
        found
    }

    pub(crate) fn of(&self, process: u32) -> impl Iterator<Item = HWND> {
        self.windows
            .iter()
            .filter(move |&&(_, owner)| owner == process)
            .map(|&(window, _)| window)
    }

    pub(crate) fn package_app(&self, executable: &Path) -> Option<&str> {
        self.processes
            .values()
            .find(|process| runs(process, executable) && process.package_app.is_some())?
            .package_app
            .as_deref()
    }
}

fn runs(process: &WindowProcess, executable: &Path) -> bool {
    process
        .executable
        .as_deref()
        .is_some_and(|running| running.as_os_str().eq_ignore_ascii_case(executable))
}

fn top_level_windows() -> Vec<HWND> {
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only runs during this call and receives a pointer to `windows`, which
    // outlives it.
    let _listed = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut windows) as isize)) };
    windows
}

fn message_windows() -> impl Iterator<Item = HWND> {
    std::iter::successors(next_message_window(None), |&previous| {
        next_message_window(Some(previous))
    })
    .take(MAX_MESSAGE_WINDOWS)
}

fn next_message_window(previous: Option<HWND>) -> Option<HWND> {
    // SAFETY: a window closed since the last call makes this one fail, which ends the listing.
    unsafe { FindWindowExW(Some(HWND_MESSAGE), previous, None, None) }.ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn windows_are_found_by_the_program_that_owns_them() {
        let window = |id: usize| HWND(std::ptr::without_provenance_mut(id));
        let process = |path: &str, app: Option<&str>| WindowProcess {
            executable: Some(PathBuf::from(path)),
            package_app: app.map(str::to_owned),
        };
        let processes = ProcessWindows {
            processes: HashMap::from([
                (
                    10,
                    process(r"C:\Apps\Chat.exe", Some("Example.Chat_abc!App")),
                ),
                (20, process(r"C:\Apps\Mail.exe", None)),
                (30, WindowProcess::default()),
                (5, process(r"C:\Apps\Chat.exe", None)),
            ]),
            windows: vec![
                (window(1), 10),
                (window(2), 20),
                (window(3), 30),
                (window(4), 10),
                (window(5), 5),
            ],
        };
        assert_eq!(processes.running(Path::new(r"c:\apps\CHAT.EXE")), [5, 10]);
        assert_eq!(processes.running(Path::new(r"C:\Apps\Other.exe")).len(), 0);
        let found: Vec<HWND> = processes.of(10).collect();
        assert_eq!(found, [window(1), window(4)]);
        assert_eq!(
            processes.package_app(Path::new(r"C:\Apps\chat.exe")),
            Some("Example.Chat_abc!App")
        );
        assert_eq!(processes.package_app(Path::new(r"C:\Apps\Mail.exe")), None);
    }
}
