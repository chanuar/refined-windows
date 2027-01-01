use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use refined_windows_sources::claude::{Caller, HookCall};
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;

use crate::ancestors;
use crate::claude_pipe::{LONGEST_MESSAGE, pipe_name};
use crate::open_windows::window_process;

pub(crate) const COMMAND: &str = "claude-hook";

const LONGEST_INPUT: u64 = 32 * 1024 * 1024;
const LONGEST_ANSWER: u64 = 64 * 1024;
const CONNECT_ATTEMPTS: u32 = 10;
const CONNECT_RETRY: Duration = Duration::from_millis(20);

/// Whatever goes wrong here ends without an answer, and then Claude Code asks the user as always.
pub(crate) fn run() -> ExitCode {
    let _nothing_to_say = tell(now_in_milliseconds());
    ExitCode::SUCCESS
}

pub(crate) fn now_in_milliseconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or_default(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

fn tell(at_milliseconds: u64) -> Option<()> {
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(LONGEST_INPUT)
        .read_to_end(&mut input)
        .ok()?;
    let caller = Caller {
        entrypoint: std::env::var("CLAUDE_CODE_ENTRYPOINT").ok(),
        app_session: std::env::var("CLAUDE_CODE_HOST_SESSION_ID").ok(),
        process: None,
        at_milliseconds,
    };
    let mut call = HookCall::read(&input, caller)?;
    let mut bar = connect(&pipe_name())?;
    call.comes_from(ancestors::claude_above(std::process::id()));
    let message = call.message()?;
    if message.len() > LONGEST_MESSAGE {
        return None;
    }
    bar.write_all(&message).ok()?;
    if !call.waits_for_an_answer() {
        return Some(());
    }
    let mut answer = Vec::new();
    bar.take(LONGEST_ANSWER).read_to_end(&mut answer).ok()?;
    let output = call.output_for(&answer)?;
    let mut stdout = io::stdout().lock();
    stdout.write_all(&output).ok()?;
    stdout.flush().ok()
}

fn connect(name: &str) -> Option<File> {
    for _ in 0..CONNECT_ATTEMPTS {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            Ok(pipe) => return is_our_bar(&pipe).then_some(pipe),
            Err(error) if is_busy(&error) => thread::sleep(CONNECT_RETRY),
            Err(_) => return None,
        }
    }
    None
}

fn is_busy(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok())
        == Some(ERROR_PIPE_BUSY.0)
}

/// Another program could open the pipe before the bar and answer for the user.
fn is_our_bar(pipe: &File) -> bool {
    let mut server = 0;
    // SAFETY: the pipe is open and `server` is a valid out pointer.
    let asked =
        unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &raw mut server) };
    let ours = window_process(std::process::id()).executable;
    asked.is_ok() && ours.is_some() && window_process(server).executable == ours
}
