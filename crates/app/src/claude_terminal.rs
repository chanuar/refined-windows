use std::process::ExitCode;
use std::time::Duration;

use refined_windows_core::dock::WindowId;
use windows::Win32::System::Console::{
    AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleWindow,
    SetConsoleCtrlHandler,
};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor, IsWindowVisible};
use windows::core::Result;

use crate::ancestors::ancestors_of;
use crate::kernel;
use crate::open_windows::{self, KnownPrograms};
use crate::own_process;
use crate::terminal;

/// Both work inside the console of the session, and a process can only have one.
pub(crate) const WINDOW_COMMAND: &str = "claude-window";
pub(crate) const CLOSE_COMMAND: &str = "claude-close";

const PRESSES: u32 = 3;
const BETWEEN_PRESSES: Duration = Duration::from_millis(800);

pub(crate) fn print_window(process: &str) -> ExitCode {
    let window = process
        .parse()
        .ok()
        .and_then(|process| join_console_of(process).ok())
        .and_then(|()| window_of_console());
    match window {
        Some(window) if terminal::print(&window.0.to_string()).is_ok() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Presses `Ctrl+C` as the user would, so Claude Code saves the conversation and ends by itself.
pub(crate) fn close(process: &str) -> ExitCode {
    let Ok(process) = process.parse() else {
        return ExitCode::FAILURE;
    };
    if is_closed_by_pressing(process).unwrap_or(false) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn is_closed_by_pressing(process: u32) -> Result<bool> {
    let session = kernel::process(process)?;
    join_console_of(process)?;
    // SAFETY: without a routine, the call only makes this process ignore Ctrl+C.
    unsafe { SetConsoleCtrlHandler(None, true) }?;
    for _ in 0..PRESSES {
        // SAFETY: the call takes no pointers. Group zero is the console this process joined.
        unsafe { GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) }?;
        if kernel::ends_within(&session, BETWEEN_PRESSES) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn join_console_of(process: u32) -> Result<()> {
    // SAFETY: the call takes no pointers, and fails when there is no console to leave.
    let _had_none = unsafe { FreeConsole() };
    // SAFETY: the call takes no pointers.
    unsafe { AttachConsole(process) }
}

/// Windows Terminal owns the hidden window that each of its consoles has.
fn window_of_console() -> Option<WindowId> {
    // SAFETY: the call takes no arguments.
    let console = unsafe { GetConsoleWindow() };
    // SAFETY: the call only reads from the handle, and a null one gives a null one.
    let window = unsafe { GetAncestor(console, GA_ROOTOWNER) };
    // SAFETY: as above.
    let is_seen = unsafe { IsWindowVisible(window) }.as_bool();
    is_seen.then(|| open_windows::id_of(window))
}

/// The window where the session is, or the one of the program that holds it.
pub(crate) fn bring_to_front(process: u32) {
    let id = process.to_string();
    let window = own_process::answer([WINDOW_COMMAND, &id])
        .and_then(|window| window.trim().parse().ok())
        .map(WindowId)
        .or_else(|| window_of_ancestors(process));
    if let Some(window) = window {
        open_windows::activate(window);
    }
}

fn window_of_ancestors(process: u32) -> Option<WindowId> {
    let open = open_windows::open_windows(&mut KnownPrograms::default());
    ancestors_of(process).into_iter().find_map(|ancestor| {
        open.iter()
            .map(|open| open.dock.id)
            .find(|id| open_windows::process_of(open_windows::window_of(*id)) == ancestor)
    })
}
