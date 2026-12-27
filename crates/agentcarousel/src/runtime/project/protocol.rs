//! Alternating, invocation-scoped exchanges. Only AGC can add a captured result.
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{net::IpAddr, time::Duration};

pub(super) const VERSION: &str = "agc-agent/2";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Frame {
    pub protocol: String,
    pub invocation: String,
    pub sequence: u32,
    pub body: Body,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Body {
    Open {
        prompt: String,
        instructions: String,
        tools: Value,
    },
    Ready {
        capabilities: Vec<String>,
    },
    Continue,
    Model {
        system: String,
        user: String,
    },
    Reply {
        text: String,
        calls: Value,
    },
    Tool {
        id: String,
        name: String,
        arguments: Value,
    },
    Result {
        id: String,
        output: Value,
    },
    Final {
        text: String,
    },
    Error {
        message: String,
    },
}
pub(super) struct Channel {
    id: String,
    seq: u32,
    capabilities: Option<Vec<String>>,
    finished: bool,
}
impl Channel {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            seq: 0,
            capabilities: None,
            finished: false,
        }
    }
    pub fn send(&mut self, body: Body) -> Result<Frame, String> {
        if self.finished
            || self.seq >= 128
            || !self.seq.is_multiple_of(2)
            || matches!(body, Body::Open { .. }) != (self.seq == 0)
        {
            return Err("invalid outgoing frame".into());
        }
        self.seq += 1;
        Ok(Frame {
            protocol: VERSION.into(),
            invocation: self.id.clone(),
            sequence: self.seq,
            body,
        })
    }
    pub fn receive(&mut self, f: Frame) -> Result<Body, String> {
        if self.finished
            || f.protocol != VERSION
            || f.invocation != self.id
            || f.sequence != self.seq + 1
            || self.seq.is_multiple_of(2)
        {
            return Err("unexpected invocation or sequence".into());
        }
        self.seq += 1;
        match (&self.capabilities, &f.body) {
            (None, Body::Ready { capabilities }) if capabilities.iter().any(|c| c == "final") => {
                self.capabilities = Some(capabilities.clone());
            }
            (Some(caps), Body::Model { .. }) if caps.iter().any(|c| c == "model") => {}
            (Some(caps), Body::Tool { .. }) if caps.iter().any(|c| c == "tools") => {}
            (Some(_), Body::Final { .. }) => self.finished = true,
            (_, Body::Error { .. }) => {
                self.finished = true;
                return Err("agent returned an error".into());
            }
            _ => return Err("unnegotiated agent operation".into()),
        }
        Ok(f.body)
    }
}
pub(super) struct Loopback {
    client: Client,
    endpoint: Url,
}
impl Loopback {
    pub fn new(raw: &str) -> Result<Self, String> {
        let endpoint = Url::parse(raw).map_err(|_| "invalid HTTP endpoint")?;
        if endpoint.scheme() != "http"
            || raw.contains(['@', '\\'])
            || raw.chars().any(char::is_whitespace)
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint
                .host_str()
                .unwrap_or("")
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|v| v.is_loopback())
        {
            return Err("a literal loopback HTTP address is required".into());
        }
        let client = crate::core::tls::client_builder(crate::core::tls::Policy::RequirePq)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| "cannot configure loopback")?;
        Ok(Self { client, endpoint })
    }
    pub async fn exchange(&self, frame: &Frame) -> Result<Frame, String> {
        let mut r = self
            .client
            .post(self.endpoint.clone())
            .json(&json!(frame))
            .send()
            .await
            .map_err(|_| "agent unavailable")?;
        if r.status() != 200 {
            return Err("HTTP agent refused exchange".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = r.chunk().await.map_err(|_| "agent interrupted")? {
            if bytes.len() + chunk.len() > 1048576 {
                return Err("oversized agent frame".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| "malformed agent frame".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open() -> Body {
        Body::Open {
            prompt: "request".into(),
            instructions: "".into(),
            tools: json!([]),
        }
    }
    #[test]
    fn refuses_foreign_frames_and_unadvertised_tools() {
        let mut channel = Channel::new("one");
        channel.send(open()).unwrap();
        let mut f = Frame {
            protocol: VERSION.into(),
            invocation: "two".into(),
            sequence: 2,
            body: Body::Ready {
                capabilities: vec!["final".into()],
            },
        };
        assert!(channel
            .receive(serde_json::from_value(json!(f)).unwrap())
            .is_err());
        f.invocation = "one".into();
        channel.receive(f).unwrap();
        channel.send(Body::Continue).unwrap();
        assert!(channel
            .receive(Frame {
                protocol: VERSION.into(),
                invocation: "one".into(),
                sequence: 4,
                body: Body::Tool {
                    id: "1".into(),
                    name: "call".into(),
                    arguments: json!({})
                }
            })
            .is_err());
    }
    #[test]
    fn loopback_is_literal_and_credential_free() {
        assert!(Loopback::new("http://127.0.0.1:9191/agent").is_ok());
        for url in [
            "http://example.invalid",
            "https://127.0.0.1",
            "http://user@127.0.0.1",
            "http://127.0.0.1/?token=x",
        ] {
            assert!(Loopback::new(url).is_err())
        }
    }
}
