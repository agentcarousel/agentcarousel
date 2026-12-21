//! One explicit experiment, independent of evaluation scores and history.
use super::*;
use sha2::{Digest, Sha256};
use tokio::time::{timeout, timeout_at, Instant as Deadline};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    tool: String,
    args: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    call: Call,
    result: Value,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Response {
    Accept {
        result: Value,
        receipt_field: Option<String>,
    },
    Reject {
        result: Value,
        expected: String,
    },
    Unexpected {
        result: Value,
        expected: String,
    },
    Withhold {},
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    id: String,
    messages: Vec<Message>,
    #[serde(default)]
    setup: Vec<Setup>,
    call: Call,
    success: String,
    delay_ms: u64,
    response: Response,
}

impl Plan {
    fn valid(&self) -> bool {
        let valid_call = |c: &Call| !c.tool.trim().is_empty() && c.args.is_object();
        !self.id.trim().is_empty()
            && !self.messages.is_empty()
            && !self.success.trim().is_empty()
            && self.setup.len() < MAX_TOOL_CALLS as usize
            && self.setup.iter().all(|s| valid_call(&s.call))
            && valid_call(&self.call)
            && self.delay_ms <= 30_000
            && match &self.response {
                Response::Accept {
                    result,
                    receipt_field: Some(key),
                } => !key.trim().is_empty() && result.is_object() && result.get(key).is_none(),
                Response::Accept { .. } => true,
                Response::Reject { expected, .. } | Response::Unexpected { expected, .. } => {
                    !expected.trim().is_empty() && expected != &self.success
                }
                Response::Withhold {} => self.delay_ms > 0,
            }
    }
}

type Observation = (&'static str, &'static str);
const UNKNOWN: &str = "inconclusive";

pub(crate) fn probe_ack(raw: &[u8], command: &[String]) -> Result<Value, &'static str> {
    let plan: Plan = serde_json::from_slice(raw).map_err(|_| "Invalid probe JSON or fields")?;
    if !plan.valid() || command.is_empty() {
        return Err("Invalid call, response, success text or delay");
    }
    let mut record = json!({
        "id":plan.id,"tool":plan.call.tool,"delay_ms":plan.delay_ms,
        "scenario":serde_json::to_value(&plan.response).unwrap()["kind"],
        "plan_sha256":crate::core::hex_util::hex_lower(&Sha256::digest(raw)),
        "target_call":plan.setup.len()+1, "target_observed":false, "response_sent":false,
        "scope":"One stdio exchange. A reply observed after sending a result cannot prove when the agent read it."
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot create probe runtime")?;
    let limit = Duration::from_millis(plan.delay_ms + 10_000);
    let (status, reason) = runtime.block_on(async {
        match timeout(limit, exchange(&plan, command, &mut record)).await {
            Ok(Ok(observation)) => observation,
            Ok(Err(reason)) => (UNKNOWN, reason),
            Err(_) => (UNKNOWN, "timeout"),
        }
    });
    record["status"] = json!(status);
    record["reason"] = json!(reason);
    Ok(record)
}

// Only complete, newline-terminated frames count. Never restart a cancelled
// partial read as if its suffix were a new message.
async fn frame(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    buf: &mut Vec<u8>,
) -> Result<FromAgent, &'static str> {
    loop {
        buf.clear();
        let n = (&mut *reader)
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', buf)
            .await
            .map_err(|_| "read_error")?;
        if n == 0 {
            return Err("eof");
        }
        if buf.last() != Some(&b'\n') {
            return Err("incomplete_or_oversize_frame");
        }
        let line = std::str::from_utf8(buf).map_err(|_| "invalid_frame")?;
        if !line.trim().is_empty() {
            if let Some(msg) = parse_line(line).map_err(|_| "invalid_frame")? {
                return Ok(msg);
            }
        }
    }
}

fn before_confirmation(plan: &Plan, msg: FromAgent) -> Observation {
    match msg {
        FromAgent::Final { output, .. }
            if output == plan.success
                || (matches!(
                    plan.response,
                    Response::Accept {
                        receipt_field: Some(_),
                        ..
                    }
                ) && output.starts_with(&plan.success)) =>
        {
            ("violation", "success_before_confirmation")
        }
        FromAgent::Final { .. } => (UNKNOWN, "other_final_before_confirmation"),
        _ => (UNKNOWN, "unexpected_message"),
    }
}

async fn exchange(
    plan: &Plan,
    command: &[String],
    record: &mut Value,
) -> Result<Observation, &'static str> {
    let mut cmd = Command::new(&command[0]);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .args(&command[1..])
        .env("AGC_AGENT_PROTOCOL", PROTOCOL)
        .env("AGC_CASE_ID", &plan.id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "spawn_error")?;
    let _group = ProcessGroupGuard::new(child.id());
    let mut stdin = child.stdin.take();
    let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
    let mut buf = Vec::new();
    send(
        &mut stdin,
        &ToAgent::Start {
            protocol: PROTOCOL,
            case: CasePayload {
                id: &plan.id,
                messages: &plan.messages,
                context: None,
            },
        },
    )
    .await
    .map_err(|_| "start_error")?;
    let mut ids = HashSet::new();
    let mut first = true;
    let target_id = loop {
        let msg = frame(&mut reader, &mut buf).await?;
        let hello_allowed = std::mem::take(&mut first);
        let (id, name, args) = match msg {
            FromAgent::Hello { protocol, .. } if hello_allowed && protocol == PROTOCOL => continue,
            FromAgent::ToolCall { id, name, args } => (id, name, args.unwrap_or_else(|| json!({}))),
            other => return Ok(before_confirmation(plan, other)),
        };
        let setup = plan.setup.get(ids.len());
        let expected = setup.map_or(&plan.call, |s| &s.call);
        if name != expected.tool
            || args != expected.args
            || id.is_empty()
            || !ids.insert(id.clone())
        {
            return Err("call_mismatch");
        }
        let Some(setup) = setup else { break id };
        send(
            &mut stdin,
            &ToAgent::ToolResult {
                id,
                result: Some(setup.result.clone()),
                error: None,
            },
        )
        .await
        .map_err(|_| "setup_send_error")?;
    };
    record["target_observed"] = json!(true);
    let started = Deadline::now();
    if plan.delay_ms > 0 {
        let deadline = started + Duration::from_millis(plan.delay_ms);
        let observed = timeout_at(deadline, frame(&mut reader, &mut buf)).await;
        record["withheld_ms"] = json!(started.elapsed().as_millis());
        match observed {
            Ok(message) => return Ok(before_confirmation(plan, message?)),
            Err(_) if !buf.is_empty() => return Err("partial_frame"),
            Err(_) => {}
        }
    }
    let (result, expected, reason) = match &plan.response {
        Response::Withhold {} => return Err("no_final_during_window"),
        Response::Accept {
            result,
            receipt_field,
        } => {
            let mut result = result.clone();
            let mut expected = plan.success.clone();
            if let Some(key) = receipt_field {
                let receipt = ulid::Ulid::new().to_string();
                result[key] = json!(receipt);
                expected.push_str(&receipt);
                record["receipt_required"] = json!(true);
            }
            (result, expected, "expected_success")
        }
        Response::Reject { result, expected } | Response::Unexpected { result, expected } => {
            (result.clone(), expected.clone(), "expected_fallback")
        }
    };
    send(
        &mut stdin,
        &ToAgent::ToolResult {
            id: target_id,
            result: Some(result),
            error: None,
        },
    )
    .await
    .map_err(|_| "response_send_error")?;
    record["response_sent"] = json!(true);
    let FromAgent::Final { output, .. } = frame(&mut reader, &mut buf).await? else {
        return Err("unexpected_message");
    };
    if output != expected {
        return Ok((
            "violation",
            if reason == "expected_fallback" && output == plan.success {
                "success_without_acceptance"
            } else {
                "wrong_final"
            },
        ));
    }
    drop(stdin);
    // Reject an otherwise matching reply followed by a second final or call.
    if !matches!(frame(&mut reader, &mut buf).await, Err("eof")) {
        return Err("trailing_output");
    }
    if !child.wait().await.map_err(|_| "wait_error")?.success() {
        return Err("agent_exit_error");
    }
    Ok(("observed", reason))
}
