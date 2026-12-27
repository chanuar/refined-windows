use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use refined_windows_core::dock::{AppId, WindowId};
use refined_windows_core::media::Artwork;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use crate::app_icons;
use crate::app_names;
use crate::open_windows::AppSource;
use crate::pinned_apps::{self, PinnedApp};

pub(crate) enum Request {
    ImportPins,
    Pins(Vec<String>),
    NewPin(AppSource),
    AppIcon(AppId, AppSource),
    AppName(AppId, AppSource),
    WindowIcon(WindowId),
}

pub(crate) enum Loaded {
    ImportFailed,
    ImportedPins(Vec<String>, Vec<PinnedApp>),
    Pins(Vec<PinnedApp>),
    KeptPins(Vec<(String, String)>, Vec<PinnedApp>),
    NewPin(Option<String>),
    AppIcon(AppId, Option<Artwork>),
    AppName(AppId, Option<String>),
    WindowIcon(WindowId, Option<Artwork>),
}

pub(crate) struct DockLoader {
    requests: Sender<Request>,
    loaded: Receiver<Loaded>,
}

impl DockLoader {
    pub(crate) fn start(on_loaded: impl Fn() + Send + 'static) -> Option<Self> {
        let (requests, inbox) = mpsc::channel::<Request>();
        let (outbox, loaded) = mpsc::channel();
        thread::Builder::new()
            .name("dock-loader".to_owned())
            .spawn(move || {
                // SAFETY: COM is initialized once for this thread and uninitialized below, after
                // every COM object used here has been dropped.
                let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                for request in inbox {
                    if outbox.send(load(request)).is_err() {
                        break;
                    }
                    on_loaded();
                }
                if initialized {
                    // SAFETY: pairs with the successful CoInitializeEx above on this thread.
                    unsafe { CoUninitialize() };
                }
            })
            .ok()?;
        Some(Self { requests, loaded })
    }

    pub(crate) fn request(&self, request: Request) -> bool {
        self.requests.send(request).is_ok()
    }

    pub(crate) fn take_loaded(&self) -> Vec<Loaded> {
        self.loaded.try_iter().collect()
    }
}

pub(crate) fn load(request: Request) -> Loaded {
    match request {
        Request::ImportPins => {
            let Some(launches) = pinned_apps::windows_pins() else {
                return Loaded::ImportFailed;
            };
            let launches = pinned_apps::keep_shortcuts(&launches);
            let pinned = pinned_apps::resolve_all(&launches);
            Loaded::ImportedPins(launches, pinned)
        }
        Request::Pins(launches) => {
            let kept = pinned_apps::keep_shortcuts(&launches);
            let pinned = pinned_apps::resolve_all(&kept);
            let moved: Vec<(String, String)> = launches
                .into_iter()
                .zip(kept)
                .filter(|(before, after)| before != after)
                .collect();
            if moved.is_empty() {
                Loaded::Pins(pinned)
            } else {
                Loaded::KeptPins(moved, pinned)
            }
        }
        Request::NewPin(source) => Loaded::NewPin(pinned_apps::launch_of(&source)),
        Request::AppIcon(app, source) => Loaded::AppIcon(app, app_icons::load(&source)),
        Request::AppName(app, source) => Loaded::AppName(app, app_names::load(&source)),
        Request::WindowIcon(window) => Loaded::WindowIcon(window, app_icons::load_window(window)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn pins_resolve_off_the_ui_thread() {
        let Loaded::Pins(pinned) = load(Request::Pins(vec![
            "shell:AppsFolder\\Example.App!Main".to_owned(),
            r"C:\Apps\Editor.exe".to_owned(),
        ])) else {
            panic!("pins were requested");
        };
        let launches: Vec<&str> = pinned.iter().map(|pin| pin.launch.as_str()).collect();
        assert_eq!(
            launches,
            ["shell:AppsFolder\\Example.App!Main", r"C:\Apps\Editor.exe"]
        );
    }

    #[test]
    fn a_request_comes_back_and_reports_it() {
        let (done, finished) = mpsc::channel();
        let loader = DockLoader::start(move || {
            done.send(()).ok();
        })
        .expect("loader thread");
        assert!(loader.request(Request::Pins(Vec::new())));
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("loaded in time");
        assert!(matches!(
            loader.take_loaded().as_slice(),
            [Loaded::Pins(pinned)] if pinned.is_empty()
        ));
    }
}
