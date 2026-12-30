//! Offline characterization of the split CLI. Replace these assertions at cutover
//! using docs/command-migration.md. Old spellings are not compatibility promises.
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
    // Incompatible flags stop before opening a store or contacting a provider.
    let args = ["carousel", "--history", "--ci"];
    assert_eq!(invoke(root, &args, 2)["error"]["code"], "invalid_args");
    let runtime = json!({"exit":2,"error":"incompatible runtime options"});
    assert_eq!(
        invoke(root, &["carousel", "--mode", "real", "--history"], 2),
        runtime
    );
    fs::write(root.join(".agc/runtime/config.json"), "{}").unwrap();
    assert_eq!(invoke(root, &args, 2), runtime);
    assert_eq!(
        invoke(root, &["carousel", "--history", "--ci", "--replay"], 2)["error"]["code"],
        "invalid_args"
    );
}

#[test]
fn proposed_options_are_not_legacy_aliases() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["run", "--filter", "greeting", "--repeat", "1", "--preview"][..],
        &["carousel", "--offline"],
        &["carousel", "--replay", "--runs", "0"],
    ] {
        assert_eq!(invoke(dir.path(), args, 2)["error"]["code"], "invalid_args");
    }
    // Fresh planning flags now reach project resolution before the alias cutover.
    for args in [
        ["carousel", "--repeat", "1"],
        ["carousel", "--tools", "simulated"],
    ] {
        assert_eq!(invoke(dir.path(), &args, 4)["code"], "project_error");
    }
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
    let denied = invoke(root, &["eval", "--target", "local"], 4);
    assert_eq!(denied["code"], "project_error");
    assert!(denied["error"].as_str().unwrap().contains("Untrusted"));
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
    let rejected = invoke(root, &["eval", "cases.json"], 3);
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
            "test",
            file,
            "--offline",
            "true",
            "--mock-dir",
            ".agc/mocks",
            "--filter",
            "*/greeting",
        ][..],
        &[
            "eval",
            ".",
            "--execution-mode",
            "mock",
            "--runs",
            "1",
            "--filter-tags",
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
    let replay = invoke(root, &["carousel", "--replay", "--runs", "1"], 0);
    assert_eq!(replay["cases"]["demo/greeting"]["passed"], 1);
    let id = replay["run_id"].as_str().unwrap();
    let report = invoke(root, &["report", "show", id], 0);
    assert_eq!(report["data"]["id"], id);
    let archive = replay["archive"].as_str().unwrap();
    invoke(root, &["verify", archive], 0);
}
