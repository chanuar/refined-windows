use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::freshness::Reading;
use refined_windows_core::session_limits::newer_session_reading;
use refined_windows_core::time::{Clock, SystemClock};
use refined_windows_core::usage::{UsageLimits, UsageWindow};
use refined_windows_sources::claude;

use crate::{claude_setup, paths, process_tree};

const MAX_INPUT_BYTES: u64 = 1024 * 1024;
const MAX_PREVIOUS_OUTPUT_BYTES: u64 = 64 * 1024;
const PREVIOUS_COMMAND_TIMEOUT: Duration = Duration::from_secs(2);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Set for the previous command, which could run this same program again without an end.
const ALREADY_RUNNING: &str = "REFINED_WINDOWS_STATUSLINE";

pub(crate) fn run() -> ExitCode {
    let Some(input) = read_capped(io::stdin().lock()) else {
        return ExitCode::SUCCESS;
    };
    let limits = parse_limits(&input);
    let data_folder = paths::data_folder().ok();
    if let (Some(limits), Some(folder)) = (limits, &data_folder) {
        save(folder, limits);
    }
    let runs_itself = std::env::var_os(ALREADY_RUNNING).is_some();
    let previous = data_folder
        .filter(|_| !runs_itself)
        .and_then(|_| claude_setup::previous_command())
        .map(|command_line| previous_command_process(&command_line));
    let output = output_to_print(previous, &input, limits.as_ref(), PREVIOUS_COMMAND_TIMEOUT);
    if let Some(output) = output {
        let _ = write_output(&mut io::stdout().lock(), &output);
    }
    ExitCode::SUCCESS
}

fn parse_limits(input: &[u8]) -> Option<UsageLimits> {
    let limits = claude::parse_status_line(input).ok()?;
    (!limits.is_empty()).then_some(limits)
}

fn read_capped(input: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    u64::try_from(bytes.len())
        .is_ok_and(|length| length <= MAX_INPUT_BYTES)
        .then_some(bytes)
}

fn save(folder: &Path, limits: UsageLimits) {
    let path = folder.join(claude::RECORD_FILE_NAME);
    let offered = Reading::new(limits, SystemClock.now());
    if let Some(reading) = newer_session_reading(claude::read_record(&path).as_ref(), offered) {
        let _ = claude::write_record(&path, &reading);
    }
}

fn output_to_print(
    previous: Option<Command>,
    input: &[u8],
    limits: Option<&UsageLimits>,
    timeout: Duration,
) -> Option<Vec<u8>> {
    previous
        .and_then(|command| previous_output(command, input, timeout))
        .or_else(|| limits.map(our_line))
}

fn previous_command_process(command_line: &str) -> Command {
    if let Some(bash) = git_bash() {
        let mut command = Command::new(bash);
        command.arg("-c").arg(command_line);
        command
    } else {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", command_line]);
        command
    }
}

pub(crate) fn git_bash() -> Option<PathBuf> {
    let configured = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from);
    let search_path = std::env::var_os("PATH").unwrap_or_default();
    let beside_git = std::env::split_paths(&search_path)
        .filter(|folder| folder.is_absolute() && folder.join("git.exe").is_file())
        .flat_map(|folder| {
            [
                folder.join("../bin/bash.exe"),
                folder.join("../../bin/bash.exe"),
            ]
        });
    let default_install = std::env::var_os("ProgramFiles")
        .map(|folder| PathBuf::from(folder).join(r"Git\bin\bash.exe"));
    configured
        .into_iter()
        .chain(beside_git)
        .chain(default_install)
        .find(|path| path.is_file())
}

fn previous_output(mut command: Command, input: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .env(ALREADY_RUNNING, "1")
        .spawn()
        .ok()?;
    let tree = process_tree::closed_tree_of(&child);
    let output = collect_before_deadline(&mut child, input.to_vec(), Instant::now() + timeout);
    if output.is_none() {
        if let Some(tree) = tree {
            tree.end();
        }
        let _ = child.kill();
    }
    output
}

fn collect_before_deadline(
    child: &mut Child,
    input: Vec<u8>,
    deadline: Instant,
) -> Option<Vec<u8>> {
    let (mut stdin, stdout) = (child.stdin.take()?, child.stdout.take()?);
    thread::Builder::new()
        .spawn(move || {
            let _ = stdin.write_all(&input);
        })
        .ok()?;
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout
                .take(MAX_PREVIOUS_OUTPUT_BYTES)
                .read_to_end(&mut bytes);
            let _ = sender.send(read.map(|_| bytes));
        })
        .ok()?;
    let bytes = receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()?
        .ok()?;
    let status = exit_status_before(child, deadline)?;
    status.success().then_some(bytes)
}

fn exit_status_before(child: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(EXIT_POLL_INTERVAL);
    }
}

fn write_output(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    output.write_all(bytes)?;
    output.flush()
}

fn our_line(limits: &UsageLimits) -> Vec<u8> {
    format!("{}\n", status_text(limits)).into_bytes()
}

fn status_text(limits: &UsageLimits) -> String {
    [("5h", limits.short), ("7d", limits.weekly)]
        .into_iter()
        .filter_map(|(label, window)| window.map(|window| window_text(label, &window)))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn window_text(label: &str, window: &UsageWindow) -> String {
    format!("{label} {:.0}%", window.used.value().round())
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use refined_windows_core::time::Timestamp;
    use refined_windows_core::usage::Percent;

    use super::*;

    fn window(used: f64) -> UsageWindow {
        UsageWindow {
            used: Percent::new(used).expect("finite test value"),
            length: Duration::from_hours(5),
            resets_at: Some(Timestamp::from_unix_seconds(1_900_003_600)),
        }
    }

    #[test]
    fn both_windows_are_shown_short_first() {
        let limits = UsageLimits {
            short: Some(window(23.0)),
            weekly: Some(window(41.0)),
        };
        assert_eq!(status_text(&limits), "5h 23% · 7d 41%");
    }

    #[test]
    fn only_the_windows_present_are_shown() {
        let only_weekly = UsageLimits {
            short: None,
            weekly: Some(window(8.0)),
        };
        assert_eq!(status_text(&only_weekly), "7d 8%");
        let only_short = UsageLimits {
            short: Some(window(64.0)),
            weekly: None,
        };
        assert_eq!(status_text(&only_short), "5h 64%");
    }

    #[test]
    fn percentages_round_to_the_nearest_whole_number() {
        let limits = UsageLimits {
            short: Some(window(23.5)),
            weekly: Some(window(41.2)),
        };
        assert_eq!(status_text(&limits), "5h 24% · 7d 41%");
    }

    #[test]
    fn input_with_limits_is_read() {
        let json = br#"{"model":{"display_name":"Fixture"},"rate_limits":{"seven_day":{"used_percentage":12,"resets_at":1900500000}}}"#;
        let limits = parse_limits(&json[..]).expect("limits");
        assert_eq!(limits.short, None);
        assert_eq!(limits.weekly.map(|window| window.used.value()), Some(12.0));
    }

    #[test]
    fn input_without_limits_reads_as_none() {
        assert_eq!(
            parse_limits(&br#"{"session_id":"session-fixture"}"#[..]),
            None
        );
        assert_eq!(parse_limits(&br#"{"rate_limits":{}}"#[..]), None);
    }

    #[test]
    fn input_that_is_not_json_reads_as_none() {
        assert_eq!(parse_limits(&b"not json"[..]), None);
        assert_eq!(parse_limits(&b""[..]), None);
    }

    #[test]
    fn input_up_to_the_cap_is_accepted() {
        let input = vec![b' '; usize::try_from(MAX_INPUT_BYTES).expect("small cap")];
        assert_eq!(
            read_capped(&input[..]).map(|bytes| bytes.len()),
            Some(input.len())
        );
    }

    #[test]
    fn input_over_the_cap_is_rejected() {
        let input = vec![b' '; usize::try_from(MAX_INPUT_BYTES + 1).expect("small cap")];
        assert_eq!(read_capped(&input[..]), None);
    }

    #[test]
    fn saving_an_older_reading_keeps_the_newer_record() {
        let folder =
            std::env::temp_dir().join(format!("refined-windows-session-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        let resets_at = Some(SystemClock.now().plus(Duration::from_hours(1)));
        let limits = |used| UsageLimits {
            short: Some(UsageWindow {
                resets_at,
                ..window(used)
            }),
            weekly: None,
        };
        for used in [60.0, 20.0] {
            save(&folder, limits(used));
        }
        let kept = claude::read_record(&folder.join(claude::RECORD_FILE_NAME)).expect("record");
        assert_eq!(kept.value, limits(60.0));
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }

    #[test]
    fn our_line_ends_with_a_newline() {
        let limits = UsageLimits {
            short: Some(window(1.0)),
            weekly: None,
        };
        assert_eq!(our_line(&limits), "5h 1%\n".as_bytes());
    }

    #[test]
    fn the_output_is_written_as_is() {
        let mut output = Vec::new();
        write_output(&mut output, b"previous line\n").expect("write to memory");
        assert_eq!(output, b"previous line\n");
    }

    const INPUT: &[u8] =
        br#"{"rate_limits":{"five_hour":{"used_percentage":30,"resets_at":1900003600}}}"#;
    const TEST_TIMEOUT: Duration = Duration::from_secs(10);

    fn cmd(script: &str) -> Command {
        let mut command = Command::new("cmd.exe");
        command.raw_arg("/D /C").raw_arg(script);
        command
    }

    fn limits() -> UsageLimits {
        parse_limits(INPUT).expect("fixture limits")
    }

    #[test]
    fn the_previous_command_output_replaces_our_line() {
        let output = output_to_print(
            Some(cmd("echo previous line")),
            INPUT,
            Some(&limits()),
            TEST_TIMEOUT,
        );
        assert_eq!(output.as_deref(), Some(&b"previous line\r\n"[..]));
    }

    #[test]
    fn the_previous_command_reads_the_same_input() {
        let output = previous_output(cmd("findstr five_hour"), INPUT, TEST_TIMEOUT)
            .expect("findstr prints the matching line");
        let printed = String::from_utf8(output).expect("utf-8");
        assert_eq!(printed.trim_end(), String::from_utf8_lossy(INPUT));
    }

    #[test]
    fn a_failing_previous_command_falls_back_to_our_line() {
        let output = output_to_print(
            Some(cmd("echo broken & exit 1")),
            INPUT,
            Some(&limits()),
            TEST_TIMEOUT,
        );
        assert_eq!(output.as_deref(), Some(&b"5h 30%\n"[..]));
    }

    #[test]
    fn a_previous_command_that_cannot_start_falls_back_to_our_line() {
        let missing = Command::new("refined-windows-missing-program-fixture.exe");
        let output = output_to_print(Some(missing), INPUT, Some(&limits()), TEST_TIMEOUT);
        assert_eq!(output.as_deref(), Some(&b"5h 30%\n"[..]));
    }

    #[test]
    fn a_slow_previous_command_falls_back_to_our_line_in_time() {
        let started = Instant::now();
        let output = output_to_print(
            Some(cmd("ping -n 6 127.0.0.1 >NUL & echo late")),
            INPUT,
            Some(&limits()),
            Duration::from_millis(300),
        );
        assert_eq!(output.as_deref(), Some(&b"5h 30%\n"[..]));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn what_a_slow_bash_command_started_ends_with_it() {
        let Some(bash) = git_bash() else {
            return;
        };
        let folder =
            std::env::temp_dir().join(format!("refined-windows-bash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // A busy computer may need more time to start it, and then there is nothing to check yet.
        let started = [1, 4, 16].into_iter().find_map(|seconds| {
            let sleeps = seconds + 1;
            let script = format!("(: > started; sleep {sleeps}; : > survived) & wait");
            let mut command = Command::new(&bash);
            command.args(["-c", &script]).current_dir(&folder);
            let timeout = Duration::from_secs(seconds);
            assert_eq!(previous_output(command, b"", timeout), None);
            let started = std::fs::metadata(folder.join("started")).ok()?;
            Some(started.modified().unwrap() + Duration::from_secs(sleeps + 2))
        });
        let would_have_survived = started.expect("bash starts");
        let left = would_have_survived.duration_since(SystemTime::now());
        thread::sleep(left.unwrap_or_default());
        assert!(!folder.join("survived").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn without_limits_or_a_previous_command_nothing_is_printed() {
        assert_eq!(output_to_print(None, INPUT, None, TEST_TIMEOUT), None);
        let failing = Some(cmd("exit 1"));
        assert_eq!(output_to_print(failing, INPUT, None, TEST_TIMEOUT), None);
    }
}
