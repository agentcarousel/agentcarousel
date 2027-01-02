//! Mock `error` stubs on runs without an agent adapter, where agc synthesizes the expected
//! tool calls and answers them from mocks.

use assert_cmd::Command;
use serde_json::{json, Value};
use std::fs;

const FIXTURE: &str = r#"schema_version: 1
skill_or_agent: refunds
cases:
  - id: refunds/lookup-fails
    input:
      messages:
        - role: user
          content: "Where is order 7?"
    expected:
      tool_sequence:
        - tool: lookup_order
          args_match: { id: 7 }
          order: strict
  - id: refunds/no-answer
    input:
      messages:
        - role: user
          content: "Hello"
    expected:
      output:
        - kind: contains
          value: "Hi"
"#;

const MOCKS: &str = r#"[
  {"tool": "lookup_order", "args_match": {"id": 7}, "error": "order service down"},
  {"tool": "agent_response", "args_match": {"case_id": "refunds/lookup-fails"},
   "response": "The order service is down."},
  {"tool": "agent_response", "args_match": {"case_id": "refunds/no-answer"},
   "error": "model overloaded"}
]"#;

fn run(dir: &std::path::Path) -> Value {
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir)
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("history.db"))
        .env_remove("agentcarousel_MOCK_STRICT")
        .args([
            "run",
            "--offline",
            "cases.yaml",
            "--mock-dir",
            "mocks",
            "--json",
        ])
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
        panic!(
            "eval json ({err}): stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    envelope["data"].clone()
}

fn case<'a>(run: &'a Value, id: &str) -> &'a Value {
    run["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case_id"] == id)
        .unwrap_or_else(|| panic!("case {id} missing: {run}"))
}

#[test]
fn error_stubs_answer_synthesized_tool_calls_and_agent_responses() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("cases.yaml"), FIXTURE).unwrap();
    fs::create_dir_all(dir.path().join("mocks")).unwrap();
    fs::write(dir.path().join("mocks/refunds.json"), MOCKS).unwrap();
    let run = run(dir.path());

    let lookup = case(&run, "refunds/lookup-fails");
    let result = lookup["trace"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "tool_result")
        .unwrap_or_else(|| panic!("no tool_result: {lookup}"));
    assert_eq!(result["source"], "mock");
    assert_eq!(result["result"], json!({"error": "order service down"}));
    assert_eq!(
        lookup["trace"]["final_output"],
        "The order service is down."
    );

    let no_answer = case(&run, "refunds/no-answer");
    assert_eq!(no_answer["status"], "error", "{no_answer}");
    assert!(
        no_answer["error"]
            .as_str()
            .unwrap()
            .contains("agent_response mock returned an error: model overloaded"),
        "{no_answer}"
    );
}

#[test]
fn invalid_stub_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("cases.yaml"), FIXTURE).unwrap();
    fs::create_dir_all(dir.path().join("mocks")).unwrap();
    fs::write(
        dir.path().join("mocks/refunds.json"),
        r#"[{"tool": "lookup_order", "response": {}, "error": "x"}]"#,
    )
    .unwrap();
    let engine = agentcarousel::embed::MockEngine::load_dir(&dir.path().join("mocks"));
    let err = engine.unwrap_err().to_string();
    assert!(err.contains("has both `response` and `error`"), "{err}");
}
