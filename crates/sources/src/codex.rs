mod error;
mod fallback;
mod locate;
#[cfg(windows)]
mod process;
mod protocol;
mod response;
mod session;
mod session_files;
mod windows;

pub use error::CodexError;
#[cfg(windows)]
pub use fallback::read_limits_with_fallback;
pub use fallback::{LimitsSource, SourcedLimits};
pub use locate::locate_executable;
#[cfg(windows)]
pub use process::{DEFAULT_TIMEOUT, read_limits, read_limits_from};
pub use protocol::request_limits;
pub use response::{CodexLimits, Plan, parse_rate_limits_response};
pub use session::{SessionLimits, parse_session_tail};
pub use session_files::{
    SESSION_TAIL_BYTES, read_newest_session, read_newest_session_of_any_day, read_session_file,
    sessions_folder,
};
