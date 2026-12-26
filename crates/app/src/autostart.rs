use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVAL_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const APPROVAL_BYTES: usize = 64;
const VALUE_NAME: PCWSTR = w!("Refined Windows");

pub(crate) fn apply(start_with_windows: bool) -> io::Result<()> {
    if start_with_windows {
        register(&std::env::current_exe()?)
    } else {
        unregister()
    }
}

pub(crate) fn is_registered() -> bool {
    read_value(RUN_KEY, RRF_RT_REG_SZ, None).is_some()
}

pub(crate) fn is_blocked_by_windows() -> bool {
    let mut approval = [0; APPROVAL_BYTES];
    read_value(APPROVAL_KEY, RRF_RT_REG_BINARY, Some(&mut approval))
        .and_then(|length| approval.get(..length))
        .is_some_and(marks_disabled)
}

fn marks_disabled(approval: &[u8]) -> bool {
    approval.first().is_some_and(|state| state % 2 == 1)
}

fn read_value(key: PCWSTR, kind: REG_ROUTINE_FLAGS, buffer: Option<&mut [u8]>) -> Option<usize> {
    let mut length = buffer
        .as_ref()
        .map_or(Some(0), |buffer| u32::try_from(buffer.len()).ok())?;
    let data = buffer.map(|buffer| buffer.as_mut_ptr().cast());
    // SAFETY: the key and value names are static strings, and `data` is either null or writable
    // for `length` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE_NAME,
            kind,
            None,
            data,
            Some(&raw mut length),
        )
    };
    (status == ERROR_SUCCESS)
        .then(|| usize::try_from(length).ok())
        .flatten()
}

fn register(executable: &Path) -> io::Result<()> {
    let command = quoted_command(executable);
    let size_in_bytes = u32::try_from(size_of_val(command.as_slice()))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "executable path too long"))?;
    // SAFETY: `command` is a NUL-terminated UTF-16 buffer that outlives the call, and
    // `size_in_bytes` is its exact size.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            size_in_bytes,
        )
    };
    status.ok().map_err(io::Error::from)
}

fn unregister() -> io::Result<()> {
    // SAFETY: the key and value names are static strings.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME) };
    if status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        status.ok().map_err(io::Error::from)
    }
}

fn quoted_command(executable: &Path) -> Vec<u16> {
    let quote = u16::from(b'"');
    std::iter::once(quote)
        .chain(executable.as_os_str().encode_wide())
        .chain([quote, 0])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_odd_first_byte_means_windows_disabled_the_entry() {
        assert!(marks_disabled(&[3, 0, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7]));
        assert!(marks_disabled(&[1, 0, 0, 0]));
        assert!(!marks_disabled(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!marks_disabled(&[6, 0, 0, 0]));
        assert!(!marks_disabled(&[]));
    }

    #[test]
    fn command_is_the_quoted_path_ending_in_nul() {
        let command = quoted_command(Path::new(r"C:\Program Files\Refined Windows\app.exe"));
        let text = String::from_utf16(&command).expect("valid UTF-16");
        assert_eq!(text, "\"C:\\Program Files\\Refined Windows\\app.exe\"\0");
    }
}
