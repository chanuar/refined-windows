use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetProcessTimes, PROCESS_BASIC_INFORMATION};

use crate::kernel::{self, Waitable};
use crate::open_windows::window_process;

const FARTHEST: usize = 12;
/// Claude Code is its own program, or runs in one of these.
const CLAUDE_PROGRAMS: [&str; 3] = ["claude.exe", "node.exe", "bun.exe"];

struct Process {
    id: u32,
    parent: u32,
    program: String,
}

/// The Claude Code that ran this process. Each hook asks for it, and going up from parent to parent
/// takes much less than listing all that runs.
pub(crate) fn claude_above(process: u32) -> Option<u32> {
    let mut child = Origin::of(process)?;
    for _ in 0..FARTHEST {
        let id = child.parent;
        let parent = Origin::of(id)?;
        // The id of one that ended can belong to another program by now.
        if parent.started_at > child.started_at {
            return None;
        }
        let executable = window_process(id).executable?;
        if is_claude(&executable.file_name()?.to_string_lossy()) {
            return Some(id);
        }
        child = parent;
    }
    None
}

struct Origin {
    parent: u32,
    started_at: u64,
}

impl Origin {
    fn of(process: u32) -> Option<Self> {
        let process = kernel::process_to_ask(process).ok()?;
        let mut information = PROCESS_BASIC_INFORMATION::default();
        // SAFETY: `information` is what this question writes, and its size goes with it.
        let asked = unsafe {
            NtQueryInformationProcess(
                process.raw_handle(),
                ProcessBasicInformation,
                (&raw mut information).cast(),
                u32::try_from(size_of_val(&information)).ok()?,
                std::ptr::null_mut(),
            )
        };
        asked.ok().ok()?;
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the process is open and the four times are writable.
        unsafe {
            GetProcessTimes(
                process.raw_handle(),
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        }
        .ok()?;
        Some(Self {
            parent: u32::try_from(information.InheritedFromUniqueProcessId).ok()?,
            started_at: u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime),
        })
    }
}

/// The desktop app starts Claude Code itself, and a terminal has its shell in between.
pub(crate) fn is_run_by_the_app(process: u32) -> bool {
    has_the_app_above(&running(), process)
}

fn has_the_app_above(running: &[Process], process: u32) -> bool {
    above(running, process)
        .first()
        .is_some_and(|parent| parent.program.eq_ignore_ascii_case(CLAUDE_PROGRAMS[0]))
}

/// From its parent up.
pub(crate) fn ancestors_of(process: u32) -> Vec<u32> {
    let running = running();
    let above = above(&running, process);
    above.into_iter().map(|above| above.id).collect()
}

fn is_claude(program: &str) -> bool {
    CLAUDE_PROGRAMS
        .iter()
        .any(|claude| program.eq_ignore_ascii_case(claude))
}

fn above(running: &[Process], process: u32) -> Vec<&Process> {
    let find = |id: u32| running.iter().find(|process| process.id == id);
    let mut found: Vec<&Process> = Vec::new();
    let mut next = find(process).map(|process| process.parent);
    while let Some(parent) = next.and_then(find) {
        let is_known = parent.id == process || found.iter().any(|known| known.id == parent.id);
        if is_known || found.len() == FARTHEST {
            break;
        }
        found.push(parent);
        next = Some(parent.parent);
    }
    found
}

fn running() -> Vec<Process> {
    // SAFETY: the call takes no pointers.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or_default(),
        ..PROCESSENTRY32W::default()
    };
    let mut processes = Vec::new();
    // SAFETY: the snapshot is open and `entry` has its size set.
    let mut read = unsafe { Process32FirstW(snapshot, &raw mut entry) };
    while read.is_ok() {
        let end = entry
            .szExeFile
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(entry.szExeFile.len());
        processes.push(Process {
            id: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            program: String::from_utf16_lossy(&entry.szExeFile[..end]),
        });
        // SAFETY: as above.
        read = unsafe { Process32NextW(snapshot, &raw mut entry) };
    }
    // SAFETY: the snapshot is open and is not used after this call.
    let _closed = unsafe { CloseHandle(snapshot) };
    processes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: u32, parent: u32, program: &str) -> Process {
        Process {
            id,
            parent,
            program: program.to_owned(),
        }
    }

    #[test]
    fn the_nearest_ones_go_first_and_a_circle_ends() {
        let running = [
            process(1, 3, "explorer.exe"),
            process(2, 1, "WindowsTerminal.exe"),
            process(3, 2, "pwsh.exe"),
            process(4, 3, "Claude.exe"),
            process(5, 4, "refined-windows.exe"),
        ];
        let ids = |process| -> Vec<u32> {
            above(&running, process)
                .into_iter()
                .map(|above| above.id)
                .collect()
        };
        assert_eq!(ids(5), [4, 3, 2, 1]);
        assert_eq!(ids(9), [0; 0]);
        assert!(is_claude(&above(&running, 5)[0].program));
    }

    #[test]
    fn a_terminal_inside_the_app_is_still_a_terminal() {
        let running = [
            process(1, 0, "explorer.exe"),
            process(2, 1, "Claude.exe"),
            process(3, 2, "claude.exe"),
            process(4, 2, "pwsh.exe"),
            process(5, 4, "claude.exe"),
        ];
        assert!(has_the_app_above(&running, 3));
        assert!(!has_the_app_above(&running, 5));
        assert!(!has_the_app_above(&running, 2));
    }

    #[test]
    fn this_test_runs_below_another_program() {
        assert_ne!(ancestors_of(std::process::id()), Vec::<u32>::new());
    }
}
