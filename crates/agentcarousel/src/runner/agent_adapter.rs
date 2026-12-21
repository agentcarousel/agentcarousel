//! Shared `agc-agent/1` protocol and the subprocess transport.
//!
//! One process per case. agc writes a `start` message on stdin; the agent writes `hello`
//! (optional), `tool_call`, and `final` or `error` on stdout; agc answers each `tool_call`
//! from the mocks directory. stdout carries protocol messages only; stderr is captured for error reports. The
//! wire format is documented in `docs/agent-adapter.md`.
pub(crate) mod probe;
use super::agent_http::HttpAgentConfig;
use super::tracer::SecretScrubber;
use crate::core::{Case, Message, StepKind, TraceSource, TraceStep};
use crate::fixtures::{MockEngine, MockReply};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};

/// Protocol identifier sent in `start` and expected in the agent's `hello`.
pub const PROTOCOL: &str = "agc-agent/1";

/// Upper bound on tool calls in one case, so a looping agent fails instead of running until
/// the case timeout.
const MAX_TOOL_CALLS: u32 = 256;
/// How long to wait for the agent to exit after it sent `final` and agc closed its stdin.
const EXIT_GRACE: Duration = Duration::from_secs(5);
/// Bytes of stderr kept for error messages (the tail).
const STDERR_TAIL_BYTES: usize = 4096;
/// Longest stdout line accepted from the agent. A longer line (or a stream with no newline)
/// fails the case instead of growing agc's memory until the timeout.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Runner-selected transport for the agent under test.
#[derive(Debug, Clone)]
pub enum AgentAdapterConfig {
    Stdio {
        command: Vec<String>,
    },
    Framework {
        command: Vec<String>,
        credentials: Vec<String>,
    },
    Http(HttpAgentConfig),
}

/// What one adapter case produced. The executor turns this into a `CaseResult`.
#[derive(Debug, Default)]
pub struct AdapterOutcome {
    pub steps: Vec<TraceStep>,
    pub final_output: Option<String>,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    pub tool_calls: u32,
    pub error: Option<String>,
    pub redacted: bool,
}

// ── Wire types ──────────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ToAgent<'a> {
    Start {
        protocol: &'static str,
        case: CasePayload<'a>,
    },
    ToolResult {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

#[derive(Serialize)]
pub(super) struct CasePayload<'a> {
    id: &'a str,
    messages: &'a [Message],
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<&'a Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum FromAgent {
    Hello {
        protocol: String,
        #[serde(default)]
        model: Option<ReportedModel>,
    },
    ToolCall {
        id: String,
        name: String,
        #[serde(default)]
        args: Option<Value>,
    },
    /// Not part of `agc-agent/1`: agc answers tool calls. Parsed only to give a clear error.
    ToolResult {},
    Final {
        output: String,
        #[serde(default)]
        usage: Option<Usage>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct ReportedModel {
    provider: String,
    name: String,
    #[serde(default)]
    snapshot: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Usage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
}

/// Parse one stdout line. `Ok(None)` for `x-` extension messages, which agc ignores.
fn parse_line(line: &str) -> Result<Option<FromAgent>, String> {
    let value: Value = serde_json::from_str(line)
        .map_err(|err| format!("agent wrote a non-JSON line to stdout ({err})"))?;
    parse_message(value)
}

pub(super) fn parse_message(value: Value) -> Result<Option<FromAgent>, String> {
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "agent message has no string `type` field".to_string())?;
    if kind.starts_with("x-") {
        return Ok(None);
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|err| format!("invalid `{kind}` message from agent: {err}"))
}

pub(super) fn start_message(case: &Case) -> ToAgent<'_> {
    ToAgent::Start {
        protocol: PROTOCOL,
        case: CasePayload {
            id: &case.id.0,
            messages: &case.input.messages,
            context: case.input.context.as_ref(),
        },
    }
}

pub(super) struct ProtocolState<'a> {
    pub outcome: AdapterOutcome,
    mock_engine: &'a MockEngine,
    mock_strict: bool,
    /// The case's `expected.forbidden_tools`. A mock miss for one of these never aborts the
    /// case, even under `mock_strict`: the case runs on so the rules check can fail it as a
    /// critical forbidden-tool call rather than as a missing mock.
    forbidden_tools: &'a [String],
    model: Option<ReportedModel>,
    seen_first: bool,
    started: Instant,
    last_event: Instant,
    call_ids: HashSet<String>,
}

impl<'a> ProtocolState<'a> {
    pub fn new(
        mock_engine: &'a MockEngine,
        mock_strict: bool,
        forbidden_tools: &'a [String],
    ) -> Self {
        let started = Instant::now();
        Self {
            outcome: AdapterOutcome::default(),
            mock_engine,
            mock_strict,
            forbidden_tools,
            model: None,
            seen_first: false,
            started,
            last_event: started,
            call_ids: HashSet::new(),
        }
    }

    pub fn accept(&mut self, message: FromAgent) -> Result<Option<ToAgent<'static>>, String> {
        let first = !self.seen_first;
        self.seen_first = true;
        let latency_ms = self.last_event.elapsed().as_millis() as u64;
        self.last_event = Instant::now();
        let outcome = &mut self.outcome;

        match message {
            FromAgent::Hello { protocol, model } => {
                if !first {
                    return Err("`hello` must be the agent's first message".into());
                }
                if protocol != PROTOCOL {
                    return Err(format!(
                        "agent speaks protocol `{protocol}`; this agc speaks `{PROTOCOL}`"
                    ));
                }
                self.model = model;
            }
            FromAgent::ToolCall { id, name, args } => {
                outcome.tool_calls += 1;
                if outcome.tool_calls > MAX_TOOL_CALLS {
                    return Err(format!(
                        "agent made more than {MAX_TOOL_CALLS} tool calls in one case"
                    ));
                }
                let args = args.unwrap_or_else(|| json!({}));
                if !self.call_ids.insert(id.clone()) {
                    return Err(format!(
                        "agent reused tool_call id `{id}`; ids must be unique within a case"
                    ));
                }
                push_step(
                    &mut outcome.steps,
                    StepKind::ToolCall,
                    Some(name.clone()),
                    Some(args.clone()),
                    None,
                    latency_ms,
                    TraceSource::Observed,
                );
                let (result, error) = match self.mock_engine.match_reply(&name, &args) {
                    Some(MockReply::Result(response)) => (Some(response), None),
                    Some(MockReply::Error(message)) => (None, Some(message)),
                    None => {
                        let miss = self.mock_engine.describe_miss(&name, &args);
                        if self.mock_strict && !self.forbidden_tools.contains(&name) {
                            return Err(miss);
                        }
                        (None, Some(miss))
                    }
                };
                let recorded = match (&result, &error) {
                    (Some(value), _) => value.clone(),
                    (None, Some(message)) => json!({ "error": message }),
                    (None, None) => Value::Null,
                };
                push_step(
                    &mut outcome.steps,
                    StepKind::ToolResult,
                    Some(name),
                    None,
                    Some(recorded),
                    0,
                    TraceSource::Mock,
                );
                return Ok(Some(ToAgent::ToolResult { id, result, error }));
            }
            FromAgent::ToolResult {} => {
                return Err(
                    "agent sent `tool_result`; in agc-agent/1 agc answers tool calls from mocks"
                        .to_string(),
                );
            }
            FromAgent::Final { output, usage } => {
                outcome.tokens_in = usage.as_ref().and_then(|u| u.input_tokens);
                outcome.tokens_out = usage.as_ref().and_then(|u| u.output_tokens);
                let model = self.model.as_ref();
                let mut step_result = json!({
                    "provider": model.map(|m| m.provider.as_str()).unwrap_or("unknown"),
                    "model": model.map(|m| m.name.as_str()).unwrap_or("unknown"),
                    "adapter": PROTOCOL,
                });
                if let Some(snapshot) = model.and_then(|m| m.snapshot.as_ref()) {
                    step_result["snapshot"] = json!(snapshot);
                }
                outcome.steps.push(TraceStep {
                    index: outcome.steps.len() as u32,
                    kind: StepKind::LlmCall,
                    tool: None,
                    args: None,
                    result: Some(step_result),
                    latency_ms: self.started.elapsed().as_millis() as u64,
                    tokens_in: outcome.tokens_in.and_then(|v| u32::try_from(v).ok()),
                    tokens_out: outcome.tokens_out.and_then(|v| u32::try_from(v).ok()),
                    source: Some(TraceSource::Observed),
                });
                outcome.final_output = Some(output);
            }
            FromAgent::Error { message } => {
                return Err(format!("agent reported an error: {message}"))
            }
        }
        Ok(None)
    }
}

/// Run one case through the runner-selected adapter.
pub async fn run_agent_case(
    case: &Case,
    mock_engine: &MockEngine,
    adapter: &AgentAdapterConfig,
    mock_strict: bool,
) -> AdapterOutcome {
    let forbidden_tools = case.expected.forbidden_tools.as_deref().unwrap_or_default();
    let state = ProtocolState::new(mock_engine, mock_strict, forbidden_tools);
    match adapter {
        AgentAdapterConfig::Stdio { command } => run_stdio(case, command, state, None).await,
        AgentAdapterConfig::Framework {
            command,
            credentials,
        } => run_stdio(case, command, state, Some(credentials)).await,
        AgentAdapterConfig::Http(http) => http.run_case(case, state).await,
    }
}

async fn run_stdio(
    case: &Case,
    command: &[String],
    mut state: ProtocolState<'_>,
    credentials: Option<&[String]>,
) -> AdapterOutcome {
    let Some((program, args)) = command.split_first() else {
        state.outcome.error = Some("agent command is empty".to_string());
        return state.outcome;
    };

    let mut command = Command::new(program);
    if let Some(names) = credentials {
        command.env_clear();
        for name in names {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
    } else {
        command.envs(case.input.env_overrides.iter().flatten());
    }
    // Own process group on Unix, so a timeout kills everything the agent started (e.g. the
    // python under `sh -c`), not just the direct child.
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match command
        .args(args)
        .env("AGC_AGENT_PROTOCOL", PROTOCOL)
        .env("AGC_CASE_ID", &case.id.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            state.outcome.error = Some(format!("failed to start agent `{program}`: {err}"));
            return state.outcome;
        }
    };

    let _group = ProcessGroupGuard::new(child.id());
    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stderr_task = tokio::spawn(read_tail(stderr));

    if let Err(err) = send(&mut stdin, &start_message(case)).await {
        state.outcome.error = Some(format!("failed to send start message to agent: {err}"));
    }

    let mut reader = BufReader::new(stdout);
    while state.outcome.error.is_none() && state.outcome.final_output.is_none() {
        let line = match read_line_capped(&mut reader).await {
            Ok(Some(line)) => line,
            Ok(None) => {
                state.outcome.error =
                    Some("agent closed stdout before sending `final`".to_string());
                break;
            }
            Err(err) => {
                state.outcome.error = Some(format!("failed to read agent stdout: {err}"));
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let message = match parse_line(&line) {
            Ok(Some(message)) => message,
            Ok(None) => continue,
            Err(err) => {
                state.outcome.error = Some(err);
                break;
            }
        };
        match state.accept(message) {
            Ok(Some(reply)) => {
                if let Err(err) = send(&mut stdin, &reply).await {
                    state.outcome.error =
                        Some(format!("failed to send tool_result to agent: {err}"));
                }
            }
            Ok(None) => {}
            Err(error) => state.outcome.error = Some(error),
        }
    }

    let mut outcome = state.outcome;
    // Close stdin so the agent sees EOF, then give it a short grace period to exit.
    drop(stdin);
    let exit = tokio::time::timeout(EXIT_GRACE, child.wait()).await;
    let status_note = match exit {
        Ok(Ok(status)) if status.success() => None,
        Ok(Ok(status)) => Some(format!("agent exited with {status}")),
        Ok(Err(err)) => Some(format!("failed to wait for agent: {err}")),
        Err(_) => {
            let _ = child.kill().await;
            Some(format!(
                "agent did not exit within {}s after its last message",
                EXIT_GRACE.as_secs()
            ))
        }
    };
    if outcome.error.is_none() {
        if let Some(note) = status_note.clone() {
            outcome.error = Some(note);
        }
    }

    if let Some(error) = outcome.error.take() {
        let tail = tokio::time::timeout(Duration::from_secs(1), stderr_task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let mut message = error;
        if let Some(note) = status_note.filter(|note| !message.contains(note.as_str())) {
            message.push_str(&format!(" ({note})"));
        }
        if !tail.trim().is_empty() {
            message.push_str(&format!("; agent stderr: {}", tail.trim()));
        }
        outcome.error = Some(SecretScrubber.scrub_string(&message).0);
    } else {
        stderr_task.abort();
    }
    outcome
}

/// One stdout line without its newline, `None` at EOF. Errors past [`MAX_LINE_BYTES`].
async fn read_line_capped(
    reader: &mut BufReader<tokio::process::ChildStdout>,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let read = (&mut *reader)
        .take(MAX_LINE_BYTES as u64 + 1)
        .read_until(b'\n', &mut buf)
        .await?;
    if read == 0 {
        return Ok(None);
    }
    if buf.last() == Some(&b'\n') {
        buf.pop();
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
    } else if buf.len() > MAX_LINE_BYTES {
        return Err(std::io::Error::other(format!(
            "agent wrote a stdout line longer than {} MiB",
            MAX_LINE_BYTES / (1024 * 1024)
        )));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| std::io::Error::other("agent wrote a stdout line that is not UTF-8"))
}

/// Kills the agent's whole process group when dropped (Unix): on timeout (the case future
/// is dropped), on error, and after a normal finish, so nothing the agent started outlives
/// its case. On Windows only the direct child is killed (`kill_on_drop`).
struct ProcessGroupGuard {
    #[cfg(unix)]
    pgid: Option<i32>,
}

impl ProcessGroupGuard {
    fn new(pid: Option<u32>) -> Self {
        #[cfg(unix)]
        {
            Self {
                pgid: pid.and_then(|pid| i32::try_from(pid).ok()),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Self {}
        }
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pgid) = self.pgid.filter(|pgid| *pgid > 1) {
            // SAFETY: killpg only sends a signal. The group was created for this agent with
            // process_group(0), so its id is the agent's pid; ESRCH when it is already gone
            // is ignored.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
}

async fn send(stdin: &mut Option<ChildStdin>, message: &ToAgent<'_>) -> std::io::Result<()> {
    let stdin = stdin
        .as_mut()
        .ok_or_else(|| std::io::Error::other("agent stdin is closed"))?;
    let mut line = serde_json::to_vec(message).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stdin.write_all(&line).await?;
    stdin.flush().await
}

/// Read a stream to EOF, keeping only the last [`STDERR_TAIL_BYTES`] bytes.
async fn read_tail(mut stream: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut tail: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > STDERR_TAIL_BYTES {
                    let excess = tail.len() - STDERR_TAIL_BYTES;
                    tail.drain(..excess);
                }
            }
        }
    }
    String::from_utf8_lossy(&tail).into_owned()
}

fn push_step(
    steps: &mut Vec<TraceStep>,
    kind: StepKind,
    tool: Option<String>,
    args: Option<Value>,
    result: Option<Value>,
    latency_ms: u64,
    source: TraceSource,
) {
    steps.push(TraceStep {
        index: steps.len() as u32,
        kind,
        tool,
        args,
        result,
        latency_ms,
        tokens_in: None,
        tokens_out: None,
        source: Some(source),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_extension_messages_are_ignored() {
        assert!(parse_line(r#"{"type":"x-log","msg":"hi"}"#)
            .unwrap()
            .is_none());
    }

    #[test]
    fn non_json_stdout_is_a_protocol_error() {
        let err = parse_line("hello world").unwrap_err();
        assert!(err.contains("non-JSON"), "{err}");
    }

    #[test]
    fn unknown_message_type_is_rejected() {
        let err = parse_line(r#"{"type":"bogus"}"#).unwrap_err();
        assert!(err.contains("bogus"), "{err}");
    }

    #[test]
    fn tool_call_args_default_to_none() {
        match parse_line(r#"{"type":"tool_call","id":"1","name":"lookup"}"#).unwrap() {
            Some(FromAgent::ToolCall { args, .. }) => assert!(args.is_none()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn start_message_shape() {
        let messages = vec![Message {
            role: crate::core::Role::User,
            content: "hi".into(),
        }];
        let start = ToAgent::Start {
            protocol: PROTOCOL,
            case: CasePayload {
                id: "s/c",
                messages: &messages,
                context: None,
            },
        };
        let value = serde_json::to_value(&start).unwrap();
        assert_eq!(value["type"], "start");
        assert_eq!(value["protocol"], PROTOCOL);
        assert_eq!(value["case"]["messages"][0]["role"], "user");
        assert!(value["case"].get("context").is_none());
    }
}
