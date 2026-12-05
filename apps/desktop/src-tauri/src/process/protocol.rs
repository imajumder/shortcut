use serde::Deserialize;
use serde_json::{json, Value};

pub const PROTOCOL_VERSION: &str = "clipforge.ipc/1";

#[derive(Debug, Clone, Deserialize)]
pub struct ProtocolError {
    pub code: Option<String>,
    pub message: Option<String>,
    /// Kept for diagnostics and future structured error UI.
    #[allow(dead_code)]
    pub details: Option<Value>,
}

#[derive(Debug, Clone)]
pub enum IncomingMessage {
    Response {
        id: String,
        ok: bool,
        result: Value,
        error: Option<ProtocolError>,
    },
    Event {
        event: String,
        job_id: Option<String>,
        data: Value,
    },
}

#[derive(Debug, Deserialize)]
struct RawEnvelope {
    protocol: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    ok: Option<bool>,
    result: Option<Value>,
    error: Option<ProtocolError>,
    event: Option<String>,
    job_id: Option<String>,
    data: Option<Value>,
}

/// Parse and validate one protocol frame. Anything malformed is rejected; the
/// caller logs it and keeps stdout reserved for protocol messages.
pub fn parse_line(line: &str) -> Result<IncomingMessage, String> {
    let raw: RawEnvelope =
        serde_json::from_str(line).map_err(|error| format!("Invalid JSON frame: {error}"))?;

    match raw.protocol.as_deref() {
        Some(PROTOCOL_VERSION) => {}
        Some(other) => return Err(format!("Unsupported protocol version: {other}")),
        None => return Err("Missing protocol version.".to_string()),
    }

    match raw.kind.as_deref() {
        Some("response") => {
            let id = raw
                .id
                .ok_or_else(|| "Response is missing an id.".to_string())?;
            let ok = raw
                .ok
                .ok_or_else(|| "Response is missing its ok flag.".to_string())?;
            Ok(IncomingMessage::Response {
                id,
                ok,
                result: raw.result.unwrap_or(Value::Null),
                error: raw.error,
            })
        }
        Some("event") => {
            let event = raw
                .event
                .ok_or_else(|| "Event is missing its name.".to_string())?;
            Ok(IncomingMessage::Event {
                event,
                job_id: raw.job_id,
                data: raw.data.unwrap_or(Value::Null),
            })
        }
        Some(other) => Err(format!("Unsupported message type: {other}")),
        None => Err("Missing message type.".to_string()),
    }
}

pub fn request_frame(id: &str, method: &str, params: &Value) -> Value {
    json!({
        "protocol": PROTOCOL_VERSION,
        "type": "request",
        "id": id,
        "method": method,
        "params": params,
    })
}

pub fn shutdown_frame(id: &str) -> Value {
    request_frame(id, "shutdown", &json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_success_response() {
        let line = json!({
            "protocol": PROTOCOL_VERSION,
            "type": "response",
            "id": "abc",
            "ok": true,
            "result": {"engineVersion": "0.1.0"}
        })
        .to_string();

        match parse_line(&line).expect("parse") {
            IncomingMessage::Response { id, ok, result, .. } => {
                assert_eq!(id, "abc");
                assert!(ok);
                assert_eq!(result["engineVersion"], "0.1.0");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn parses_error_response() {
        let line = json!({
            "protocol": PROTOCOL_VERSION,
            "type": "response",
            "id": "abc",
            "ok": false,
            "error": {"code": "METHOD_NOT_FOUND", "message": "nope"}
        })
        .to_string();

        match parse_line(&line).expect("parse") {
            IncomingMessage::Response { ok, error, .. } => {
                assert!(!ok);
                assert_eq!(
                    error.and_then(|error| error.message).as_deref(),
                    Some("nope")
                );
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn parses_event() {
        let line = json!({
            "protocol": PROTOCOL_VERSION,
            "type": "event",
            "event": "job.progress",
            "job_id": "job-1",
            "data": {"progress": 0.5}
        })
        .to_string();

        match parse_line(&line).expect("parse") {
            IncomingMessage::Event {
                event,
                job_id,
                data,
            } => {
                assert_eq!(event, "job.progress");
                assert_eq!(job_id.as_deref(), Some("job-1"));
                assert_eq!(data["progress"], 0.5);
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn rejects_wrong_protocol_and_missing_fields() {
        let wrong = json!({"protocol": "other/9", "type": "response", "id": "x", "ok": true});
        assert!(parse_line(&wrong.to_string()).is_err());

        let missing_kind = json!({"protocol": PROTOCOL_VERSION, "id": "x"});
        assert!(parse_line(&missing_kind.to_string()).is_err());

        let missing_id = json!({"protocol": PROTOCOL_VERSION, "type": "response", "ok": true});
        assert!(parse_line(&missing_id.to_string()).is_err());
    }

    #[test]
    fn builds_versioned_request_frame() {
        let frame = request_frame("id-1", "ping", &json!({}));
        assert_eq!(frame["protocol"], PROTOCOL_VERSION);
        assert_eq!(frame["type"], "request");
        assert_eq!(frame["method"], "ping");
        assert_eq!(frame["id"], "id-1");
    }
}
