use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const LONGEST_WAIT: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(15);

/// What uses an internal interface of Windows runs in a short process of its own, so a change in
/// Windows cannot reach the bar.
pub(crate) fn succeeds(arguments: [&str; 2]) -> bool {
    run(arguments, Stdio::null()).is_some()
}

/// The few bytes it prints, when it succeeds.
pub(crate) fn answer(arguments: [&str; 2]) -> Option<String> {
    let mut printed = String::new();
    run(arguments, Stdio::piped())?
        .stdout?
        .read_to_string(&mut printed)
        .ok()?;
    Some(printed)
}

/// The same for one that asks the user, who may take any time.
pub(crate) fn answer_of_the_user(arguments: [&str; 2]) -> Option<String> {
    let output = start(arguments, Stdio::piped())?.wait_with_output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())?
}

fn start(arguments: [&str; 2], output: Stdio) -> Option<Child> {
    Command::new(std::env::current_exe().ok()?)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn run(arguments: [&str; 2], output: Stdio) -> Option<Child> {
    let mut child = start(arguments, output)?;
    let deadline = Instant::now() + LONGEST_WAIT;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success().then_some(child),
            Ok(None) => thread::sleep(LOOK_EVERY),
            Err(_) => break,
        }
    }
    let _killed = child.kill();
    let _ended = child.wait();
    None
}
