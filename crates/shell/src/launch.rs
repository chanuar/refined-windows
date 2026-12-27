use std::path::Path;
use std::thread;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

const THREAD_NAME: &str = "launch";

/// Each launch has its own thread: a dead network path can take a minute, and the next app must
/// not wait for it. Windows grants the foreground to the process that got the last click, not to
/// one of its threads, so what is launched may still come to the front.
pub fn launch(target: impl FnOnce() -> Option<String> + Send + 'static) {
    let _started = thread::Builder::new()
        .name(THREAD_NAME.to_owned())
        .spawn(move || {
            // SAFETY: COM is initialized once for this thread and uninitialized below, after
            // every COM object used here has been dropped.
            let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            if let Some(target) = target() {
                open(&target);
            }
            if initialized {
                // SAFETY: pairs with the successful CoInitializeEx above on this thread.
                unsafe { CoUninitialize() };
            }
        });
}

pub(crate) fn launch_in_browser(url: &str) {
    if url.starts_with("https://") {
        let url = url.to_owned();
        launch(move || Some(url));
    }
}

fn open(target: &str) {
    let Ok(size) = u32::try_from(size_of::<SHELLEXECUTEINFOW>()) else {
        return;
    };
    let file = HSTRING::from(target);
    let folder = home_folder(target).map(HSTRING::from);
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: folder
            .as_ref()
            .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: `request` has its size set and every string in it outlives the call, which ends
    // only when the launch is done.
    let _launched = unsafe { ShellExecuteExW(&raw mut request) };
}

/// Programs may look for their files in the folder they start in. A shortcut names its own.
fn home_folder(target: &str) -> Option<&Path> {
    let path = Path::new(target);
    let is_program = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    path.parent().filter(|_| is_program && path.is_absolute())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn only_a_program_starts_in_its_own_folder() {
        let folder = Path::new(r"C:\Apps\Editor");
        assert_eq!(home_folder(r"C:\Apps\Editor\editor.EXE"), Some(folder));
        for target in [
            r"C:\Pins\Editor.lnk",
            r"shell:AppsFolder\Example.App!Main",
            "ms-settings:sound",
            "editor.exe",
            "https://example.com/tool.exe",
        ] {
            assert_eq!(home_folder(target), None, "{target}");
        }
    }

    #[test]
    fn a_slow_target_never_holds_the_caller_nor_the_next_launch() {
        let (release, blocked) = mpsc::channel::<()>();
        let (done, finished) = mpsc::channel();
        launch(move || {
            let _released = blocked.recv();
            None
        });
        launch(move || {
            done.send(()).ok();
            None
        });
        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("the second launch ran");
        drop(release);
    }
}
