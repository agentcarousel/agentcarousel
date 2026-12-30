//! Exercise the installed-style CLI through pipes, with an isolated history.
use assert_cmd::Command;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn invoke(dir: &Path, args: &[&str], status: i32) -> Vec<u8> {
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir)
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("history.db"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env_remove("ANTHROPIC_API_KEY")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?}: {out:?}");
    out.stdout
}

fn response(dir: &Path, args: &[&str], status: i32) -> Value {
    let bytes = invoke(dir, args, status);
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(text.lines().count(), 1, "{args:?}: {text}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{args:?}: {e}: {text}"))
}

fn failure(dir: &Path, args: &[&str], status: i32, code: &str) -> Value {
    let value = response(dir, args, status);
    let error = if value["error"].is_string() {
        assert_eq!(value["error"], value["message"]);
        &value
    } else {
        assert_eq!(value["ok"], false);
        &value["error"]
    };
    assert_eq!(error["code"], code, "{args:?}: {value}");
    assert!(!error["message"].as_str().unwrap().is_empty());
    assert!(!error["suggestions"][0].as_str().unwrap().is_empty());
    value
}

#[test]
fn quick_start_and_discovery_are_compact_and_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("agentcarousel.toml"), "invalid [").unwrap();
    let start = response(dir, &[], 0);
    assert_eq!(start, response(dir, &["--json"], 0));
    assert!(start.to_string().len() < 300 && start["workflow"][0] == "agc init");
    let guide = response(dir, &["robots"], 0);
    assert!(guide.to_string().len() < 300 && guide["exit"]["1"] == "not found");
    assert_eq!(guide["probe-ack"], "PLAN -- CMD (1=violation)");
    assert_eq!(guide["exit"]["3"], "inconclusive");
    let brief = response(
        dir,
        &["robots", "commands", "robots", "lookup", "--brief"],
        0,
    );
    let flags = brief["arguments"].as_array().unwrap();
    for flag in ["query*", "--root=VALUE", "--show", "--json"] {
        assert!(flags.contains(&json!(flag)), "{brief}");
    }
    let full = response(dir, &["robots", "commands", "completions"], 0);
    let shell = full["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "shell")
        .unwrap();
    assert_eq!(shell["choices"], json!(["bash", "zsh", "fish"]));
    assert_eq!(
        response(dir, &["--version", "--json"], 0)["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        response(dir, &["--json", "report", "show", "--help"], 0)["help"]
            .as_str()
            .unwrap()
            .contains("agc report show")
    );
}

#[test]
fn errors_distinguish_lookup_misses_invalid_input_and_unreadable_maps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    failure(
        &root,
        &["robots", "lookup", "missing_symbol_xyz"],
        1,
        "not_found",
    );
    failure(&root, &["robots", "commands", "bogus"], 1, "not_found");
    failure(
        &root,
        &["robots", "lookup", "verify", "--show"],
        2,
        "ambiguous",
    );
    failure(&root, &["robots", "lookup", " "], 2, "invalid_args");
    let missing = failure(&root, &["robots", "lookup"], 2, "invalid_args");
    assert_eq!(
        missing["suggestions"][0],
        "agc robots commands robots lookup"
    );
    failure(&root, &["report"], 2, "invalid_args");
    failure(&root, &["--json", "run", "--bad-option"], 2, "invalid_args");
    let tmp = tempfile::tempdir().unwrap();
    failure(tmp.path(), &["robots", "map"], 4, "map_error");
}

#[test]
fn piped_workflows_keep_their_status_and_report_actionable_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    failure(dir, &["validate", "missing.yaml"], 5, "not_found");
    for cmd in ["carousel", "run"] {
        failure(dir, &[cmd, "--offline", "missing.yaml"], 5, "not_found");
    }
    failure(dir, &["review", "--json"], 4, "project_error");
    failure(dir, &["batch", "status", "absent"], 3, "config_error");
    failure(dir, &["batch", "fetch", "absent"], 4, "runtime_error");
    fs::write(dir.join("broken.yaml"), "cases: [").unwrap();
    let invalid = failure(dir, &["validate", "broken.yaml"], 2, "validation_failed");
    assert_eq!(invalid["data"]["messages"][0]["file"], "broken.yaml");
    assert_eq!(invalid["data"]["messages"][0]["level"], "ERROR");
    fs::write(dir.join("agentcarousel.toml"), "invalid [").unwrap();
    failure(dir, &["doctor"], 3, "config_error");
}

#[test]
fn doctor_keeps_local_paths_and_bad_config_values_private() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let details = response(dir, &["doctor"], 0).to_string();
    assert!(!details.contains("history.db"));
    let config = dir.join("private-profile.toml");
    fs::write(&config, "[judge]\nendpoint = 'private-host' invalid").unwrap();
    let error = failure(
        dir,
        &["doctor", "--config", config.to_str().unwrap()],
        3,
        "config_error",
    );
    let text = error.to_string();
    assert!(!text.contains("private-host") && !text.contains("private-profile"));
    fs::rename(config, dir.join("agentcarousel.local.toml")).unwrap();
    let error = failure(dir, &["doctor"], 3, "config_error");
    assert!(!error.to_string().contains("private-host"));
}

#[test]
fn explicit_json_preserves_the_complete_shell_script() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let raw = invoke(dir, &["completions", "bash"], 0);
    let result = response(dir, &["completions", "bash", "--json"], 0);
    assert!(String::from_utf8_lossy(&raw).contains("COMPLETE"));
    assert_eq!(result["data"]["script"].as_str().unwrap().as_bytes(), raw);
}

#[test]
fn offline_run_can_be_inspected_even_when_promotion_cannot_write() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skills/parcel-review/.agc");
    fs::copy(example.join("fixtures/cases.yaml"), dir.join("cases.yaml")).unwrap();
    fs::create_dir(dir.join("mocks")).unwrap();
    fs::copy(
        example.join("mocks/responses.json"),
        dir.join("mocks/responses.json"),
    )
    .unwrap();
    let run = response(
        dir,
        &["run", "--offline", "cases.yaml", "--mock-dir", "mocks"],
        0,
    );
    let id = run["data"]["id"].as_str().unwrap();
    fs::write(dir.join("golden"), "occupied").unwrap();
    let err = failure(
        dir,
        &["promote", id, "cases.yaml", "--bootstrap-golden"],
        4,
        "runtime_error",
    );
    assert!(err["error"]["message"].as_str().unwrap().contains("golden"));
    assert_eq!(response(dir, &["report", "show", id], 0)["data"]["id"], id);
}

#[test]
fn every_command_accepts_json_on_either_side_of_its_path() {
    use clap::CommandFactory;
    fn check(cmd: &clap::Command, path: &mut Vec<String>) {
        for index in [1, path.len()] {
            let mut args = path.clone();
            args.insert(index, "--json".into());
            args.push("--help".into());
            let result = agentcarousel::Cli::command()
                .try_get_matches_from(&args)
                .unwrap_err();
            assert_eq!(
                result.kind(),
                clap::error::ErrorKind::DisplayHelp,
                "{args:?}"
            );
        }
        for sub in cmd.get_subcommands().filter(|c| c.get_name() != "help") {
            path.push(sub.get_name().into());
            check(sub, path);
            path.pop();
        }
    }
    check(&agentcarousel::Cli::command(), &mut vec!["agc".into()]);
}

#[test]
fn results_requires_an_exact_attempt_and_does_not_create_history() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    failure(dir, &["robots", "results", "unknown"], 1, "not_found");
    assert!(!dir.join("history.db").exists());
    for invalid in [
        vec!["--attempt", "1"],
        vec!["--case", "check", "--attempt", "0"],
        vec!["--case", "check", "--review"],
    ] {
        let mut args = vec!["robots", "results", "unknown"];
        args.extend(invalid);
        failure(dir, &args, 2, "invalid_args");
    }
    fs::write(dir.join("invalid.json"), "no run").unwrap();
    failure(
        dir,
        &["robots", "results", "invalid.json"],
        4,
        "results_error",
    );
}
