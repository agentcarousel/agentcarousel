//! Compatibility for custom model endpoints used by generation and judging.
use crate::core::tls::{self, Policy};
use crate::reporters::inference::Call;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Include this policy in approvals when a local Ollama chat role is active.
pub(crate) const CHAT_POLICY: &str = "Ollama chat uses role messages and think=false";

/// The Ollama chat protocol requests a final answer within the token budget.
/// Custom servers keep their own thinking defaults.
pub(crate) fn request_body(
    endpoint: &str,
    model: Option<&str>,
    ollama: bool,
    max_tokens: Option<u32>,
    messages: Value,
    generate_prompt: impl FnOnce() -> String,
) -> Value {
    let is_generate = endpoint.contains("/api/generate");
    let is_chat = endpoint.contains("/api/chat");
    let mut body = if is_generate {
        json!({ "prompt": generate_prompt(), "stream": false, "think": false })
    } else {
        json!({ "messages": messages })
    };
    if let Some(model) = model {
        body["model"] = json!(model);
    }
    if ollama && is_chat {
        body["think"] = json!(false);
    }
    if is_generate || is_chat {
        body["keep_alive"] = json!("10m");
        body["stream"] = json!(ollama && super::live_view::approved());
        if let Some(tokens) = max_tokens {
            body["options"] = json!({ "num_predict": tokens });
        }
    } else if let Some(tokens) = max_tokens {
        body["max_tokens"] = json!(tokens);
    }
    body
}

#[derive(Debug)]
pub(crate) enum CustomError {
    Connection(String),
    TlsPolicy(String),
    Unavailable(String),
    InvalidOutput(String),
}

pub(crate) async fn generate(
    client: &reqwest::Client,
    endpoint: &str,
    body: &Value,
    timeout: Duration,
) -> Result<String, CustomError> {
    let mut call = Call::start("generator", endpoint, body, None);
    let mut stream = super::live_view::Stream::start("generator", body);
    let result = async {
        let mut response = client
            .post(endpoint)
            .timeout(timeout)
            .json(body)
            .send()
            .await
            .map_err(request_error)?;
        check_status(response.status())?;
        check_size(response.content_length())?;
        let mut bytes = Vec::new();
        let mut total = 0;
        while let Some(chunk) = response.chunk().await.map_err(request_error)? {
            total += chunk.len();
            check_size(Some(total as u64))?;
            match &mut stream {
                Some(s) => s.push(&chunk)?,
                None => bytes.extend_from_slice(&chunk),
            }
        }
        if let Some(s) = stream {
            return s.finish(&mut call);
        }
        parse_output(&bytes, &mut call)
    }
    .await;
    if let Err(err) = &result {
        call.finish(if matches!(err, CustomError::InvalidOutput(_)) {
            "invalid"
        } else {
            "failed"
        });
    }
    result
}

pub(crate) fn judge(
    endpoint: &str,
    body: &Value,
    timeout: Duration,
) -> Result<String, CustomError> {
    let client = tls::blocking_client_builder(Policy::RequirePq)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
        .map_err(request_error)?;
    let mut call = Call::start("judge", endpoint, body, None);
    let stream = super::live_view::Stream::start("judge", body);
    let result = (|| {
        let mut response = client
            .post(endpoint)
            .json(body)
            .send()
            .map_err(request_error)?;
        check_status(response.status())?;
        check_size(response.content_length())?;
        if let Some(mut s) = stream {
            let mut buf = [0; 8192];
            let mut total = 0;
            loop {
                let n = response
                    .read(&mut buf)
                    .map_err(|_| CustomError::InvalidOutput("Ollama stream read failed".into()))?;
                if n == 0 {
                    return s.finish(&mut call);
                }
                total += n;
                check_size(Some(total as u64))?;
                s.push(&buf[..n])?;
            }
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CustomError::InvalidOutput("custom model response read failed".into()))?;
        check_size(Some(bytes.len() as u64))?;
        parse_output(&bytes, &mut call)
    })();
    if let Err(err) = &result {
        call.finish(if matches!(err, CustomError::InvalidOutput(_)) {
            "invalid"
        } else {
            "failed"
        });
    }
    result
}

fn check_size(size: Option<u64>) -> Result<(), CustomError> {
    if size.is_some_and(|size| size > MAX_RESPONSE_BYTES as u64) {
        return Err(CustomError::InvalidOutput(
            "custom model response exceeded 16 MiB".into(),
        ));
    }
    Ok(())
}

fn check_status(status: reqwest::StatusCode) -> Result<(), CustomError> {
    if status.is_success() {
        Ok(())
    } else {
        Err(CustomError::Unavailable(format!(
            "custom model endpoint returned HTTP {}",
            status.as_u16()
        )))
    }
}

fn request_error(error: reqwest::Error) -> CustomError {
    if tls::is_pq_handshake_failure(&error) {
        return CustomError::TlsPolicy(
            "custom model TLS handshake requires post-quantum key exchange. See --allow-classical-tls.".into(),
        );
    }
    let message = if error.is_connect() {
        "custom model connection failed; check that the model server is reachable"
    } else if error.is_timeout() {
        "custom model request timed out"
    } else {
        "custom model request failed"
    };
    CustomError::Connection(message.into())
}

fn parse_output(bytes: &[u8], call: &mut Call) -> Result<String, CustomError> {
    let json: Value = serde_json::from_slice(bytes)
        .map_err(|_| CustomError::InvalidOutput("malformed custom model response".into()))?;
    let output = json["choices"][0]["message"]["content"]
        .as_str()
        .or_else(|| json["message"]["content"].as_str())
        .or_else(|| json["response"].as_str())
        .or_else(|| json["output"].as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            CustomError::InvalidOutput("custom model response is missing output".into())
        });
    call.response(&json, output.as_ref().is_ok_and(|s| !s.trim().is_empty()));
    output
}
