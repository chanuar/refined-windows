mod notifier;
mod pill_window;
mod shell;
mod taskbar;
mod win32;

pub use notifier::{Labels, Notifier};
pub use refined_windows_core::layout::PillRequest;
pub use shell::{Shell, ask_running_instance_to_quit};
