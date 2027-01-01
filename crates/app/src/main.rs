#![windows_subsystem = "windows"]

mod account_view;
mod activity_panel;
mod ancestors;
mod app_icons;
mod app_names;
mod app_search;
mod app_updates;
mod audio;
mod autostart;
mod bluetooth_audio;
mod brightness;
mod cache;
mod calendar;
mod card_scenes;
mod claude_card;
mod claude_folders;
mod claude_hook;
mod claude_hooks;
mod claude_link;
mod claude_panel;
mod claude_pill;
mod claude_pipe;
mod claude_setup;
mod claude_task_scenes;
mod claude_tasks;
mod claude_terminal;
mod claude_usage;
mod claude_view;
mod claude_words;
mod clipboard_history;
mod clipboard_panel;
mod clipboard_preview;
mod clipboard_scenes;
mod clock_panel;
mod clock_scenes;
mod close_button;
mod connection_form;
mod connection_scenes;
mod connections;
mod data_thread;
mod default_output;
mod do_not_disturb;
mod dock_loader;
mod dock_scenes;
mod durable_file;
mod error_log;
mod failure;
mod file_search;
mod format;
mod gitlab_view;
mod icon_cache;
mod installed_apps;
mod item_menu;
mod joining_scenes;
mod kept_copy;
mod kernel;
mod language;
mod local_time;
mod mascot;
mod media;
mod media_scenes;
mod network;
mod new_devices;
mod notifications;
mod on_demand;
mod open_windows;
mod own_process;
mod package_logo;
mod panel_rows;
mod panel_scenes;
mod paths;
mod pill_scenes;
mod pinned_apps;
mod power;
mod process_tree;
mod process_windows;
mod radios;
mod recent_files;
mod scrolled_list;
mod settings;
mod settings_panel;
mod settings_store;
mod single_instance;
mod sound;
mod sound_scenes;
mod start_loader;
mod start_menu;
mod start_pins;
mod start_scenes;
mod status_scenes;
mod statusline;
mod system_flyouts;
mod system_monitor;
mod system_scenes;
mod taskbar_automation;
mod taskbar_dock;
mod taskbar_guard;
mod taskbar_reader;
mod terminal;
mod text_box;
mod theme;
mod toast;
mod tray_items;
mod tray_registry;
mod tray_scenes;
mod unfinished;
mod unread_badges;
mod usage_alerts;
mod versioned_apps;
mod view;
mod wifi;
mod wifi_events;
mod wifi_profile;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_shell::{Material, Notifier, Shell};

use refined_windows_core::hotkey::Shortcut;
use refined_windows_core::time::SystemClock;

use crate::claude_link::ClaudeLink;
use crate::clipboard_history::{Choices, ClipboardHistory};
use crate::connections::Connections;
use crate::data_thread::{DataThread, Demand};
use crate::do_not_disturb::DoNotDisturb;
use crate::dock_loader::DockLoader;
use crate::error_log::{ErrorLog, Incidents};
use crate::language::{Language, Locale};
use crate::media::MediaWatcher;
use crate::notifications::NotificationWatcher;
use crate::settings::{Loaded, Settings};
use crate::settings_store::{SaveReport, SettingsStore};
use crate::single_instance::SingleInstance;
use crate::sound::SoundMixer;
use crate::start_loader::StartLoader;
use crate::taskbar_guard::TaskbarGuard;
use crate::taskbar_reader::TaskbarReader;
use crate::unfinished::Unfinished;
use crate::usage_alerts::AlertSender;
use crate::view::{AppPresenter, PILL_PRIORITIES};

const SOLID_PILLS_VARIABLE: &str = "REFINED_WINDOWS_SOLID_PILLS";
const TIMINGS_VARIABLE: &str = "REFINED_WINDOWS_TIMINGS";
const TIMINGS_FILE: &str = "timings.log";
const CLEANUP_WAIT: Duration = Duration::from_secs(2);
const OTHER_INSTANCE_WAIT: Duration = Duration::from_secs(4);
const OTHER_INSTANCE_RETRY: Duration = Duration::from_millis(100);

fn main() -> ExitCode {
    error_log::log_panics();
    let mut arguments = std::env::args().skip(1);
    match (arguments.next().as_deref(), arguments.next().as_deref()) {
        (None, _) => run(),
        (Some("quit"), None) => quit(),
        (Some("statusline"), None) => statusline::run(),
        (Some("statusline"), Some("install")) => claude_setup::install_command(),
        (Some("statusline"), Some("uninstall")) => claude_setup::uninstall_command(),
        (Some(claude_hook::COMMAND), None) => claude_hook::run(),
        (Some(claude_terminal::WINDOW_COMMAND), Some(session)) => {
            claude_terminal::print_window(session)
        }
        (Some(claude_terminal::CLOSE_COMMAND), Some(session)) => claude_terminal::close(session),
        (Some(claude_folders::CHOOSE_COMMAND), Some(title)) => claude_folders::choose(title),
        (Some(default_output::COMMAND), Some(device)) => default_output::run(device),
        (Some(do_not_disturb::COMMAND), Some(wanted)) => do_not_disturb::run(wanted),
        (Some("restore-taskbar"), None) => taskbar_guard::restore(),
        (Some(taskbar_guard::LAUNCH_COMMAND), Some(parent)) => taskbar_guard::launch(parent),
        (Some(taskbar_guard::COMMAND), Some(parent)) => taskbar_guard::run(parent),
        _ => ExitCode::from(2),
    }
}

fn run() -> ExitCode {
    let deadline = Instant::now() + OTHER_INSTANCE_WAIT;
    loop {
        match SingleInstance::acquire() {
            Ok(Some(instance)) => return run_alone(&instance),
            Ok(None) if refined_windows_shell::ask_running_instance_for_settings() => {
                return ExitCode::SUCCESS;
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(OTHER_INSTANCE_RETRY),
            Ok(None) | Err(_) => return ExitCode::FAILURE,
        }
    }
}

fn run_alone(_instance: &SingleInstance) -> ExitCode {
    let started = start();
    if let Err(error) = &started {
        refined_windows_shell::restore_windows_taskbar();
        if let Ok(log) = ErrorLog::of_this_user() {
            log.write("Start", error);
        }
        warn_about_start(&error.to_string());
    }
    exit_code(started.is_ok())
}

fn warn_about_start(reason: &str) {
    let locale = Locale::of_settings_file();
    let body = match locale.language {
        Language::Spanish => {
            format!("La barra de Windows sigue disponible. Motivo: {reason}")
        }
        Language::English => {
            format!("The Windows taskbar is still available. Reason: {reason}")
        }
    };
    let _shown = thread::spawn(move || {
        toast::show_message(
            locale.pick(
                "Refined Windows no ha podido abrirse",
                "Refined Windows could not open",
            ),
            &body,
            toast::Popup::Shown,
        )
    })
    .join();
}

fn starts_clipboard(
    log: ErrorLog,
    wake: impl Fn() + Clone + Send + 'static,
) -> impl Fn() -> Option<ClipboardHistory> {
    let incidents = Arc::new(Mutex::new(Incidents::new(log)));
    let choices = Choices::default();
    move || ClipboardHistory::start(Arc::clone(&incidents), choices.clone(), wake.clone())
}

fn wakes(notifier: &Arc<OnceLock<Notifier>>) -> impl Fn() + Clone + Send + Sync + 'static {
    let notifier = Arc::clone(notifier);
    move || {
        if let Some(notifier) = notifier.get() {
            notifier.notify();
        }
    }
}

fn redraws_dock(notifier: &Arc<OnceLock<Notifier>>) -> impl Fn() + Clone + Send + Sync + 'static {
    let notifier = Arc::clone(notifier);
    move || {
        if let Some(notifier) = notifier.get() {
            notifier.dock_changed();
        }
    }
}

fn starts<W: Clone, T>(wake: W, start: impl Fn(W) -> Option<T>) -> impl Fn() -> Option<T> {
    move || start(wake.clone())
}

fn starts_media(
    log: ErrorLog,
    wake: impl Fn() + Clone + Send + Sync + 'static,
) -> impl Fn() -> Option<MediaWatcher> {
    move || {
        MediaWatcher::start(wake.clone())
            .inspect_err(|error| log.write_aside("Media", error.code()))
            .ok()
    }
}

fn starts_sound(
    log: ErrorLog,
    wake: impl Fn() + Clone + Send + Sync + 'static,
) -> impl Fn() -> Option<SoundMixer> {
    move || SoundMixer::start(Incidents::new(log.clone()), wake.clone())
}

fn starts_connections(
    log: ErrorLog,
    wake: impl Fn() + Clone + Send + Sync + 'static,
) -> impl Fn() -> Option<Connections> {
    move || Connections::start(Incidents::new(log.clone()), wake.clone())
}

fn starts_taskbar_reader(
    log: ErrorLog,
    wake: impl Fn() + Clone + Send + Sync + 'static,
) -> impl Fn() -> Option<TaskbarReader> {
    move || TaskbarReader::start(Incidents::new(log.clone()), wake.clone())
}

fn follows_claude(
    log: ErrorLog,
    folders: PathBuf,
    unfinished: Unfinished,
    wake: impl Fn() + Clone + Send + Sync + 'static,
) -> (impl Fn() -> Option<ClaudeLink>, impl Fn()) {
    let (log_of_hooks, taking_out) = (log.clone(), unfinished.clone());
    (
        move || {
            ClaudeLink::start(
                log.clone(),
                folders.clone(),
                unfinished.clone(),
                wake.clone(),
            )
        },
        move || {
            claude_hooks::apply_aside(
                false,
                log_of_hooks.clone(),
                Some(taking_out.clone()),
                |_| (),
            );
        },
    )
}

fn start() -> Result<(), Box<dyn Error>> {
    let folder = paths::data_folder()?;
    let log = ErrorLog::in_folder(&folder);
    let settings_path = folder.join(Settings::FILE_NAME);
    let Loaded {
        mut settings,
        broken,
    } = Settings::load_or_create(&settings_path)?;
    if broken {
        settings.start_with_windows |= autostart::is_registered();
    }
    let first_report = SaveReport {
        saved: true,
        startup_applied: broken || autostart::apply(settings.start_with_windows).is_ok(),
    };
    let wake_when_ready: Arc<OnceLock<Notifier>> = Arc::default();
    let mut guard = TaskbarGuard::for_this_process(wakes(&wake_when_ready));
    if settings.own_taskbar {
        guard.start();
    }
    if !(settings.own_taskbar && guard.wait_until_ready(taskbar_guard::STARTUP_WAIT)) {
        refined_windows_shell::restore_windows_taskbar();
    }
    let (report, reports) = mpsc::channel();
    let store = SettingsStore::start(settings_path, log.clone(), autostart::apply, {
        let wake = wakes(&wake_when_ready);
        move |outcome| {
            let _sent = report.send(outcome);
            wake();
        }
    })?;
    let saver = store.sender().ok_or("the settings store has no sender")?;
    let hotkeys = Shortcut::ALL.map(|shortcut| (shortcut, settings.hotkey(shortcut)));
    let claude_folders = folder.join(claude_folders::FILE_NAME);
    let alerts_path = folder.join(usage_alerts::FILE_NAME);
    let timings_path = std::env::var_os(TIMINGS_VARIABLE).map(|_| folder.join(TIMINGS_FILE));
    let start_media = starts_media(log.clone(), wakes(&wake_when_ready));
    let dock_loader = DockLoader::start(redraws_dock(&wake_when_ready));
    let start_notifications = starts(wakes(&wake_when_ready), NotificationWatcher::start);
    let start_do_not_disturb = starts(wakes(&wake_when_ready), DoNotDisturb::start);
    let start_taskbar_reader = starts_taskbar_reader(log.clone(), redraws_dock(&wake_when_ready));
    let start_sound = starts_sound(log.clone(), wakes(&wake_when_ready));
    let start_connections = starts_connections(log.clone(), wakes(&wake_when_ready));
    let start_loader = {
        let wake = wakes(&wake_when_ready);
        let log = log.clone();
        move || StartLoader::start(&log, wake.clone())
    };
    let (unfinished, all_finished) = Unfinished::new();
    let (start_claude, take_claude_hooks_out) = follows_claude(
        log.clone(),
        claude_folders,
        unfinished,
        wakes(&wake_when_ready),
    );
    let start_clipboard = starts_clipboard(log.clone(), wakes(&wake_when_ready));
    let (updates, inbox) = mpsc::channel();
    let demand = Arc::new(Demand::new()?);
    let shell = Shell::create(
        PILL_PRIORITIES.to_vec(),
        material(),
        Box::new(
            AppPresenter::new(inbox, SystemClock, settings, saver, Locale::of_windows())
                .with_media(start_media)
                .with_dock_loader(dock_loader)
                .with_notifications(start_notifications)
                .with_do_not_disturb(start_do_not_disturb)
                .with_taskbar_reader(start_taskbar_reader)
                .with_sound(start_sound)
                .with_connections(start_connections)
                .with_start_menu(start_loader)
                .with_claude(start_claude, take_claude_hooks_out)
                .with_clipboard(start_clipboard)
                .with_alerts(
                    usage_alerts::load(&alerts_path),
                    AlertSender::start(alerts_path, wakes(&wake_when_ready)).ok(),
                )
                .with_timings(timings_path)
                .with_demand(Arc::clone(&demand))
                .with_guard(guard)
                .with_broken_settings_file(broken)
                .with_startup_check(autostart::is_blocked_by_windows)
                .with_save_reports(first_report, reports),
        ),
    )?;
    let _set = wake_when_ready.set(shell.notifier());
    shell.notifier().dock_changed();
    shell.notifier().notify();
    for (shortcut, hotkey) in hotkeys {
        let _registered = shell.use_hotkey(shortcut, hotkey);
    }
    refined_windows_sources::end_children_with(process_tree::tree_of);
    let data = DataThread::spawn(folder, shell.notifier(), updates, demand)?;
    let result = shell.run();
    drop(shell);
    drop(store);
    data.stop();
    all_finished.wait(CLEANUP_WAIT);
    Ok(result?)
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
