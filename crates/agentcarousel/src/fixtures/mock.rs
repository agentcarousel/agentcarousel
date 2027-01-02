use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// One entry in a mocks file. A stub answers with exactly one of `response` (the tool's result)
/// or `error` (a tool error message); [`MockEngine::load_dir`] rejects a stub with neither or
/// both.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockStub {
    pub tool: String,
    #[serde(default)]
    pub args_match: Option<Value>,
    /// The tool result. `"response": null` is a present, null result.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub response: Option<Value>,
    /// A tool error message, sent to an agent as `tool_result.error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What a matched stub answers with.
#[derive(Debug, Clone, PartialEq)]
pub enum MockReply {
    Result(Value),
    Error(String),
}

impl MockStub {
    fn reply(&self) -> MockReply {
        match (&self.response, &self.error) {
            (_, Some(message)) => MockReply::Error(message.clone()),
            (Some(value), None) => MockReply::Result(value.clone()),
            (None, None) => MockReply::Result(Value::Null),
        }
    }
}

/// Deserialize a field that is present as `Some`, even when its value is `null`.
fn present<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Error)]
pub enum MockError {
    #[error("failed to read mock file: {0}")]
    ReadError(PathBuf),
    #[error("failed to parse mock file: {0}")]
    ParseError(String),
    #[error("invalid mock in {}: stub {index} (tool '{tool}') {reason}", path.display())]
    InvalidStub {
        path: PathBuf,
        index: usize,
        tool: String,
        reason: &'static str,
    },
}

#[derive(Debug, Default, Clone)]
pub struct MockEngine {
    stubs: Vec<MockStub>,
}

impl MockEngine {
    pub fn load_dir(path: &Path) -> Result<Self, MockError> {
        let mut stubs = Vec::new();
        if !path.exists() {
            return Ok(Self { stubs });
        }

        for entry in fs::read_dir(path).map_err(|_| MockError::ReadError(path.to_path_buf()))? {
            let entry = entry.map_err(|_| MockError::ReadError(path.to_path_buf()))?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let contents =
                fs::read_to_string(&path).map_err(|_| MockError::ReadError(path.clone()))?;
            let mut file_stubs: Vec<MockStub> = serde_json::from_str(&contents)
                .map_err(|err| MockError::ParseError(err.to_string()))?;
            for (index, stub) in file_stubs.iter().enumerate() {
                let reason = match (&stub.response, &stub.error) {
                    (None, None) => "needs `response` or `error`",
                    (Some(_), Some(_)) => "has both `response` and `error`; use one",
                    _ => continue,
                };
                return Err(MockError::InvalidStub {
                    path: path.clone(),
                    index,
                    tool: stub.tool.clone(),
                    reason,
                });
            }
            stubs.append(&mut file_stubs);
        }

        Ok(Self { stubs })
    }

    /// The reply of the first stub matching `tool` and `args`, or `None` on a miss.
    pub fn match_reply(&self, tool: &str, args: &Value) -> Option<MockReply> {
        self.stubs
            .iter()
            .find(|stub| stub.tool == tool && matches_args(stub.args_match.as_ref(), args))
            .map(MockStub::reply)
    }

    /// Multi-pass replay requires exactly one synthetic row for this case
    /// and one-based repetition. A wildcard cannot supply more observations.
    pub(crate) fn indexed(&self, args: &Value) -> Option<MockReply> {
        let mut rows = self
            .stubs
            .iter()
            .filter(|stub| stub.tool == "agent_response" && stub.args_match.as_ref() == Some(args));
        let row = rows.next()?;
        rows.next().is_none().then(|| row.reply())
    }

    pub fn describe_miss(&self, tool: &str, args: &Value) -> String {
        let candidates: Vec<&MockStub> =
            self.stubs.iter().filter(|stub| stub.tool == tool).collect();
        if candidates.is_empty() {
            return format!("no mocks registered for tool '{}'", tool);
        }

        let mut details = Vec::new();
        for stub in candidates {
            let args_match = stub
                .args_match
                .as_ref()
                .map(|value| value.to_string())
                .unwrap_or_else(|| "<any>".to_string());
            details.push(args_match);
        }

        format!(
            "no mock matched for tool '{}' with args {}. candidates: {}",
            tool,
            args,
            details.join(", ")
        )
    }
}

fn matches_args(expected: Option<&Value>, actual: &Value) -> bool {
    match expected {
        None => true,
        Some(expected) => is_subset(expected, actual),
    }
}

fn is_subset(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(expected_map), Value::Object(actual_map)) => {
            expected_map.iter().all(|(key, value)| {
                actual_map
                    .get(key)
                    .map(|actual_value| is_subset(value, actual_value))
                    .unwrap_or(false)
            })
        }
        (Value::Array(expected_arr), Value::Array(actual_arr)) => expected_arr == actual_arr,
        _ => expected == actual,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn load(stubs: &str) -> Result<MockEngine, MockError> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("tools.json"), stubs).unwrap();
        MockEngine::load_dir(dir.path())
    }

    #[test]
    fn error_stub_replies_with_its_message() {
        let engine = load(
            r#"[{"tool": "lookup_order", "args_match": {"id": 7}, "error": "order service down"},
                {"tool": "lookup_order", "response": {"status": "shipped"}}]"#,
        )
        .unwrap();
        assert_eq!(
            engine.match_reply("lookup_order", &json!({"id": 7})),
            Some(MockReply::Error("order service down".into()))
        );
        assert_eq!(
            engine.match_reply("lookup_order", &json!({"id": 8})),
            Some(MockReply::Result(json!({"status": "shipped"})))
        );
        assert_eq!(engine.match_reply("other", &json!({})), None);
    }

    #[test]
    fn null_response_is_a_result() {
        let engine = load(r#"[{"tool": "noop", "response": null}]"#).unwrap();
        assert_eq!(
            engine.match_reply("noop", &json!({})),
            Some(MockReply::Result(Value::Null))
        );
    }

    #[test]
    fn stub_needs_exactly_one_reply() {
        for (stubs, reason) in [
            (r#"[{"tool": "a"}]"#, "needs `response` or `error`"),
            (
                r#"[{"tool": "ok", "response": 1}, {"tool": "a", "response": 1, "error": "x"}]"#,
                "has both",
            ),
        ] {
            let err = load(stubs).unwrap_err().to_string();
            assert!(err.contains("tools.json"), "{err}");
            assert!(err.contains("tool 'a'"), "{err}");
            assert!(err.contains(reason), "{err}");
        }
    }
}
