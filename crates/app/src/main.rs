#![windows_subsystem = "windows"]

mod autostart;
mod paths;
mod settings;
mod single_instance;

use std::error::Error;
use std::process::ExitCode;

use refined_windows_shell::MessageWindow;

use crate::settings::Settings;
use crate::single_instance::SingleInstance;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => run(),
        Some("quit") => quit(),
        Some(_) => ExitCode::from(2),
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
    MessageWindow::create()?.run()?;
    Ok(())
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
