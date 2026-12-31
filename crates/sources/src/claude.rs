mod error;
mod hook;
mod locate;
#[cfg(windows)]
mod open_sessions;
mod record;
mod status_line;
#[cfg(windows)]
mod usage_command;
mod usage_report;

pub use error::ClaudeError;
pub use hook::{
    Caller, FOLLOWED_EVENTS, HookCall, WAITS_FOR_AN_ANSWER, read_message, write_answer,
};
pub use locate::locate_cli;
#[cfg(windows)]
pub use open_sessions::{read_open_sessions, read_version};
pub use record::{RECORD_FILE_NAME, read_record, write_record};
pub use status_line::{SHORT_WINDOW, WEEKLY_WINDOW, parse_status_line};
#[cfg(windows)]
pub use usage_command::{USAGE_TIMEOUT, read_usage};
pub use usage_report::{LocalReset, MonthDay, ReportedWindow, UsageReport};
