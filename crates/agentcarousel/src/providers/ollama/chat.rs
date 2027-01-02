//! Native non-streaming Ollama chat. Keep each conversation tied to one pin.
use super::*;
use crate::runtime::contracts::*;
use crate::runtime::observations::Selection;

#[derive(Deserialize)]
struct Envelope {
    model: String,
    message: Message,
    done: bool,
    done_reason: Option<String>,
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
    total_duration: Option<u64>,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
    #[serde(default)]
    tool_calls: Vec<Call>,
}
#[derive(Deserialize)]
struct Call {
    function: Function,
}
#[derive(Deserialize)]
struct Function {
    name: String,
    arguments: Value,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub elapsed_ns: Option<u64>,
    pub reason: Option<String>,
}

fn native_message(m: &ChatMessage) -> Value {
    match m {
        ChatMessage::System(text) => json!({"role":"system","content":text}),
        ChatMessage::User(text) => json!({"role":"user","content":text}),
        ChatMessage::Assistant(a) => {
            let calls=a.requests.iter().enumerate().map(|(idx,r)|json!({"function":{"index":idx,"name":r.name,"arguments":r.arguments}})).collect::<Vec<_>>();
            let mut value = json!({"role":"assistant","content":a.text});
            if !calls.is_empty() {
                value["tool_calls"] = Value::Array(calls)
            }
            value
        }
        ChatMessage::Tool { name, output, .. } => {
            let value = match output {
                Ok(v) => v.clone(),
                Err(e) => json!({"error":e}),
            };
            json!({"role":"tool","tool_name":name,"content":value.to_string()})
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Exchange {
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub answer: Option<AssistantTurn>,
}

pub(crate) struct Chat<'a> {
    pub exchanges: Vec<Exchange>,
    pub server: &'a Ollama,
    pub checked: &'a CheckedModel,
    pub usage: Vec<Usage>,
    pub select: bool,
    pub stage: &'static str,
}
impl<'a> Chat<'a> {
    pub fn new(server: &'a Ollama, checked: &'a CheckedModel, select: bool) -> Self {
        Self {
            server,
            checked,
            usage: Vec::new(),
            exchanges: vec![],
            select,
            stage: "runtime",
        }
    }
    pub fn body(&self, request: &ModelRequest<'_>, format: Option<&Value>) -> Result<Value, Error> {
        if !request.tools.is_empty() && !self.checked.tools {
            return Err(Error::Tools);
        }
        if request.messages.is_empty() || request.messages.len() > 128 || request.tools.len() > 64 {
            return Err(Error::Invalid);
        }
        let messages: Vec<_> = request.messages.iter().map(native_message).collect();
        let mut body = json!({"model":self.checked.pin.id,"stream":false,"messages":messages,"options":self.checked.options});
        if self.checked.thinking || format.is_some() {
            body["think"] = json!(false)
        }
        if let Some(schema) = format {
            body["format"] = schema.clone()
        }
        if !request.tools.is_empty() {
            body["tools"] = Value::Array(
                request
                    .tools
                    .iter()
                    .map(|t| json!({"type":"function","function":t}))
                    .collect(),
            );
        }
        if serde_json::to_vec(&body).map_err(|_| Error::Invalid)?.len() > CATALOG_LIMIT {
            return Err(Error::TooLarge);
        }
        Ok(body)
    }
    pub(crate) async fn send(&mut self, body: Value) -> Result<AssistantTurn, Error> {
        let pin = &self.checked.pin;
        self.server.verify_pin(pin).await?;
        if std::env::var_os("AGC_OLLAMA_EXCLUSIVE").is_some() {
            self.server.check_resident(pin).await?;
        }
        let mut measurement = crate::reporters::inference::Call::start(
            self.stage,
            self.server.server.as_str(),
            &body,
            Some(&pin.digest),
        );
        let bytes = self
            .server
            .request_bytes("/api/chat", Some(body), 1048576)
            .await
            .inspect_err(|_| measurement.finish("failed"))?;
        measurement.finish("invalid");
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            measurement.response(&value, false);
        }
        let response: Envelope = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        self.server
            .verify_pin(pin)
            .await
            .inspect_err(|_| measurement.catalog_postflight(false))?;
        measurement.catalog_postflight(true);
        if response.model != pin.id {
            return Err(Error::Changed);
        }
        let m = response.message;
        if !response.done
            || response
                .done_reason
                .as_deref()
                .is_some_and(|r| r != "stop" && r != "tool_calls")
            || m.role != "assistant"
            || m.tool_calls.len() > 32
            || (m.content.trim().is_empty() && m.tool_calls.is_empty())
        {
            return Err(Error::Invalid);
        }
        let mut requests = Vec::new();
        for (index, call) in m.tool_calls.into_iter().enumerate() {
            let Function { name, arguments } = call.function;
            if name.trim().is_empty()
                || name.len() > 128
                || name.chars().any(char::is_control)
                || !arguments.is_object()
            {
                return Err(Error::Invalid);
            }
            requests.push(ToolRequest {
                id: format!("call/{}/{}", self.usage.len() + 1, index + 1),
                name,
                arguments,
            });
        }
        measurement.finish("response");
        self.usage.push(Usage {
            input: response.prompt_eval_count,
            output: response.eval_count,
            elapsed_ns: response.total_duration,
            reason: response.done_reason,
        });
        Ok(AssistantTurn {
            text: m.content,
            requests,
        })
    }
    pub async fn structured(
        &mut self,
        req: &ModelRequest<'_>,
        schema: &Value,
    ) -> Result<Value, Error> {
        let turn = self.send(self.body(req, Some(schema))?).await?;
        if !turn.requests.is_empty() {
            return Err(Error::Invalid);
        }
        let v: Value = serde_json::from_str(&turn.text).map_err(|_| Error::Invalid)?;
        if !jsonschema::validator_for(schema)
            .map_err(|_| Error::Invalid)?
            .is_valid(&v)
        {
            return Err(Error::Invalid);
        }
        Ok(v)
    }
}

impl ModelProvider for &mut Chat<'_> {
    type Metadata = Option<Selection>;
    async fn exchange(
        &mut self,
        request: &ModelRequest<'_>,
    ) -> Result<(AssistantTurn, Self::Metadata), String> {
        self.exchanges.push(Exchange {
            messages: request.messages.to_vec(),
            tools: request.tools.to_vec(),
            answer: None,
        });
        let index = self.exchanges.len() - 1;
        if self.select {
            self.select = false;
            let schema = json!({"type":"object","properties":{"skill":{"type":["string","null"]}},"required":["skill"],"additionalProperties":false});
            let value = self
                .structured(request, &schema)
                .await
                .map_err(|e| e.to_string())?;
            let choice = value["skill"].as_str().map_or(Selection::Declined, |name| {
                Selection::Selected(name.to_string())
            });
            let answer = AssistantTurn {
                text: value.to_string(),
                requests: vec![],
            };
            self.exchanges[index].answer = Some(answer.clone());
            return Ok((answer, Some(choice)));
        }
        let body = self.body(request, None).map_err(|e| e.to_string())?;
        let reply = self.send(body).await.map_err(|e| e.to_string())?;
        if request.tools.is_empty() && !reply.requests.is_empty() && !self.checked.tools {
            return Err(Error::Tools.to_string());
        }
        self.exchanges[index].answer = Some(reply.clone());
        Ok((reply, None))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Server;
    fn model() -> CheckedModel {
        CheckedModel {
            pin: Pin {
                id: "example:7".into(),
                digest: format!("sha256:{}", "a".repeat(64)),
            },
            tools: true,
            thinking: false,
            context_limit: None,
            defaults: Settings::default(),
            options: Settings {
                num_predict: Some(128),
                ..Default::default()
            },
        }
    }
    #[tokio::test]
    async fn changed_catalog_after_chat() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut server = Server::new_async().await;
        let replied = std::sync::Arc::new(AtomicBool::new(false));
        let flag = replied.clone();
        let tags = server
            .mock("GET", "/api/tags")
            .with_body_from_request(move |_| {
                let hex = if flag.load(Ordering::SeqCst) {
                    "b"
                } else {
                    "a"
                };
                json!({"models":[{"name":"example:7","digest":hex.repeat(64)}]})
                    .to_string()
                    .into_bytes()
            })
            .expect(2)
            .create_async()
            .await;
        let post = server.mock("POST", "/api/chat").with_body_from_request(move |_| {
            replied.store(true, Ordering::SeqCst);
            json!({"model":"example:7","done":true,"message":{"role":"assistant","content":"ok"},"eval_count":3}).to_string().into_bytes()
        }).expect(1).create_async().await;
        let api = Ollama::new(&server.url(), Duration::from_secs(3)).unwrap();
        let checked = model();
        let mut session = Chat::new(&api, &checked, false);
        assert!(matches!(
            session.send(json!({"model":"example:7"})).await,
            Err(Error::Changed)
        ));
        tags.assert_async().await;
        post.assert_async().await;
    }

    #[tokio::test]
    async fn native_parallel_calls_and_tool_history() {
        let mut server = Server::new_async().await;
        let tags = server
            .mock("GET", "/api/tags")
            .with_body(json!({"models":[{"name":"example:7","digest":"a".repeat(64)}]}).to_string())
            .expect(2)
            .create_async()
            .await;
        let response = json!({"done":true,"done_reason":"stop","model":"example:7","message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"run","arguments":{"n":1}}},{"function":{"name":"run","arguments":{"n":2}}}]},"eval_count":7});
        let post = server
            .mock("POST", "/api/chat")
            .match_body(mockito::Matcher::PartialJson(
                json!({"stream":false,"model":"example:7"}),
            ))
            .with_body(response.to_string())
            .create_async()
            .await;
        let api = Ollama::new(&server.url(), Duration::from_secs(3)).unwrap();
        let checked = model();
        let mut session = Chat::new(&api, &checked, false);
        let messages = [
            ChatMessage::System("start".into()),
            ChatMessage::User("test".into()),
        ];
        let tools = [ToolDefinition {
            name: "run".into(),
            description: "test".into(),
            parameters: json!({"type":"object"}),
        }];
        let (turn, _) = (&mut session)
            .exchange(&ModelRequest {
                messages: &messages,
                tools: &tools,
            })
            .await
            .unwrap();
        assert_eq!(turn.requests.len(), 2);
        assert_ne!(turn.requests[0].id, turn.requests[1].id);
        assert_eq!(session.usage[0].output, Some(7));
        let call = native_message(&ChatMessage::Assistant(turn));
        assert_eq!(call["tool_calls"][1]["function"]["arguments"]["n"], 2);
        let tool = native_message(&ChatMessage::Tool {
            id: "call/1/2".into(),
            name: "run".into(),
            output: Err("denied".into()),
        });
        assert_eq!(tool["tool_name"], "run");
        assert!(tool["content"].as_str().unwrap().contains("denied"));
        tags.assert_async().await;
        post.assert_async().await;
    }
    #[tokio::test]
    async fn structured_rejects_prefaces_and_truncated_replies() {
        let mut server = Server::new_async().await;
        let _tags = server
            .mock("GET", "/api/tags")
            .with_body(json!({"models":[{"name":"example:7","digest":"a".repeat(64)}]}).to_string())
            .expect(6)
            .create_async()
            .await;
        let checked = model();
        let api = Ollama::new(&server.url(), Duration::from_secs(3)).unwrap();
        let mut chat = Chat::new(&api, &checked, false);
        for (text, done, ok) in [
            ("Here: {}", true, false),
            ("{}", false, false),
            ("{}", true, true),
        ] {
            let post=server.mock("POST","/api/chat").with_body(json!({"done":done,"model":"example:7","message":{"role":"assistant","content":text}}).to_string()).create_async().await;
            let reply = chat
                .structured(
                    &ModelRequest {
                        messages: &[ChatMessage::User("go".into())],
                        tools: &[],
                    },
                    &json!({"type":"object"}),
                )
                .await;
            assert_eq!(reply.is_ok(), ok);
            post.remove_async().await;
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn exclusive_client_refuses_foreign_residency() {
    let mut mock = mockito::Server::new_async().await;
    let api = Ollama::new(&mock.url(), std::time::Duration::from_secs(2)).unwrap();
    let pin = Pin {
        id: "example:7".into(),
        digest: format!("sha256:{}", "a".repeat(64)),
    };
    let current = json!({"name":pin.id,"digest":pin.digest});
    for (models, valid) in [
        (json!([]), true),
        (json!([current]), true),
        (json!([current, current]), false),
        (json!([{"name":"other:7","digest":pin.digest}]), false),
    ] {
        let response = mock
            .mock("GET", "/api/ps")
            .with_body(json!({"models":models}).to_string())
            .expect(1)
            .create_async()
            .await;
        assert_eq!(api.check_resident(&pin).await.is_ok(), valid);
        response.assert_async().await;
    }
}
