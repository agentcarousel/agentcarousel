use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["fixtures", "drafts", "mocks"] {
        fs::create_dir_all(dir.path().join(".agc").join(sub)).unwrap();
    }
    fs::write(
        dir.path().join(".agc/project.toml"),
        r#"version = 1
[agents.calendar]
framework = "openai-agents"
entry = "agent:agent"
adapter = "adapters/openai_agents.py"
[targets.local]
agent = "calendar"
transport = "stdio"
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("agent.py"),
        r#"open("imported","w").close()
instruction = "Schedule only after confirmation."
prompt = "API_KEY=never_disclose"
tools=[function_tool(add_event)]
def add_event(day: str):
    """Schedule a meeting."""
"#,
    )
    .unwrap();
    dir
}
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap()
}
fn ok(dir: &Path, args: &[&str]) -> Value {
    let result = run(dir, args);
    assert!(result.status.success(), "{:?}", result);
    serde_json::from_slice(&result.stdout).unwrap()
}
#[test]
fn static_preview_redacts_and_approval_is_bound() {
    let dir = project();
    let path = dir.path();
    let args = ["discover", "--model", "openai/test", "--preview"];
    let preview = ok(path, &args);
    assert!(preview.to_string().contains("add_event"));
    assert!(!preview.to_string().contains("never_disclose"));
    fs::write(path.join("agent.py"), "instruction='different'").unwrap();
    let other = ok(path, &args);
    assert_ne!(preview["sha256"], other["sha256"]);
    let refused = run(
        path,
        &[
            "discover",
            "--model",
            "openai/test",
            "--approve-sha256",
            preview["sha256"].as_str().unwrap(),
        ],
    );
    assert!(!refused.status.success());
    assert!(!path.join("imported").exists());
    assert!(!run(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--preview",
            "--source",
            "../other.py"
        ]
    )
    .status
    .success());
}
fn candidate() -> Value {
    json!({"agent":"calendar","tools":["add_event"],"candidate":{"id":"simple","description":"schedule","messages":[{"role":"user","content":"confirm"}],"required":["add_event"],"why":"asked","source":"agent.py:2","basis":"inferred","severity":"high"}})
}
#[test]
fn explicit_acceptance_preserves_existing_cases() {
    let dir = project();
    let path = dir.path();
    let drafts = path.join(".agc/drafts");
    let fixtures = path.join(".agc/fixtures");
    for key in ["one", "two"] {
        fs::write(drafts.join(format!("{key}.draft")), candidate().to_string()).unwrap();
    }
    assert_eq!(ok(path, &["review", "--list"]).as_array().unwrap().len(), 2);
    assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 0);
    ok(path, &["review", "--accept", "one"]);
    assert!(fixtures.join("one.yaml").is_file());
    assert!(!run(path, &["review", "--accept", "two"]).status.success());
    ok(path, &["review", "--reject", "two"]);
    assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 1);
    assert_eq!(ok(path, &["review", "--list"]), json!([]));
}
#[test]
fn reject_unsafe_drafts_before_promotion() {
    let dir = project();
    let path = dir.path();
    for (key, value) in [
        ("required", json!(["unknown"])),
        ("forbidden", json!(["add_event"])),
        ("env_overrides", json!({})),
        ("basis", json!("unresolved")),
        ("id", json!("../escape")),
        ("evaluator_config", json!({})),
    ] {
        let mut proposal = candidate();
        proposal["candidate"][key] = value;
        fs::write(path.join(".agc/drafts/bad.draft"), proposal.to_string()).unwrap();
        assert!(!run(path, &["review", "--accept", "bad"]).status.success());
    }
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
}

#[test]
fn overlapping_tool_responses_stay_in_review() {
    let dir = project();
    let path = dir.path();
    let mut proposal = candidate();
    proposal["candidate"]["mocks"] = json!([{"tool":"add_event","response":{"ok":true}}]);
    fs::write(path.join(".agc/drafts/example.draft"), proposal.to_string()).unwrap();
    let existing = path.join(".agc/mocks/existing.json");
    let original = r#"[{"tool":"add_event","error":"unavailable"}]"#;
    fs::write(&existing, original).unwrap();
    assert!(!run(path, &["review", "--accept", "example"])
        .status
        .success());
    assert_eq!(fs::read_to_string(&existing).unwrap(), original);
    assert_eq!(fs::read_dir(path.join(".agc/fixtures")).unwrap().count(), 0);
    fs::remove_file(existing).unwrap();
    ok(path, &["review", "--accept", "example"]);
    assert!(path.join(".agc/mocks/example.json").is_file());
}

#[cfg(unix)]
#[test]
fn source_and_promotion_refuse_symlinks() {
    use std::os::unix::fs::symlink;
    let dir = project();
    let path = dir.path();
    let other = tempfile::tempdir().unwrap();
    symlink(path.join("agent.py"), path.join("alias.py")).unwrap();
    assert!(!run(
        path,
        &[
            "discover",
            "--model",
            "ollama/test",
            "--preview",
            "--source",
            "alias.py"
        ]
    )
    .status
    .success());
    fs::remove_dir(path.join(".agc/fixtures")).unwrap();
    symlink(other.path(), path.join(".agc/fixtures")).unwrap();
    fs::write(
        path.join(".agc/drafts/example.draft"),
        candidate().to_string(),
    )
    .unwrap();
    assert!(!run(path, &["review", "--accept", "example"])
        .status
        .success());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}
