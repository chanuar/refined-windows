use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub(crate) fn shut_down(child: &mut Child, grace: Duration) {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(EXIT_POLL_INTERVAL);
    }
    child.kill().ok();
    child.wait().ok();
}
