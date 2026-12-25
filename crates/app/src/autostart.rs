use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("Refined Windows");

pub(crate) fn apply(start_with_windows: bool) -> io::Result<()> {
    if start_with_windows {
        register(&std::env::current_exe()?)
    } else {
        unregister()
    }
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
    fn command_is_the_quoted_path_ending_in_nul() {
        let command = quoted_command(Path::new(r"C:\Program Files\Refined Windows\app.exe"));
        let text = String::from_utf16(&command).expect("valid UTF-16");
        assert_eq!(text, "\"C:\\Program Files\\Refined Windows\\app.exe\"\0");
    }
}
