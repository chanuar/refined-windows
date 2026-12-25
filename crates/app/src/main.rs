#![windows_subsystem = "windows"]

mod autostart;
mod cache;
mod claude_setup;
mod data_thread;
mod format;
mod github_panel;
mod kernel;
mod local_time;
mod panel_scenes;
mod paths;
mod pill_scenes;
mod settings;
mod single_instance;
mod statusline;
mod theme;
mod view;

use std::error::Error;
use std::process::ExitCode;
use std::sync::mpsc;

use refined_windows_shell::{Material, Shell};

use refined_windows_core::time::SystemClock;

use crate::data_thread::DataThread;
use crate::settings::Settings;
use crate::single_instance::SingleInstance;
use crate::view::{AppPresenter, PILL_PRIORITIES};

const SOLID_PILLS_VARIABLE: &str = "REFINED_WINDOWS_SOLID_PILLS";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    match (arguments.next().as_deref(), arguments.next().as_deref()) {
        (None, _) => run(),
        (Some("quit"), None) => quit(),
        (Some("statusline"), None) => statusline::run(),
        (Some("statusline"), Some("install")) => claude_setup::install_command(),
        (Some("statusline"), Some("uninstall")) => claude_setup::uninstall_command(),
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
    let settings = Settings::load_or_create(&folder.join(Settings::FILE_NAME))?;
    autostart::apply(settings.start_with_windows)?;
    let (updates, inbox) = mpsc::channel();
    let shell = Shell::create(
        PILL_PRIORITIES.to_vec(),
        material(),
        Box::new(AppPresenter::new(inbox, SystemClock)),
    )?;
    let data = DataThread::spawn(folder, shell.notifier(), updates)?;
    let result = shell.run();
    data.stop();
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
