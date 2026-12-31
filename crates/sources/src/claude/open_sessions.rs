use std::path::Path;
use std::process::Command;
use std::time::Duration;

use refined_windows_core::claude::{News, Place, Report, SessionId, plainly};
use serde::Deserialize;

use super::hook::parse_version;
use crate::child::capture_output;

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
struct OpenSession {
    #[serde(rename = "sessionId")]
    id: Option<String>,
    #[serde(default)]
    cwd: String,
    name: Option<String>,
    pid: Option<u32>,
    status: Option<String>,
    #[serde(default, rename = "startedAt")]
    started_at: u64,
}

pub fn read_version(executable: &Path) -> Option<[u32; 3]> {
    let output = run(executable, &["--version"])?;
    parse_version(&String::from_utf8_lossy(&output))
}

/// The sessions that were open before the bar.
pub fn read_open_sessions(executable: &Path) -> Vec<Report> {
    run(executable, &["agents", "--json"]).map_or_default(|output| parse_open_sessions(&output))
}

fn run(executable: &Path, arguments: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new(executable);
    command.args(arguments).env_remove("CLAUDECODE");
    let captured = capture_output(command, TIMEOUT).ok()?;
    captured.succeeded.then_some(captured.bytes)
}

fn parse_open_sessions(json: &[u8]) -> Vec<Report> {
    let sessions: Vec<OpenSession> = serde_json::from_slice(json).unwrap_or_default();
    sessions
        .into_iter()
        .filter_map(|session| {
            let is_working = matches!(session.status.as_deref(), Some("busy" | "waiting"));
            Some(Report {
                session: SessionId::new(session.id?),
                folder: session.cwd,
                place: Place::Terminal,
                process: Some(session.pid?),
                title: session.name.map(|name| plainly(&name)),
                at_milliseconds: session.started_at,
                news: if is_working {
                    News::Prompted {
                        first_line: String::new(),
                    }
                } else {
                    News::Started
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sessions_with_a_program_running_are_open() {
        let json = br#"[
            {"sessionId":"a","cwd":"C:\\shop","name":"Login","pid":7,"status":"busy","startedAt":1000,"kind":"interactive"},
            {"sessionId":"b","cwd":"C:\\docs","pid":8,"status":"idle","startedAt":2000},
            {"id":"c","cwd":"C:\\old","state":"done","startedAt":3000}
        ]"#;
        let sessions = parse_open_sessions(json);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].title.as_deref(), Some("Login"));
        assert_eq!(sessions[0].process, Some(7));
        assert!(matches!(sessions[0].news, News::Prompted { .. }));
        assert_eq!(sessions[1].news, News::Started);
        assert_eq!(parse_open_sessions(b"not json").len(), 0);
    }
}
