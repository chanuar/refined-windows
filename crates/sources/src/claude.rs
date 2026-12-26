mod error;
mod locate;
mod record;
mod status_line;
#[cfg(windows)]
mod usage_command;
mod usage_report;

pub use error::ClaudeError;
pub use locate::locate_cli;
pub use record::{
    RECORD_FILE_NAME, RECORD_VERSION, decode_record, encode_record, read_record, write_record,
};
pub use status_line::{SHORT_WINDOW, WEEKLY_WINDOW, parse_status_line};
#[cfg(windows)]
pub use usage_command::{USAGE_ARGUMENTS, USAGE_TIMEOUT, read_usage};
pub use usage_report::{
    LocalReset, MonthDay, ReportedWindow, UsageReport, parse_usage_output, parse_usage_text,
};
