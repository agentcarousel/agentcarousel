use assert_cmd::Command;
use serde_json::Value;
use std::{fs, path::Path};

fn call(dir: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir)
        .arg("robots")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.success(), success, "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn ordinary_help_points_to_robots_without_listing_machine_flags() {
    for arg in ["--help", "-h", "help"] {
        let help = Command::cargo_bin("agc")
            .unwrap()
            .arg(arg)
            .assert()
            .success();
        let text = String::from_utf8_lossy(&help.get_output().stdout);
        assert!(text.contains("agc help advanced"));
        let output = Command::cargo_bin("agc")
            .unwrap()
            .args(["help", "advanced"])
            .assert()
            .success();
        let advanced = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(advanced.contains("Advanced commands"));
        assert!(advanced.lines().any(|line| {
            line.split_whitespace().next() == Some("robots")
                && line.contains("Inspect commands and saved results for coding agents")
        }));
        assert!(!text.contains("--attempt"));
        assert!(!text.contains("--brief"));
    }
}

#[test]
fn robot_commands_skip_project_setup() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("agentcarousel.toml"), "invalid [").unwrap();
    for path in [
        "",
        "domain",
        "lookup",
        "map",
        "commands",
        "runtime",
        "results",
        "probe-ack",
    ] {
        let mut cmd = Command::cargo_bin("agc").unwrap();
        cmd.current_dir(tmp.path())
            .arg("robots")
            .args(path.split_whitespace())
            .args(["--help", "--no-color"])
            .assert()
            .success();
    }
    let commands = call(tmp.path(), &["commands", "robots"], true);
    assert_eq!(
        commands["commands"],
        serde_json::json!([
            "domain",
            "lookup",
            "map",
            "commands",
            "runtime",
            "results",
            "probe-ack"
        ])
    );
    let record = call(tmp.path(), &["runtime", "missing.json"], false);
    assert_eq!(record["valid"], false);
    assert_eq!(record["exit"], 4);
    for (path, has_show) in [
        (vec!["commands", "robots", "lookup"], true),
        (vec!["commands", "review"], false),
    ] {
        let info = call(tmp.path(), &path, true);
        assert_eq!(
            info["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["long"] == "show"),
            has_show
        );
    }
    assert!(call(tmp.path(), &["commands", "missing"], false)["error"].is_string());
}

#[test]
fn current_checkout_has_valid_ranges_and_focused_lookups() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = call(&root, &["map"], true);
    assert!(result["checked"].as_u64().unwrap() > 0);
    let row = &call(&root, &["lookup", "gate_on_rules", "--show"], true)["matches"][0];
    let source = row["source"].as_str().unwrap();
    assert!(source.starts_with("pub fn gate_on_rules("));
    assert_eq!(
        source.lines().count() as u64,
        row["end"].as_u64().unwrap() - row["start"].as_u64().unwrap() + 1
    );
    let matches = call(&root, &["lookup", "review/output.rs"], true);
    assert!(matches["matches"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m.get("source").is_none()));
    assert!(call(&root, &["lookup", "verify", "--show"], false)["error"].is_string());
    let selected = call(&root, &["lookup", "cli/verify.rs:verify", "--show"], true);
    assert!(selected["matches"][0]["source"]
        .as_str()
        .unwrap()
        .starts_with("fn verify<"));
    let section = call(&root, &["lookup", "discover.binding", "--show"], true);
    let fragment = section["matches"][0]["source"].as_str().unwrap();
    assert!(fragment.contains("Stale register") && !fragment.contains("let preview"));
}

#[test]
fn check_is_read_only_and_refresh_requires_complete_unambiguous_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("checkout");
    let file = root.join("crates/agentcarousel/src/check.rs");
    let map = root.join("docs/assurance-code-map.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::create_dir_all(map.parent().unwrap()).unwrap();
    let original = "[`check` 1–2](../crates/agentcarousel/src/check.rs#L1-L2)\n";
    fs::write(&map, original).unwrap();
    let definition = "\nfn check() {\n    if true {\n    }\n}\n";
    fs::write(&file, definition).unwrap();
    let inspect = ["map", "--root", "checkout"];
    let write = ["map", "--root", "checkout", "--write"];
    call(tmp.path(), &inspect, false);
    assert_eq!(fs::read_to_string(&map).unwrap(), original);
    assert_eq!(call(tmp.path(), &write, true)["updated"], 1);
    let fresh = fs::read_to_string(&map).unwrap();
    assert_eq!(
        fresh,
        original.replace("1–2", "2–5").replace("L1-L2", "L2-L5")
    );
    assert_eq!(call(tmp.path(), &write, true)["updated"], 0);
    fs::write(&map, original.repeat(2)).unwrap();
    assert_eq!(call(tmp.path(), &write, true)["updated"], 2);
    assert_eq!(fs::read_to_string(&map).unwrap(), fresh.repeat(2));
    let found = call(&root, &["lookup", "check.rs:check", "--show"], true);
    assert_eq!(found["matches"].as_array().unwrap().len(), 1);
    fs::write(&map, &fresh).unwrap();
    for invalid in [definition.repeat(2), definition.replace("check", "renamed")] {
        fs::write(&file, invalid).unwrap();
        call(tmp.path(), &write, false);
        assert_eq!(fs::read_to_string(&map).unwrap(), fresh);
    }
}

#[test]
fn stdio_discovery_explains_transport_and_mocks_without_project_setup() {
    let dir = tempfile::tempdir().unwrap();
    let metadata = call(dir.path(), &["commands", "carousel"], true);
    let arg = |name: &str| {
        metadata["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["long"] == name)
            .unwrap()
    };
    assert_eq!(arg("agent-cmd")["requires"]["approve-plan"], "digest");
    assert_eq!(arg("agent-cmd")["related"][0], "mock-dir");
    assert!(arg("mock-dir")["description"]
        .as_str()
        .unwrap()
        .contains("tool results"));
    let brief = call(dir.path(), &["commands", "carousel", "--brief"], true);
    assert!(brief["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .all(Value::is_string));
}
