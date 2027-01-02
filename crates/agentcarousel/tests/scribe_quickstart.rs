//! Run the public Scribe controls in a disposable project without a model.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn example(root: &Path) {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skills/scribe-quickstart");
    for file in [
        "SKILL.md",
        "prompt.md",
        ".agc/project.toml",
        ".agc/fixtures/cases.yaml",
        ".agc/mocks/responses.json",
    ] {
        let dest = root.join(file);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(source.join(file), dest).unwrap();
    }
    // Use the published setup so the walkthrough cannot silently use global history.
    let history = |guide: &'static str| {
        guide
            .split_once("cat > agentcarousel.toml <<'TOML'\n")
            .unwrap()
            .1
            .split_once("\nTOML\n")
            .unwrap()
            .0
    };
    let config = history(include_str!("../../../docs/quick-start.md"));
    assert_eq!(
        config,
        history(include_str!("../../../docs/agent-testing.md"))
    );
    fs::write(root.join("agentcarousel.toml"), config).unwrap();
}

fn cli(root: &Path, args: &[&str], exit: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} {out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn scribe_preview() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    example(root);
    let mut server = mockito::Server::new();
    let chat = server.mock("POST", "/api/chat").expect(0).create();
    let plan = cli(
        root,
        &[
            "run",
            "--model",
            "ollama/example",
            "--endpoint",
            &server.url(),
            "--repeat",
            "3",
            "--capture-responses",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(plan["started"], 0);
    assert_eq!(plan["plan"]["planned"], 18);
    assert_eq!(plan["plan"]["tests"].as_array().unwrap().len(), 6);
    assert!(!root.join("history.db").exists());
    chat.assert();
}

#[test]
fn scribe_repair() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    example(root);
    let mocks = root.join(".agc/mocks/responses.json");
    let original = fs::read_to_string(&mocks).unwrap();
    let replay = |exit, baseline| {
        let mut args = vec![
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--ci",
            "--capture-responses",
        ];
        if baseline {
            args.push("--require-baseline");
        }
        let result = cli(root, &args, exit);
        let report = &result["summary"]["reliability"];
        assert_eq!(report["source"], "fixture");
        assert_eq!(report["planned"], 6);
        assert_eq!(report["passed"], 6 - exit);
        assert_eq!(report["missing"], 0);
        let verified = cli(root, &["verify", result["archive"].as_str().unwrap()], 0);
        assert_eq!(verified["data"]["conformance"], "conformant");
        assert_eq!(verified["data"]["run_id"], result["run_id"]);
        assert_eq!(
            verified["data"]["evaluation"],
            if exit == 0 { "pass" } else { "fail" }
        );
        result
    };
    let reference = replay(0, false);
    assert!(root.join("history.db").is_file());
    assert_eq!(reference["baseline_created"], true);
    fs::write(
        &mocks,
        original.replace("REVIEW | transit room", "DRAFT | tramadol"),
    )
    .unwrap();
    let failed = replay(1, true);
    assert_eq!(failed["regression"], true);
    let case = "scribe-quickstart/unclear-name";
    assert!(failed["next"].as_str().unwrap().contains(case));
    let show = cli(
        root,
        &[
            "show",
            "--run",
            failed["run_id"].as_str().unwrap(),
            case,
            "--verbose",
        ],
        0,
    );
    assert_eq!(
        show["data"]["detail"]["attempts"][0]["reply"],
        "DRAFT | tramadol | 50 mg | bedtime"
    );
    fs::write(mocks, original).unwrap();
    let repaired = replay(0, true);
    assert_eq!(repaired["regression"], false);
    for run in [failed, repaired] {
        let delta = &run["comparison"]["delta"];
        assert_eq!(delta["baseline_run_id"], reference["run_id"]);
        assert_eq!(delta["scope"]["full"], true);
        assert_eq!(delta["comparable_cases"], 6);
    }
}
