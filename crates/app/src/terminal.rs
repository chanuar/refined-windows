use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, WriteConsoleW};

pub(crate) fn print(text: &str) -> io::Result<()> {
    let mut output = io::stdout().lock();
    if leads_somewhere(&output) {
        writeln!(output, "{text}")
    } else {
        print_in_the_parent_console(text)
    }
}

pub(crate) fn print_error(text: &str) -> io::Result<()> {
    let mut output = io::stderr().lock();
    if leads_somewhere(&output) {
        writeln!(output, "{text}")
    } else {
        print_in_the_parent_console(text)
    }
}

fn leads_somewhere(output: &impl AsRawHandle) -> bool {
    let handle = HANDLE(output.as_raw_handle());
    // SAFETY: the call only reads the handle and reports an unknown type for one that is not open.
    !handle.is_invalid() && unsafe { GetFileType(handle) } != FILE_TYPE_UNKNOWN
}

fn print_in_the_parent_console(text: &str) -> io::Result<()> {
    // SAFETY: the call takes no pointers; it fails when the parent has no console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }?;
    let console = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONOUT$")?;
    let line: Vec<u16> = format!("\r\n{text}\r\n").encode_utf16().collect();
    // SAFETY: `console` is an open console screen buffer and `line` outlives the call.
    unsafe { WriteConsoleW(HANDLE(console.as_raw_handle()), &line, None, None) }?;
    Ok(())
}
