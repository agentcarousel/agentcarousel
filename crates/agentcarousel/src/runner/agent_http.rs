//! Turn-based HTTP transport for agc-agent/1.
use super::agent_adapter::{
    parse_message, start_message, AdapterOutcome, FromAgent, ProtocolState,
};
use crate::core::tls::{self, Policy};
use agentcarousel_core::Case;
use reqwest::{
    header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE},
    redirect, Client, Response, Url,
};
use serde_json::Value;

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const INVOCATION_HEADER: &str = "agc-invocation-id";

/// An exact destination and optional bearer credential selected by the runner.
#[derive(Debug, Clone)]
pub struct HttpAgentConfig {
    endpoint: Url,
    authorization: Option<HeaderValue>,
    client: Client,
}

impl HttpAgentConfig {
    /// Resolve the bearer header from the runner environment before loading any case overrides.
    pub fn new(
        endpoint: &str,
        token_env: Option<&str>,
        allow_loopback_http: bool,
    ) -> Result<Self, String> {
        let endpoint = Url::parse(endpoint).map_err(|_| "invalid HTTP agent URL")?;
        if endpoint.host().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(
                "HTTP agent URL requires a host and forbids userinfo, query and fragment".into(),
            );
        }
        let loopback = endpoint.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if endpoint.scheme() != "https"
            && !(endpoint.scheme() == "http" && allow_loopback_http && loopback)
        {
            return Err(
                "HTTP agent URL requires HTTPS or explicitly permitted loopback HTTP".into(),
            );
        }

        let authorization = token_env
            .map(|name| {
                if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err("HTTP agent token reference must be an environment variable name");
                }
                let token = std::env::var(name).map_err(|_| "HTTP agent token is missing")?;
                if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
                    return Err("HTTP agent token must be nonempty and contain visible ASCII only");
                }
                let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
                    .map_err(|_| "invalid HTTP agent token")?;
                header.set_sensitive(true);
                Ok(header)
            })
            .transpose()?;

        let client = tls::client_builder(Policy::RequirePq)
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .map_err(|_| "failed to initialize HTTP agent client")?;
        Ok(Self {
            endpoint,
            authorization,
            client,
        })
    }

    pub(crate) fn endpoint(&self) -> &str {
        self.endpoint.as_str()
    }

    pub(super) async fn run_case(
        &self,
        case: &Case,
        mut state: ProtocolState<'_>,
    ) -> AdapterOutcome {
        let invocation = ulid::Ulid::new().to_string();
        let mut request = start_message(case);
        let mut remaining = MAX_RESPONSE_BYTES;
        loop {
            let mut post = self
                .client
                .post(self.endpoint.clone())
                .header(ACCEPT, "application/json")
                .header(INVOCATION_HEADER, &invocation)
                .json(&request);
            if let Some(authorization) = &self.authorization {
                post = post.header(AUTHORIZATION, authorization.clone());
            }
            let turn = match post.send().await {
                Ok(response) if response.status().is_redirection() => {
                    state.outcome.error = Some("HTTP agent redirects are forbidden".into());
                    break;
                }
                Ok(response) if !response.status().is_success() => {
                    state.outcome.error = Some(format!(
                        "HTTP agent returned HTTP {}",
                        response.status().as_u16()
                    ));
                    break;
                }
                Ok(response) => read_turn(response, &mut remaining).await,
                Err(err) if tls::is_pq_handshake_failure(&err) => Err(
                    "HTTP agent TLS handshake requires post-quantum key exchange. See --allow-classical-tls.",
                ),
                Err(err) if err.is_connect() => Err("HTTP agent connection failed"),
                Err(_) => Err("HTTP agent request failed before receiving response headers"),
            };
            let (hello, message) = match turn {
                Ok(turn) => turn,
                Err(error) => {
                    state.outcome.error = Some(error.into());
                    break;
                }
            };
            if let Some(hello) = hello {
                if state.accept(hello).is_err() {
                    state.outcome.error = Some("invalid HTTP agent hello".into());
                    break;
                }
            }
            let reported_error = matches!(message, FromAgent::Error { .. });
            match state.accept(message) {
                Ok(Some(reply)) => request = reply,
                Ok(None) => break,
                Err(_) => {
                    state.outcome.error = Some(
                        if reported_error {
                            "HTTP agent reported an error"
                        } else {
                            "HTTP agent tool call rejected by protocol or mock policy"
                        }
                        .into(),
                    );
                    break;
                }
            }
        }

        if let Some(token) = self
            .authorization
            .as_ref()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
        {
            redact_outcome(&mut state.outcome, token);
        }
        state.outcome
    }
}

async fn read_turn(
    mut response: Response,
    remaining: &mut usize,
) -> Result<(Option<FromAgent>, FromAgent), &'static str> {
    if !response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err("HTTP agent response requires application/json");
    }

    const OVERSIZED: &str = "HTTP agent responses exceeded the 16 MiB case limit";
    if response
        .content_length()
        .is_some_and(|size| size > *remaining as u64)
    {
        return Err(OVERSIZED);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "HTTP agent response body was incomplete")?
    {
        *remaining = remaining.checked_sub(chunk.len()).ok_or(OVERSIZED)?;
        body.extend_from_slice(&chunk);
    }
    let parts: Vec<Value> =
        serde_json::from_slice(&body).map_err(|_| "malformed HTTP agent response")?;
    let mut hello = None;
    let mut terminal = None;
    for part in parts {
        let Some(message) = parse_message(part).map_err(|_| "invalid HTTP agent message")? else {
            continue;
        };
        match message {
            FromAgent::Hello { .. } if hello.is_none() && terminal.is_none() => {
                hello = Some(message);
            }
            FromAgent::ToolCall { .. } | FromAgent::Final { .. } | FromAgent::Error { .. }
                if terminal.is_none() =>
            {
                terminal = Some(message);
            }
            _ => return Err("unexpected message in HTTP agent response"),
        }
    }
    terminal
        .map(|message| (hello, message))
        .ok_or("incomplete HTTP agent response")
}

fn redact_outcome(outcome: &mut AdapterOutcome, token: &str) {
    fn redact_text(text: &mut String, token: &str) -> bool {
        if text.contains(token) {
            *text = text.replace(token, "[REDACTED]");
            true
        } else {
            false
        }
    }

    fn redact_value(value: &mut Value, token: &str) -> bool {
        let mut redacted = false;
        match value {
            Value::String(text) => redacted = redact_text(text, token),
            Value::Array(items) => {
                for item in items {
                    redacted |= redact_value(item, token);
                }
            }
            Value::Object(entries) => {
                for (mut key, mut item) in std::mem::take(entries) {
                    redacted |= redact_text(&mut key, token);
                    redacted |= redact_value(&mut item, token);
                    entries.insert(key, item);
                }
            }
            _ => {}
        }
        redacted
    }

    if let Some(output) = &mut outcome.final_output {
        outcome.redacted |= redact_text(output, token);
    }
    for step in &mut outcome.steps {
        if let Some(tool) = &mut step.tool {
            outcome.redacted |= redact_text(tool, token);
        }
        for value in [&mut step.args, &mut step.result].into_iter().flatten() {
            outcome.redacted |= redact_value(value, token);
        }
    }
}
