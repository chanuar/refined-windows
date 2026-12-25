#![windows_subsystem = "windows"]

mod autostart;
mod cache;
mod data_thread;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the pills and panels that show these texts are not wired yet"
    )
)]
mod format;
mod kernel;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the pills and panels that show local times are not wired yet"
    )
)]
mod local_time;
mod paths;
mod settings;
mod single_instance;
mod statusline;
mod view;

use std::error::Error;
use std::process::ExitCode;
use std::sync::mpsc;

use refined_windows_shell::{Material, PillContent, Shell};

use refined_windows_core::time::{Clock, SystemClock};

use crate::data_thread::DataThread;
use crate::settings::Settings;
use crate::single_instance::SingleInstance;
use crate::view::View;

const SOLID_PILLS_VARIABLE: &str = "REFINED_WINDOWS_SOLID_PILLS";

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
    let (updates, inbox) = mpsc::channel();
    let mut view = View::default();
    let shell = Shell::create(
        pills(),
        material(),
        Box::new(move |labels| {
            for update in inbox.try_iter() {
                view.apply(update);
            }
            view.write_labels(labels, SystemClock.now());
        }),
    )?;
    let data = DataThread::spawn(folder, shell.notifier(), updates)?;
    let result = shell.run();
    data.stop();
    result?;
    Ok(())
}

fn pills() -> Vec<PillContent> {
    [3, 4, 2, 1]
        .into_iter()
        .map(|priority| PillContent {
            label: String::new(),
            priority,
        })
        .collect()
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
