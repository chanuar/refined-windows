use refined_windows_core::time::Timestamp;

use super::session::SessionLimits;
use super::{CodexError, CodexLimits};

#[derive(Debug)]
pub enum LimitsSource {
    AppServer,
    SessionFile { app_server_error: CodexError },
}

#[derive(Debug)]
pub struct SourcedLimits {
    pub limits: CodexLimits,
    pub read_at: Timestamp,
    pub source: LimitsSource,
}

#[cfg(windows)]
pub fn read_limits_with_fallback(now: Timestamp) -> Result<SourcedLimits, CodexError> {
    with_session_fallback(super::process::read_limits(), now, || {
        let sessions = super::sessions_folder().ok_or(CodexError::NoSessionFile)?;
        super::session_files::read_newest_session_of_any_day(&sessions)
    })
}

fn with_session_fallback(
    app_server: Result<CodexLimits, CodexError>,
    now: Timestamp,
    read_session: impl FnOnce() -> Result<SessionLimits, CodexError>,
) -> Result<SourcedLimits, CodexError> {
    match app_server {
        Ok(limits) => Ok(SourcedLimits {
            limits,
            read_at: now,
            source: LimitsSource::AppServer,
        }),
        Err(app_server_error) => match read_session() {
            Ok(session) => Ok(SourcedLimits {
                limits: session.limits,
                read_at: session.recorded_at,
                source: LimitsSource::SessionFile { app_server_error },
            }),
            Err(_) => Err(app_server_error),
        },
    }
}

#[cfg(test)]
mod tests {
    use refined_windows_core::usage::UsageLimits;

    use super::*;

    const NOW: i64 = 1_900_000_000;
    const RECORDED_AT: i64 = NOW - 120;

    fn app_server_limits() -> CodexLimits {
        CodexLimits {
            limits: UsageLimits::default(),
            plan: None,
        }
    }

    fn session_limits() -> SessionLimits {
        SessionLimits {
            limits: app_server_limits(),
            recorded_at: Timestamp::from_unix_seconds(RECORDED_AT),
        }
    }

    #[test]
    fn a_working_app_server_is_used_without_reading_sessions() {
        let read = with_session_fallback(
            Ok(app_server_limits()),
            Timestamp::from_unix_seconds(NOW),
            || panic!("the session file must not be read"),
        )
        .expect("limits");
        assert!(matches!(read.source, LimitsSource::AppServer));
        assert_eq!(read.read_at, Timestamp::from_unix_seconds(NOW));
    }

    #[test]
    fn a_failing_app_server_falls_back_to_the_session_file() {
        let read = with_session_fallback(
            Err(CodexError::ClosedEarly),
            Timestamp::from_unix_seconds(NOW),
            || Ok(session_limits()),
        )
        .expect("limits");
        assert!(matches!(
            read.source,
            LimitsSource::SessionFile {
                app_server_error: CodexError::ClosedEarly
            }
        ));
        assert_eq!(read.read_at, Timestamp::from_unix_seconds(RECORDED_AT));
    }

    #[test]
    fn when_both_fail_the_app_server_error_is_reported() {
        let outcome = with_session_fallback(
            Err(CodexError::NotInstalled),
            Timestamp::from_unix_seconds(NOW),
            || Err(CodexError::NoSessionFile),
        );
        assert!(matches!(outcome, Err(CodexError::NotInstalled)));
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "needs a local Codex install or session files"]
    fn reads_limits_from_either_real_source() {
        use refined_windows_core::time::{Clock, SystemClock};

        let read = read_limits_with_fallback(SystemClock.now());
        let source = match &read {
            Ok(SourcedLimits {
                source: LimitsSource::AppServer,
                ..
            }) => "app-server",
            Ok(_) => "session file",
            Err(_) => "none",
        };
        println!("Codex limits came from: {source}");
    }
}
