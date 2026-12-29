use std::cell::Cell;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::control::WM_FRAME;

const THREAD_NAME: &str = "frames";
const WITHOUT_COMPOSITION: Duration = Duration::from_millis(15);

/// Tells the window when the screen has drawn a frame, once for each request.
pub(crate) struct Frames {
    requests: Sender<()>,
    waiting: Cell<bool>,
}

impl Frames {
    pub(crate) fn for_window(window: HWND) -> Self {
        let (requests, incoming) = channel();
        let window = window.0 as usize;
        let _started = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                while incoming.recv().is_ok() {
                    wait_for_frame();
                    let window = HWND(window as *mut _);
                    // SAFETY: the message carries no pointers; a closed window makes it fail.
                    let _posted =
                        unsafe { PostMessageW(Some(window), WM_FRAME, WPARAM(0), LPARAM(0)) };
                }
            });
        Self {
            requests,
            waiting: Cell::new(false),
        }
    }

    pub(crate) fn request(&self) {
        if !self.waiting.replace(true) {
            let _sent = self.requests.send(());
        }
    }

    pub(crate) fn arrived(&self) {
        self.waiting.set(false);
    }
}

fn wait_for_frame() {
    // SAFETY: DwmFlush has no preconditions.
    if unsafe { DwmFlush() }.is_err() {
        thread::sleep(WITHOUT_COMPOSITION);
    }
}
