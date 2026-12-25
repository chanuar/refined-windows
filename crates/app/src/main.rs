#![windows_subsystem = "windows"]

mod autostart;
mod paths;
mod settings;
mod single_instance;
mod statusline;

use std::error::Error;
use std::process::ExitCode;

use refined_windows_shell::{PillRequest, Shell};

use crate::settings::Settings;
use crate::single_instance::SingleInstance;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => run(),
        Some("quit") => quit(),
        Some("statusline") => statusline::run(),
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
    Shell::create(pills())?.run()?;
    Ok(())
}

fn pills() -> Vec<PillRequest> {
    vec![
        PillRequest {
            width: 64,
            priority: 3,
        },
        PillRequest {
            width: 150,
            priority: 4,
        },
        PillRequest {
            width: 210,
            priority: 2,
        },
        PillRequest {
            width: 200,
            priority: 1,
        },
    ]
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
