use std::thread;

use refined_windows_core::start::PowerCommand;
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID, NO_ERROR};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_HYBRID_SHUTDOWN, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS, ExitWindowsEx,
    LockWorkStation, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{Error, Result};

use crate::error_log::ErrorLog;
use crate::language::Locale;
use crate::toast::{self, Popup};

/// Sleeping only returns when the computer wakes up, so it cannot run on the caller's thread.
pub(crate) fn run(command: PowerCommand, locale: Locale) {
    let _started = thread::Builder::new()
        .name("power".to_owned())
        .spawn(move || {
            if let Err(error) = run_now(command) {
                if let Ok(log) = ErrorLog::of_this_user() {
                    log.write("Power", format!("{command:?} was refused: {error}"));
                }
                let _shown =
                    toast::show_message(refusal(command, locale), &error.message(), Popup::Shown);
            }
        });
}

fn refusal(command: PowerCommand, locale: Locale) -> &'static str {
    match command {
        PowerCommand::Lock => locale.pick("No se ha podido bloquear", "The PC could not be locked"),
        PowerCommand::SignOut => locale.pick("No se ha podido cerrar sesión", "Could not sign out"),
        PowerCommand::Sleep => locale.pick("No se ha podido suspender", "The PC could not sleep"),
        PowerCommand::Restart => {
            locale.pick("No se ha podido reiniciar", "The PC could not restart")
        }
        PowerCommand::ShutDown => {
            locale.pick("No se ha podido apagar", "The PC could not shut down")
        }
    }
}

fn run_now(command: PowerCommand) -> Result<()> {
    match command {
        // SAFETY: this has no arguments; Windows does the work on its own.
        PowerCommand::Lock => unsafe { LockWorkStation() },
        PowerCommand::SignOut => leave_windows(EWX_LOGOFF),
        PowerCommand::Sleep => {
            allow_shutdown()?;
            // SAFETY: this only takes plain values.
            let slept = unsafe { SetSuspendState(0, 0, 0) };
            if slept != 0 {
                Ok(())
            } else {
                Err(Error::from_thread())
            }
        }
        PowerCommand::Restart => {
            allow_shutdown()?;
            leave_windows(EWX_REBOOT)
        }
        PowerCommand::ShutDown => {
            allow_shutdown()?;
            leave_windows(EWX_POWEROFF | EWX_HYBRID_SHUTDOWN)
        }
    }
}

/// Without the flags that force it, Windows asks before losing work that is not saved.
fn leave_windows(how: EXIT_WINDOWS_FLAGS) -> Result<()> {
    // SAFETY: this only takes plain values.
    unsafe { ExitWindowsEx(how, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED) }
}

/// Every user has this right, but it starts turned off in each process.
fn allow_shutdown() -> Result<()> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of this process is always valid.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `token` is a valid out pointer and is closed below.
    unsafe {
        OpenProcessToken(
            process,
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &raw mut token,
        )
    }?;
    let allowed = turn_on_shutdown_right(token);
    // SAFETY: `token` was opened above and is not used afterwards.
    let _closed = unsafe { CloseHandle(token) };
    allowed
}

fn turn_on_shutdown_right(token: HANDLE) -> Result<()> {
    let mut right = LUID::default();
    // SAFETY: the name is static and `right` is a valid out pointer.
    unsafe { LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &raw mut right) }?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: right,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: `wanted` holds the one right it announces and nothing is asked back.
    unsafe { AdjustTokenPrivileges(token, false, Some(&raw const wanted), 0, None, None) }?;
    // SAFETY: this only reads the last error, which tells whether the right was given.
    if unsafe { GetLastError() } == NO_ERROR {
        Ok(())
    } else {
        Err(Error::from_thread())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_user_may_turn_the_computer_off() {
        assert!(allow_shutdown().is_ok());
    }
}
