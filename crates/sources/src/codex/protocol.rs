use std::io::{self, BufRead, Read, Write};

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::response::ServerError;
use super::response::parse_rate_limits_response;
use super::{CodexError, CodexLimits};

const INITIALIZE_ID: u64 = 1;
const RATE_LIMITS_ID: u64 = 2;

pub(super) fn request_limits<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
) -> Result<CodexLimits, CodexError> {
    send(&mut writer, &initialize_request())?;
    await_response(&mut reader, INITIALIZE_ID)?;
    send(&mut writer, &json!({ "method": "initialized" }))?;
    send(
        &mut writer,
        &json!({ "id": RATE_LIMITS_ID, "method": "account/rateLimits/read" }),
    )?;
    let response = await_response(&mut reader, RATE_LIMITS_ID)?;
    parse_rate_limits_response(&response)
}

fn initialize_request() -> Value {
    json!({
        "id": INITIALIZE_ID,
        "method": "initialize",
        "params": {
            "clientInfo": {
                "name": "refined-windows",
                "title": "Refined Windows",
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    })
}

fn send(writer: &mut impl Write, message: &Value) -> Result<(), CodexError> {
    writeln!(writer, "{message}")
        .and_then(|()| writer.flush())
        .map_err(|error| match error.kind() {
            io::ErrorKind::BrokenPipe => CodexError::ClosedEarly,
            _ => CodexError::Pipe(error),
        })
}

#[derive(Deserialize)]
struct Envelope {
    id: Option<Value>,
    method: Option<IgnoredAny>,
    error: Option<ServerError>,
}

impl Envelope {
    fn answers(&self, request_id: u64) -> bool {
        self.method.is_none() && self.id.as_ref().and_then(Value::as_u64) == Some(request_id)
    }
}

/// Far above any answer. Without it a program that never ends its line would fill the memory.
const LONGEST_LINE: u64 = 8 * 1024 * 1024;

fn await_response(reader: &mut impl BufRead, request_id: u64) -> Result<String, CodexError> {
    let mut line = String::new();
    loop {
        line.clear();
        if Read::take(&mut *reader, LONGEST_LINE)
            .read_line(&mut line)
            .map_err(CodexError::Pipe)?
            == 0
        {
            return Err(CodexError::ClosedEarly);
        }
        if line.trim().is_empty() {
            continue;
        }
        let envelope: Envelope =
            serde_json::from_str(&line).map_err(CodexError::MalformedMessage)?;
        if envelope.answers(request_id) {
            return match envelope.error {
                Some(error) => Err(error.into()),
                None => Ok(line),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::codex::Plan;

    use super::*;

    const INITIALIZE_RESPONSE: &str = r#"{"id":1,"result":{"userAgent":"codex/0.0.0","platformFamily":"windows","platformOs":"windows"}}"#;
    const RATE_LIMITS_RESPONSE: &str = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":21,"windowDurationMins":300,"resetsAt":1900003600},"secondary":{"usedPercent":8,"windowDurationMins":10080,"resetsAt":1900500000},"planType":"team"}}}"#;

    fn script(lines: &[&str]) -> Cursor<Vec<u8>> {
        let mut text = lines.join("\n");
        text.push('\n');
        Cursor::new(text.into_bytes())
    }

    fn run(lines: &[&str]) -> (Result<CodexLimits, CodexError>, Vec<Value>) {
        let mut written = Vec::new();
        let outcome = request_limits(script(lines), &mut written);
        let sent = String::from_utf8(written)
            .expect("utf-8 output")
            .lines()
            .map(|line| serde_json::from_str(line).expect("each sent line is json"))
            .collect();
        (outcome, sent)
    }

    #[test]
    fn performs_the_handshake_and_returns_the_limits() {
        let (outcome, sent) = run(&[INITIALIZE_RESPONSE, RATE_LIMITS_RESPONSE]);
        let limits = outcome.expect("limits");
        assert_eq!(limits.plan, Some(Plan::Team));
        assert_eq!(limits.limits.short.map(|w| w.used.value()), Some(21.0));
        assert_eq!(limits.limits.weekly.map(|w| w.used.value()), Some(8.0));

        let methods: Vec<&str> = sent
            .iter()
            .map(|message| message["method"].as_str().expect("method"))
            .collect();
        assert_eq!(
            methods,
            ["initialize", "initialized", "account/rateLimits/read"]
        );
        assert_eq!(sent[0]["id"], 1);
        assert_eq!(sent[0]["params"]["clientInfo"]["name"], "refined-windows");
        assert_eq!(
            sent[0]["params"]["clientInfo"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(sent[1].get("id"), None);
        assert_eq!(sent[2]["id"], 2);
        assert!(sent.iter().all(|message| message.get("jsonrpc").is_none()));
    }

    #[test]
    fn skips_notifications_and_server_requests_in_between() {
        let (outcome, _) = run(&[
            r#"{"method":"remoteControl/status/changed","params":{}}"#,
            INITIALIZE_RESPONSE,
            "",
            r#"{"method":"skills/changed","params":{}}"#,
            r#"{"id":2,"method":"item/tool/requestUserInput","params":{}}"#,
            r#"{"id":"2","result":{}}"#,
            RATE_LIMITS_RESPONSE,
            r#"{"method":"account/updated","params":{}}"#,
        ]);
        assert!(outcome.is_ok());
    }

    #[test]
    fn an_error_answer_to_initialize_stops_the_handshake() {
        let (outcome, sent) = run(&[
            r#"{"id":1,"error":{"code":-32603,"message":"initialization failed"}}"#,
            RATE_LIMITS_RESPONSE,
        ]);
        assert!(matches!(
            outcome,
            Err(CodexError::Server { code: -32603, .. })
        ));
        assert_eq!(sent.len(), 1);
    }

    #[test]
    fn an_error_answer_to_the_rate_limits_request_is_a_server_error() {
        let (outcome, _) = run(&[
            INITIALIZE_RESPONSE,
            r#"{"id":2,"error":{"code":-32600,"message":"sign in to see rate limits"}}"#,
        ]);
        assert!(matches!(
            outcome,
            Err(CodexError::Server { ref message, .. }) if message == "sign in to see rate limits"
        ));
    }

    #[test]
    fn end_of_output_before_the_answer_means_closed_early() {
        let (outcome, _) = run(&[INITIALIZE_RESPONSE, r#"{"method":"skills/changed"}"#]);
        assert!(matches!(outcome, Err(CodexError::ClosedEarly)));
    }

    #[test]
    fn end_of_output_before_initialize_means_closed_early() {
        let mut written = Vec::new();
        let outcome = request_limits(Cursor::new(Vec::new()), &mut written);
        assert!(matches!(outcome, Err(CodexError::ClosedEarly)));
    }

    #[test]
    fn a_line_that_is_not_json_is_malformed() {
        let (outcome, _) = run(&[INITIALIZE_RESPONSE, "warning: something odd"]);
        assert!(matches!(outcome, Err(CodexError::MalformedMessage(_))));
    }

    struct FailingWriter(io::ErrorKind);

    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failing_writer_is_a_pipe_error() {
        let writer = FailingWriter(io::ErrorKind::PermissionDenied);
        let outcome = request_limits(script(&[INITIALIZE_RESPONSE]), writer);
        assert!(matches!(outcome, Err(CodexError::Pipe(_))));
    }

    #[test]
    fn a_pipe_closed_by_the_server_means_it_closed_early() {
        let writer = FailingWriter(io::ErrorKind::BrokenPipe);
        let outcome = request_limits(script(&[INITIALIZE_RESPONSE]), writer);
        assert!(matches!(outcome, Err(CodexError::ClosedEarly)));
    }
}
