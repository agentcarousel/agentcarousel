//! Optional, write-only observer. Model transport and scoring never consume display data.
use serde_json::Value;
#[cfg(unix)]
use std::{io::Write, os::unix::net::UnixStream};

pub(crate) const POLICY: &str = "Allow the local viewer to display synthetic Ollama fixture prompts and completed answers (including judge input). Use public test data only.";

/// Display permission is fixed by the operator and plan, independent of whether
/// a terminal happens to be connected. No socket access during approval.
pub(crate) fn requested() -> bool {
    use std::env;
    cfg!(unix)
        && env::var("AGENTCAROUSEL_WORKLOAD").as_deref() == Ok("synthetic")
        && match env::var_os("AGENTCAROUSEL_LIVE_VIEW") {
            Some(v) => v == "1",
            None => {
                env::var_os("AGC_TEST_HOST").is_some() && env::var_os("AGC_TEST_MODEL").is_some()
            }
        }
}

/// One private connection per invocation. Drop the display on any I/O error.
/// The CLI only borrows the prompt and final text. Neither is modified.
pub(crate) struct Viewer {
    #[cfg(unix)]
    socket: UnixStream,
}
impl Viewer {
    #[cfg(unix)]
    pub(crate) fn start(stage: &str, model: &str, body: &Value) -> Option<Self> {
        use socket2::{Domain, SockAddr, Socket, Type};
        let model = model.strip_prefix("ollama/")?;
        let trial = crate::reporters::inference::SLOT
            .try_with(|(g, t)| g.live_view.then_some((t.position, t.repetition, t.attempt)))
            .ok()??;
        let path = super::view_socket::path(false).ok()?;
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None).ok()?;
        socket.set_nonblocking(true).ok()?;
        socket.connect(&SockAddr::unix(path).ok()?).ok()?;
        let mut viewer = Self {
            socket: socket.into(),
        };
        let messages: Vec<_> = if let Some(ms) = body["messages"].as_array() {
            ms.iter().map(|m| (&m["role"], &m["content"])).collect()
        } else {
            vec![(&Value::Null, &body["prompt"])]
        };
        viewer.send(
            &serde_json::json!({"stage":stage,"model":model,"trial":trial,"messages":messages}),
        )?;
        Some(viewer)
    }
    #[cfg(not(unix))]
    pub(crate) fn start(_: &str, _: &str, _: &Value) -> Option<Self> {
        None
    }

    #[cfg(unix)]
    fn send(&mut self, event: &Value) -> Option<()> {
        let mut bytes = serde_json::to_vec(event).ok()?;
        if bytes.len() >= 128 * 1024 {
            return None;
        }
        bytes.push(b'\n');
        self.socket.write_all(&bytes).ok()
    }
    pub(crate) fn complete(self, _answer: &str) {
        #[cfg(unix)]
        if _answer.len() < 128 * 1024 {
            let mut viewer = self;
            let _ = viewer.send(&serde_json::json!({"answer":_answer}));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn slow_or_disconnected_display_does_not_change_scoring_input() {
        for disconnect in [true, false] {
            let (socket, reader) = UnixStream::pair().unwrap();
            socket.set_nonblocking(true).unwrap();
            let _keep = (!disconnect).then_some(reader);
            let mut viewer = Viewer { socket };
            let text = "x".repeat(4096);
            while viewer.socket.write(text.as_bytes()).is_ok() {}
            viewer.complete(&text);
            assert_eq!(text, "x".repeat(4096));
        }
    }
}
