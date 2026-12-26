use std::process::{Child, Command, ExitCode};

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

pub(crate) const COMMAND: &str = "guard";

#[derive(Default)]
pub(crate) struct TaskbarGuard {
    enabled: bool,
    child: Option<Child>,
}

impl TaskbarGuard {
    pub(crate) fn for_this_process() -> Self {
        Self {
            enabled: true,
            child: None,
        }
    }

    pub(crate) fn start(&mut self) {
        if !self.enabled || self.child.is_some() {
            return;
        }
        self.child = std::env::current_exe().ok().and_then(|exe| {
            Command::new(exe)
                .arg(COMMAND)
                .arg(std::process::id().to_string())
                .spawn()
                .ok()
        });
    }
}

pub(crate) fn run(parent: &str) -> ExitCode {
    let Ok(parent) = parent.parse::<u32>() else {
        return ExitCode::from(2);
    };
    if !wait_for_exit(parent) {
        return ExitCode::FAILURE;
    }
    restore()
}

pub(crate) fn restore() -> ExitCode {
    if refined_windows_shell::restore_windows_taskbar() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn wait_for_exit(process: u32) -> bool {
    // SAFETY: OpenProcess only reads its arguments; the handle is closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, process) }) else {
        return false;
    };
    // SAFETY: `handle` was opened above with SYNCHRONIZE access and is still open.
    let waited = unsafe { WaitForSingleObject(handle, INFINITE) };
    // SAFETY: `handle` is open and is not used after this call.
    let _closed = unsafe { CloseHandle(handle) };
    waited == WAIT_OBJECT_0
}
