//! Optional display for explicitly reviewed synthetic Ollama fixture calls.
//! Transport stays streaming for the entire approved trial, even if the pane exits.
use super::custom::CustomError;
use serde_json::{json, Value};
#[cfg(unix)]
use std::io::Write;

pub(crate) const POLICY: &str = "Stream synthetic Ollama fixture prompts and answers (including judge input) to the local live viewer. Use public test data only.";

/// A reserved synthetic job can propose the local viewer when it is open.
/// Setting AGENTCAROUSEL_LIVE_VIEW=0 opts out. Nothing is sent at preview.
pub(crate) fn requested() -> bool {
    #[cfg(unix)]
    {
        use std::{env, os::unix::fs::FileTypeExt};
        if env::var("AGENTCAROUSEL_WORKLOAD").as_deref() != Ok("synthetic") {
            return false;
        }
        let enabled = match env::var_os("AGENTCAROUSEL_LIVE_VIEW") {
            Some(v) => v == "1",
            None => {
                env::var_os("AGC_TEST_HOST").is_some() && env::var_os("AGC_TEST_MODEL").is_some()
            }
        };
        enabled
            && super::view_socket::path(false)
                .and_then(|p| p.symlink_metadata())
                .is_ok_and(|m| m.file_type().is_socket())
    }
    #[cfg(not(unix))]
    false
}

pub(crate) fn approved() -> bool {
    crate::reporters::inference::SLOT
        .try_with(|(g, _)| g.live_view)
        .unwrap_or(false)
}

#[cfg(unix)]
fn connect() -> Option<std::os::unix::net::UnixStream> {
    use socket2::{Domain, SockAddr, Socket, Type};
    let address = SockAddr::unix(super::view_socket::path(false).ok()?).ok()?;
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None).ok()?;
    socket.set_nonblocking(true).ok()?;
    socket.connect(&address).ok()?;
    Some(socket.into())
}

/// Consume complete Ollama NDJSON records across arbitrary HTTP chunk boundaries.
/// Retain the terminal usage record, never a partial answer. The display is
/// best effort. Drop a slow socket on its first blocked or incomplete write.
pub(super) struct Stream {
    pending: Vec<u8>,
    answer: String,
    last: Option<Value>,
    chat: bool,
    model: String,
    #[cfg(unix)]
    pane: Option<std::os::unix::net::UnixStream>,
}

fn invalid() -> CustomError {
    CustomError::InvalidOutput("Incomplete or invalid Ollama stream".into())
}
impl Stream {
    pub(super) fn start(stage: &str, body: &Value) -> Option<Self> {
        if body["stream"] != true || !approved() {
            return None;
        }
        let mut stream = Self::new(body);
        #[cfg(unix)]
        {
            stream.pane = connect();
        }
        let trial =
            crate::reporters::inference::SLOT.with(|(_, t)| (t.position, t.repetition, t.attempt));
        let messages = body["messages"]
            .as_array()
            .map(|ms| {
                ms.iter()
                    .map(|m| json!([m["role"], m["content"]]))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| vec![json!(["prompt", body["prompt"]])]);
        stream
            .publish(json!({"stage":stage,"model":stream.model,"trial":trial,"messages":messages}));
        Some(stream)
    }
    fn new(body: &Value) -> Self {
        Self {
            pending: vec![],
            answer: String::new(),
            last: None,
            chat: body["messages"].is_array(),
            model: body["model"].as_str().unwrap_or_default().into(),
            #[cfg(unix)]
            pane: None,
        }
    }
    fn publish(&mut self, _event: Value) {
        #[cfg(unix)]
        if let Some(socket) = &mut self.pane {
            let mut bytes = _event.to_string().into_bytes();
            bytes.push(b'\n');
            if bytes.len() > 128 * 1024 || socket.write_all(&bytes).is_err() {
                self.pane = None
            }
        }
    }
    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<(), CustomError> {
        for piece in bytes.split_inclusive(|&b| b == b'\n') {
            self.pending.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                self.record()?
            }
        }
        Ok(())
    }
    fn record(&mut self) -> Result<(), CustomError> {
        if self.pending.iter().all(u8::is_ascii_whitespace) {
            self.pending.clear();
            return Ok(());
        }
        let frame: Value = serde_json::from_slice(&self.pending).map_err(|_| invalid())?;
        self.pending.clear();
        if self.last.is_some()
            || frame.get("error").is_some()
            || frame["model"] != self.model
            || frame["done"].as_bool().is_none()
        {
            return Err(invalid());
        }
        let text = if self.chat {
            let message = &frame["message"];
            if message["role"] != "assistant" || message.get("tool_calls").is_some() {
                return Err(invalid());
            }
            &message["content"]
        } else {
            &frame["response"]
        }
        .as_str()
        .ok_or_else(invalid)?;
        self.answer.push_str(text);
        if !text.is_empty() {
            self.publish(json!({"delta":text}));
        }
        if frame["done"] == true {
            if !frame["done_reason"].is_null() && frame["done_reason"] != "stop" {
                return Err(invalid());
            }
            self.last = Some(frame);
        }
        Ok(())
    }
    pub(super) fn finish(
        mut self,
        call: &mut crate::reporters::inference::Call,
    ) -> Result<String, CustomError> {
        self.record()?;
        let last = self.last.take().ok_or_else(invalid)?;
        let valid = !self.answer.trim().is_empty();
        call.response(&last, valid);
        if !valid {
            return Err(invalid());
        }
        self.publish(json!({"done":true}));
        Ok(self.answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(raw: &str) -> Result<String, CustomError> {
        let mut stream = Stream::new(&json!({"model":"local"}));
        for byte in raw.as_bytes().chunks(1) {
            stream.push(byte)?
        }
        stream.finish(&mut crate::reporters::inference::Call::start(
            "generator",
            "",
            &Value::Null,
            None,
        ))
    }
    #[test]
    fn require_a_complete_stream_from_one_model() {
        let first = json!({"model":"local","response":"  café ","done":false});
        let last = json!({"model":"local","response":"✓ ","done":true,"done_reason":"stop"});
        assert_eq!(decode(&format!("{first}\r\n{last}")).unwrap(), "  café ✓ ");
        for bad in [
            format!("{first}"),
            format!("{first}\n{{"),
            format!("{last}\n{last}"),
            last.to_string().replace("stop", "length"),
            last.to_string().replace("local", "other"),
            format!("{first}\n{{\"error\":\"busy\"}}"),
        ] {
            assert!(decode(&bad).is_err());
        }
    }
    #[cfg(unix)]
    #[test]
    fn slow_or_disconnected_display_does_not_change_scoring_input() {
        for disconnect in [true, false] {
            let (sender, reader) = std::os::unix::net::UnixStream::pair().unwrap();
            sender.set_nonblocking(true).unwrap();
            let _keep = (!disconnect).then_some(reader);
            let mut s = Stream::new(&json!({"model":"local"}));
            s.pane = Some(sender);
            let text = "x".repeat(4096);
            for n in 0..512 {
                let frame = json!({"model":"local","response":text,"done":n==511});
                s.push(format!("{frame}\n").as_bytes()).unwrap();
            }
            assert!(s.pane.is_none());
            assert_eq!(
                s.finish(&mut crate::reporters::inference::Call::start(
                    "generator",
                    "",
                    &Value::Null,
                    None
                ))
                .unwrap(),
                text.repeat(512)
            );
        }
    }
}
