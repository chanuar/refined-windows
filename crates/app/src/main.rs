#![windows_subsystem = "windows"]

mod app_icons;
mod autostart;
mod cache;
mod claude_setup;
mod claude_usage;
mod data_thread;
mod dock_loader;
mod dock_scenes;
mod format;
mod github_panel;
mod kernel;
mod local_time;
mod media;
mod media_scenes;
mod open_windows;
mod package_logo;
mod panel_scenes;
mod paths;
mod pill_scenes;
mod pinned_apps;
mod settings;
mod settings_panel;
mod settings_store;
mod single_instance;
mod status_area;
mod status_scenes;
mod statusline;
mod system_flyouts;
mod system_monitor;
mod system_scenes;
mod taskbar_dock;
mod taskbar_guard;
mod theme;
mod toast;
mod usage_alerts;
mod view;

use std::error::Error;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock, mpsc};

use refined_windows_shell::{Material, Notifier, Shell};

use refined_windows_core::time::SystemClock;

use crate::data_thread::{DataThread, Demand};
use crate::dock_loader::DockLoader;
use crate::media::MediaWatcher;
use crate::settings::Settings;
use crate::settings_store::SettingsStore;
use crate::single_instance::SingleInstance;
use crate::taskbar_guard::TaskbarGuard;
use crate::view::{AppPresenter, PILL_PRIORITIES};

const SOLID_PILLS_VARIABLE: &str = "REFINED_WINDOWS_SOLID_PILLS";
const TIMINGS_VARIABLE: &str = "REFINED_WINDOWS_TIMINGS";
const TIMINGS_FILE: &str = "timings.log";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    match (arguments.next().as_deref(), arguments.next().as_deref()) {
        (None, _) => run(),
        (Some("quit"), None) => quit(),
        (Some("statusline"), None) => statusline::run(),
        (Some("statusline"), Some("install")) => claude_setup::install_command(),
        (Some("statusline"), Some("uninstall")) => claude_setup::uninstall_command(),
        (Some("restore-taskbar"), None) => taskbar_guard::restore(),
        (Some(taskbar_guard::COMMAND), Some(parent)) => taskbar_guard::run(parent),
        _ => ExitCode::from(2),
    }
}

fn run() -> ExitCode {
    let Ok(acquired) = SingleInstance::acquire() else {
        return ExitCode::FAILURE;
    };
    let Some(_instance) = acquired else {
        return ExitCode::SUCCESS;
    };
    exit_code(start().is_ok())
}

fn start() -> Result<(), Box<dyn Error>> {
    let folder = paths::data_folder()?;
    let settings_path = folder.join(Settings::FILE_NAME);
    let settings = Settings::load_or_create(&settings_path)?;
    autostart::apply(settings.start_with_windows)?;
    let mut guard = TaskbarGuard::for_this_process();
    if settings.own_taskbar {
        guard.start();
    }
    if !(settings.own_taskbar && guard.wait_until_ready(taskbar_guard::STARTUP_WAIT)) {
        refined_windows_shell::restore_windows_taskbar();
    }
    let store = SettingsStore::start(settings_path)?;
    let saver = store.sender().ok_or("the settings store has no sender")?;
    let hotkey = settings.hotkey();
    let alerts_path = folder.join(usage_alerts::FILE_NAME);
    let timings_path = std::env::var_os(TIMINGS_VARIABLE).map(|_| folder.join(TIMINGS_FILE));
    let wake_on_media: Arc<OnceLock<Notifier>> = Arc::default();
    let media = MediaWatcher::start({
        let wake = Arc::clone(&wake_on_media);
        move || {
            if let Some(notifier) = wake.get() {
                notifier.notify();
            }
        }
    })
    .ok();
    let dock_loader = DockLoader::start({
        let wake = Arc::clone(&wake_on_media);
        move || {
            if let Some(notifier) = wake.get() {
                notifier.dock_changed();
            }
        }
    });
    let (updates, inbox) = mpsc::channel();
    let demand = Arc::new(Demand::new()?);
    let shell = Shell::create(
        PILL_PRIORITIES.to_vec(),
        material(),
        Box::new(
            AppPresenter::new(inbox, SystemClock, settings, saver)
                .with_media(media)
                .with_dock_loader(dock_loader)
                .with_alerts(usage_alerts::load(&alerts_path), alerts_path)
                .with_timings(timings_path)
                .with_demand(Arc::clone(&demand))
                .with_guard(guard),
        ),
    )?;
    let _set = wake_on_media.set(shell.notifier());
    shell.notifier().dock_changed();
    shell.notifier().notify();
    let _hotkey_registered = shell.use_hotkey(hotkey);
    let data = DataThread::spawn(folder, shell.notifier(), updates, demand)?;
    let result = shell.run();
    data.stop();
    drop(shell);
    drop(store);
    result?;
    Ok(())
}

fn material() -> Material {
    if std::env::var_os(SOLID_PILLS_VARIABLE).is_some() {
        Material::AlwaysSolid
    } else {
        Material::FollowSystem
    }
}

fn quit() -> ExitCode {
    exit_code(refined_windows_shell::ask_running_instance_to_quit())
}

fn exit_code(succeeded: bool) -> ExitCode {
    if succeeded {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
