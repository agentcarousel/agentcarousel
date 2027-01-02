//! Real binary checks for the unified run interface.
use agentcarousel::{
    core::{CaseStatus, FixtureFile, Run},
    fixtures::load_fixture,
};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn invoke(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("CI", "1")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{args:?} {output:?}"))
}

#[test]
fn routing_depends_on_files_and_flags() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".agc/runtime")).unwrap();
    fs::write(root.join(".agc/project.toml"), "").unwrap();
    for runtime in [false, true] {
        if runtime {
            fs::write(root.join(".agc/runtime/config.json"), "{}").unwrap();
        }
        for flags in [
            vec!["--history", "--ci"],
            vec!["--mode", "real", "--history"],
            vec!["--offline", "--history"],
        ] {
            let a = invoke(root, &[&["carousel"][..], &flags].concat(), 2);
            assert_eq!(a, invoke(root, &[&["run"][..], &flags].concat(), 2));
        }
    }
}

#[test]
fn proposed_options_are_not_legacy_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let help = invoke(p, &["run", "--help"], 0);
    assert_eq!(help, invoke(p, &["carousel", "--help"], 0));
    for word in [
        "agc run",
        "agc carousel",
        "--repeat",
        "--offline",
        "--preview",
        "--html",
        "--evidence",
    ] {
        assert!(help["help"].as_str().unwrap().contains(word))
    }
    for old in ["test", "eval"] {
        invoke(p, &[old, "--help"], 2);
    }
    for name in ["carousel", "run"] {
        for option in ["--runs", "--execution-mode", "--replay", "-n"] {
            invoke(p, &[name, option, "3"], 2);
        }
        invoke(p, &[name, "--repeat", "0"], 2);
        invoke(p, &[name, "--filter", "[", "--preview"], 2);
    }
    assert_eq!(fs::read_dir(p).unwrap().count(), 0);
}

#[test]
fn ci_stops_at_untrusted_target() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    invoke(
        root,
        &["init", "--framework", "http", "--starter", "--yes"],
        0,
    );
    for name in ["carousel", "run"] {
        let denied = invoke(root, &[name, "--target", "local", "--ci"], 6);
        assert_eq!(denied["started"], 0);
    }
    assert!(!root.join("history.db").exists());
}

#[test]
fn selected_recordings_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("SKILL.md"), "Greet the user.").unwrap();
    invoke(root, &["init", "--skill", "SKILL.md", "--yes"], 0);
    let file = ".agc/fixtures/cases.yaml";
    let case = |id: &str, tag: &str| {
        json!({
            "id":id, "tags":[tag],
            "input":{"messages":[{"role":"user","content":"Say hello."}]},
            "expected":{"output":[{"kind":"equals","value":"Hello!"}]}
        })
    };
    let suite = json!({"schema_version":1,"skill_or_agent":"demo","cases":[
        case("demo/greeting","smoke"),case("demo/other","slow")
    ]});
    fs::write(root.join(file), suite.to_string()).unwrap();
    fs::write(root.join("cases.json"), suite.to_string()).unwrap();
    let loaded: FixtureFile = load_fixture(&root.join(file)).unwrap();
    assert_eq!(loaded.cases.len(), 2);
    let rejected = invoke(root, &["run", "--offline", "cases.json"], 3);
    assert!(rejected["error"]["message"]
        .as_str()
        .unwrap()
        .contains("unsupported fixture extension"));
    fs::write(
        root.join(".agc/mocks/responses.json"),
        json!([
            {"tool":"agent_response","args_match":{"case_id":"demo/greeting"},"response":"Hello!"},
            {"tool":"agent_response","args_match":{"case_id":"demo/other"},"response":"Hello!"}
        ])
        .to_string(),
    )
    .unwrap();
    for args in [
        &[
            "run",
            file,
            "--offline",
            "--mock-dir",
            ".agc/mocks",
            "--filter",
            "*/greeting",
        ][..],
        &[
            "carousel",
            ".",
            "--offline",
            "--repeat",
            "1",
            "--tag",
            "smoke",
        ],
    ] {
        let result = invoke(root, args, 0);
        let run: Run = serde_json::from_value(result["data"].clone()).unwrap();
        assert_eq!(run.cases.len(), 2);
        for (id, status) in [
            ("demo/greeting", CaseStatus::Passed),
            ("demo/other", CaseStatus::Skipped),
        ] {
            assert!(run
                .cases
                .iter()
                .any(|c| c.case_id.0 == id && c.status == status));
        }
    }
    let replay = invoke(
        root,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "1",
        ],
        0,
    );
    assert_eq!(replay["cases"]["demo/greeting"]["passed"], 1);
    let id = replay["run_id"].as_str().unwrap();
    let report = invoke(root, &["report", "show", id], 0);
    assert_eq!(report["data"]["id"], id);
    let archive = replay["archive"].as_str().unwrap();
    invoke(root, &["verify", archive], 0);
}

#[test]
fn reports_and_replay_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("mocks")).unwrap();
    fs::write(
        root.join("cases.yaml"),
        r#"schema_version: 1
skill_or_agent: hello
cases:
- id: hello/greeting
  input:
    messages: [{role: user, content: Greet}]
  expected:
    output: [{kind: equals, value: Hello}]
"#,
    )
    .unwrap();
    fs::write(root.join("mocks/replies.json"),r#"[{"tool":"agent_response","args_match":{"case_id":"hello/greeting"},"response":"Hello"}]"#).unwrap();
    let mut previous = Value::Null;
    for name in ["carousel", "run"] {
        invoke(root, &[name, "--offline", "cases.yaml", "--repeat", "3"], 2);
        let html = format!("{name}.html");
        let archive = format!("{name}.tar.gz");
        let args = [
            name,
            "cases.yaml",
            "--offline",
            "--html",
            &html,
            "--evidence",
            &archive,
            "--repeat",
            "1",
        ];
        let preview = invoke(root, &[&args[..], &["--preview"]].concat(), 0);
        assert_eq!(preview["started"], 0);
        assert!(!root.join(&html).exists() && !root.join(&archive).exists());
        let actual = invoke(root, &args, 0);
        assert_eq!(actual["command"], "carousel");
        assert!(fs::read_to_string(root.join(&html))
            .unwrap()
            .contains("hello/greeting"));
        invoke(root, &["verify", &archive], 0);
        assert_ne!(actual["data"]["id"], previous);
        previous = actual["data"]["id"].clone();
    }
}

#[test]
fn batch_recovery_checks_identity_before_contact() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let state = root.join(".agc/batch_state");
    fs::create_dir_all(&state).unwrap();
    for (id, reason) in [("other", "identity"), ("sample", "no fixture paths")] {
        fs::write(state.join("sample.json"),json!({"batch_id":id,"provider":"anthropic","created_at":"2026-01-01T00:00:00Z","case_ids":["a"],"status":"in_progress"}).to_string()).unwrap();
        let error = invoke(root, &["batch", "fetch", "sample"], 4);
        assert!(error["error"]["message"].as_str().unwrap().contains(reason));
    }
}

#[test]
fn preview_and_completion_use_the_same_command() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let mut first = None;
    for name in ["carousel", "run"] {
        let preview = invoke(p, &[name, "--offline", "--example", "--preview"], 0);
        assert_eq!(preview["started"], 0);
        assert_eq!(preview["planned"], 1);
        let arguments = invoke(p, &["robots", "commands", name], 0)["arguments"].clone();
        assert_eq!(first.get_or_insert(arguments.clone()), &arguments);
    }
    for shell in ["bash", "fish", "zsh"] {
        let value = invoke(p, &["completions", shell], 0);
        assert!(value["data"]["script"]
            .as_str()
            .unwrap()
            .contains("COMPLETE"));
    }
}

#[test]
fn caller_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("SKILL.md"), "Greet the user.").unwrap();
    invoke(&project, &["init", "--skill", "SKILL.md", "--yes"], 0);
    fs::write(
        project.join(".agc/fixtures/cases.yaml"),
        r#"schema_version: 1
skill_or_agent: hello
cases:
- id: hello/greeting
  input:
    messages: [{role: user, content: Greet}]
  expected:
    output: [{kind: equals, value: Hello}]
"#,
    )
    .unwrap();
    fs::write(project.join(".agc/mocks/responses.json"),r#"[{"tool":"agent_response","args_match":{"case_id":"hello/greeting"},"response":"Hello"}]"#).unwrap();
    let run = invoke(
        root,
        &[
            "run",
            "project",
            "--offline",
            "--ci",
            "--html",
            "results.html",
            "--evidence",
            "original.tar.gz",
        ],
        0,
    );
    assert!(root.join("results.html").is_file());
    assert!(!project.join("results.html").exists());
    assert_eq!(
        invoke(root, &["verify", "original.tar.gz"], 0)["data"]["run_id"],
        run["data"]["id"]
    );
    invoke(
        root,
        &[
            "carousel",
            "project",
            "--offline",
            "--html",
            "duplicate",
            "--evidence",
            "./duplicate",
        ],
        2,
    );
    assert!(!root.join("duplicate").exists());
}
