use assert_cmd::Command;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn agc(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("agc").unwrap();
    cmd.current_dir(dir)
        .env("CI", "1")
        .env_remove("AGC_TRUSTED_TARGET_SHA256")
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("test.db"));
    cmd
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let result = agc(dir).args(args).assert().success();
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}

fn setup(root: &Path) {
    let dir = root.join("demo");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), "Project policy").unwrap();
    let args = ["init", "--dir", "demo", "--skill", "SKILL.md"];
    ok(root, &[&args[..], &["--dry-run"]].concat());
    assert!(!dir.join(".agc").exists());
    ok(root, &[&args[..], &["--yes"]].concat());
    fs::write(
        dir.join(".agc/fixtures/cases.yaml"),
        r#"schema_version: 1
skill_or_agent: demo
cases:
- id: demo/check
  input:
    messages:
    - role: user
      content: hello
  expected:
    output:
    - kind: equals
      value: done
"#,
    )
    .unwrap();
    fs::write(
        dir.join(".agc/mocks/responses.json"),
        r#"[{"tool":"agent_response","args_match":{"case_id":"demo/check"},"response":"done"}]"#,
    )
    .unwrap();
}

#[test]
fn portable_replay_and_prompt_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    let dir = root.join("demo");
    fs::write(root.join("agentcarousel.toml"), "bad config!").unwrap();
    let direct = ok(root, &["eval", "demo"]);
    let nested = ok(&dir.join(".agc/fixtures"), &["eval"]);
    let local = ok(&dir, &["test"]);
    let doctor = ok(&dir, &["doctor", "--json"]);
    assert!(doctor
        .to_string()
        .contains("Skill instructions in SKILL.md"));
    for run in [&direct, &local, &nested] {
        assert_eq!(run["data"]["subject"], direct["data"]["subject"]);
        assert_eq!(run["data"]["subject"]["system_prompt"]["path"], "SKILL.md");
        assert_eq!(run["data"]["cases"][0]["status"], "passed");
        assert!(!run.to_string().contains("Project policy"));
    }
    fs::rename(dir.join(".agc/mocks"), root.join("alternate")).unwrap();
    ok(root, &["eval", "demo", "--mock-dir", "alternate"]);
    agc(root).args(["eval", "demo", "demo"]).assert().failure();
    agc(root)
        .args(["eval", "demo", "--target", "local"])
        .assert()
        .failure();
    fs::write(
        dir.join(".agc/project.toml"),
        "version = 1\ninstructions = '../secret'",
    )
    .unwrap();
    agc(root).args(["eval", "demo"]).assert().failure();
}

#[test]
fn live_generation_uses_the_recorded_file_and_respects_inline_system_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    let mut server = mockito::Server::new();
    for system in ["Project policy", "Inline policy"] {
        if system == "Inline policy" {
            let path = root.join("demo/.agc/fixtures/cases.yaml");
            let yaml = fs::read_to_string(&path).unwrap().replace(
                "    - role: user",
                "    - role: system\n      content: Inline policy\n    - role: user",
            );
            fs::write(path, yaml).unwrap();
        }
        let mock = server.mock("POST","/api/chat")
            .match_body(mockito::Matcher::PartialJson(json!({"messages":[{"role":"system","content":system},{"role":"user","content":"hello"}]})))
            .with_body(r#"{"message":{"content":"done"}}"#).create();
        let run = ok(
            root,
            &[
                "eval",
                "demo",
                "--execution-mode",
                "live",
                "--model",
                "ollama/test",
                "--generator-endpoint",
                &format!("{}/api/chat", server.url()),
            ],
        );
        mock.assert();
        assert_eq!(
            run["data"]["subject"]["system_prompt"].is_object(),
            system == "Project policy"
        );
        assert!(!run.to_string().contains("Project policy"));
    }
}

#[test]
fn a_project_bundle_contains_only_listed_inputs_and_detects_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("demo/.agc/bundle.manifest.json"),r#"{"fixtures":[{"path":"SKILL.md"},{"path":".agc/project.toml"},{"path":".agc/fixtures/cases.yaml"}],"mocks":[{"path":".agc/mocks/responses.json"}]}"#).unwrap();
    fs::write(root.join("demo/.env"), "private").unwrap();
    ok(root, &["bundle", "pack", "demo", "--out", "demo.tar.gz"]);
    ok(root, &["bundle", "verify", "demo.tar.gz"]);
    let archive = fs::File::open(root.join("demo.tar.gz")).unwrap();
    let copy = root.join("copy");
    tar::Archive::new(flate2::read::GzDecoder::new(archive))
        .unpack(&copy)
        .unwrap();
    assert!(!copy.join(".env").exists());
    ok(root, &["eval", "copy"]);
    fs::write(copy.join("SKILL.md"), "changed").unwrap();
    agc(root)
        .args(["bundle", "verify", "copy"])
        .assert()
        .failure();
}

#[test]
fn a_project_path_does_not_grant_trust() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("agent");
    fs::create_dir(&dir).unwrap();
    ok(&dir, &["init", "--framework", "http", "--starter", "--yes"]);
    let rejected = agc(tmp.path())
        .args(["eval", "agent", "--target", "local"])
        .assert()
        .failure();
    assert!(String::from_utf8_lossy(&rejected.get_output().stderr).contains("Untrusted"));
}

#[test]
fn empty_suites_and_parent_directories_do_not_report_a_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    for command in ["eval", "test"] {
        agc(root).args([command, "."]).assert().code(5);
    }
    fs::remove_file(root.join("demo/.agc/fixtures/cases.yaml")).unwrap();
    agc(root).args(["eval", "demo"]).assert().code(5);
}

#[test]
fn project_golden_paths_start_at_the_project_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    let dir = root.join("demo/.agc");
    fs::create_dir(dir.join("golden")).unwrap();
    fs::write(dir.join("golden/result.txt"), "done").unwrap();
    let path = dir.join("fixtures/cases.yaml");
    let yaml = fs::read_to_string(&path).unwrap().replace("  expected:", "  evaluator_config:\n    evaluator: golden\n    golden_path: .agc/golden/result.txt\n  expected:");
    fs::write(path, yaml).unwrap();
    let run = ok(root, &["eval", "demo", "--evaluator", "golden"]);
    assert_eq!(
        run["data"]["subject"]["golden_files"][0]["path"],
        ".agc/golden/result.txt"
    );
}
