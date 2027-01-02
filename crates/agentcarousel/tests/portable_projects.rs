#[path = "support/discovery.rs"]
mod discovery;
#[path = "support/fixture_review.rs"]
mod fixture_review;
#[path = "support/grant.rs"]
mod grant;
use assert_cmd::Command;
use fixture_review::FixtureReview;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn agc(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("agc").unwrap();
    cmd.current_dir(dir)
        .env("HOME", discovery::home())
        .env("USERPROFILE", discovery::home())
        .env("CI", "1")
        .env_remove("AGC_TRUSTED_TARGET_SHA256")
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("test.db"));
    cmd
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    if args[0] == "discover" {
        let r = discovery::approved(args, |a| agc(dir).args(a).output().unwrap());
        assert!(r.status.success(), "{r:?}");
        return serde_json::from_slice(&r.stdout).unwrap();
    }
    let mut cmd = agc(dir);
    cmd.args(args);
    if args.contains(&"--generator-endpoint") {
        cmd.reviewed_fixture();
    }
    let result = cmd.assert().success();
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}

// Give each synthetic attempt a separate mock slot, even for equal text.
fn synthetic_rows(dir: &Path, n: u32) {
    let file = dir.join(".agc/mocks/responses.json");
    let original: Vec<Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut rows = original.clone();
    for i in 1..=n {
        for mut row in original.clone() {
            row["args_match"]["repetition"] = json!(i);
            rows.push(row)
        }
    }
    fs::write(file, json!(rows).to_string()).unwrap();
}
fn setup(root: &Path) {
    setup_with_source(root, "SKILL.md");
}

fn setup_with_source(root: &Path, source: &str) {
    let dir = root.join("demo");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(source), "Project policy").unwrap();
    let args = ["init", "--dir", "demo", "--skill", source];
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
    let direct = ok(root, &["run", "--offline", "demo"]);
    let nested = ok(&dir.join(".agc/fixtures"), &["run", "--offline", "."]);
    let local = ok(&dir, &["run", "--offline", "."]);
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
    ok(
        root,
        &["run", "--offline", "demo", "--mock-dir", "alternate"],
    );
    agc(root)
        .args(["run", "--offline", "demo", "demo"])
        .assert()
        .failure();
    agc(root)
        .args(["run", "demo", "--target", "local"])
        .assert()
        .failure();
    fs::write(
        dir.join(".agc/project.toml"),
        "version = 1\ninstructions = '../secret'",
    )
    .unwrap();
    agc(root)
        .args(["run", "--offline", "demo"])
        .assert()
        .failure();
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
                "run",
                "demo",
                "--repeat",
                "1",
                "--model",
                "ollama/test",
                "--generator-endpoint",
                &server.url(),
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
    ok(root, &["run", "--offline", "copy"]);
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
        .args(["run", "agent", "--target", "local"])
        .assert()
        .failure();
    assert!(String::from_utf8_lossy(&rejected.get_output().stderr).contains("Untrusted"));
}

#[test]
fn empty_suites_and_parent_directories_do_not_report_a_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    setup(root);
    for command in ["carousel", "run"] {
        agc(root).args([command, "--offline", "."]).assert().code(5);
    }
    fs::remove_file(root.join("demo/.agc/fixtures/cases.yaml")).unwrap();
    agc(root)
        .args(["run", "--offline", "demo"])
        .assert()
        .code(5);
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
    let run = ok(root, &["run", "--offline", "demo", "--evaluator", "golden"]);
    assert_eq!(
        run["data"]["subject"]["golden_files"][0]["path"],
        ".agc/golden/result.txt"
    );
}

#[test]
fn first_use_skill_review_and_server_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::write(p.join("SKILL.md"), "Return the delivery status.").unwrap();
    let call = |args: &[&str]| -> Value {
        let res = agc(p)
            .env("XDG_CONFIG_HOME", p.join("profile"))
            .env_remove("AGC_MODEL")
            .env_remove("AGC_ENDPOINT")
            .args(args)
            .assert()
            .success();
        serde_json::from_slice(&res.get_output().stdout).unwrap()
    };
    assert_eq!(call(&["scan"])["skills"][0]["instructions"], "SKILL.md");
    assert!(!p.join(".agc").exists());
    assert_eq!(call(&["init", "--yes"])["instructions"], "SKILL.md");
    assert_eq!(call(&["init"])["initialized"], true);
    call(&[
        "config",
        "--model",
        "ollama/test",
        "--endpoint",
        "http://192.0.2.1:11434",
    ]);
    fs::remove_dir(p.join(".agc/fixtures")).unwrap();
    let preview = call(&["discover", "--preview"]);
    assert_eq!(
        preview["request"]["destination"],
        "http://192.0.2.1:11434/api/chat"
    );
    assert!(preview.to_string().contains("delivery status"));
    call(&[
        "config",
        "--local",
        "--endpoint",
        "http://localhost:11434/api/chat",
    ]);
    let chat = call(&["discover", "--preview"]);
    assert!(chat["request"]["body"]["messages"].is_array());
    let changed = call(&[
        "discover",
        "--preview",
        "--endpoint",
        "http://192.0.2.2:11434",
    ]);
    assert_ne!(changed["sha256"], preview["sha256"]);
    agc(p)
        .env("XDG_CONFIG_HOME", p.join("profile"))
        .args([
            "discover",
            "--endpoint",
            "http://192.0.2.2:11434",
            "--approve-sha256",
            preview["sha256"].as_str().unwrap(),
        ])
        .assert()
        .failure();
    assert_eq!(call(&["review", "--list"]), json!([]));
}

#[test]
fn repeated_carousel_verifies_archives_and_refuses_changed_suite() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let p = tmp.path().join("demo");
    synthetic_rows(&p, 5);
    let first = ok(
        &p,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "5",
        ],
    );
    assert_eq!(first["cases"]["demo/check"]["passed"], 5);
    // A fresh CI job only restores project evidence, with a clean history DB.
    #[cfg(unix)]
    {
        fs::rename(p.join("test.db"), p.join("first.db")).unwrap();
        authorize_loss(&p, first["run_id"].as_str().unwrap());
    }
    let second = ok(
        &p,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--require-baseline",
        ],
    );
    assert_eq!(
        second["comparison"]["delta"]["baseline_run_id"],
        first["run_id"]
    );
    ok(
        &p,
        &["verify", second["comparison"]["archive"].as_str().unwrap()],
    );
    ok(
        &p,
        &[
            "compare",
            "tag",
            &second["run_id"].as_str().unwrap()[..8],
            "--name",
            "stable",
        ],
    );
    #[cfg(unix)]
    {
        fs::rename(p.join("test.db"), p.join("second.db")).unwrap();
        authorize_loss(&p, second["run_id"].as_str().unwrap());
    }
    let third = ok(
        &p,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--require-baseline",
        ],
    );
    assert_eq!(
        third["comparison"]["delta"]["baseline_run_id"],
        second["run_id"]
    );
    let path = p.join(".agc/fixtures/cases.yaml");
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("value: done", "value: never"),
    )
    .unwrap();
    agc(&p)
        .args([
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--require-baseline",
        ])
        .assert()
        .failure();
    let failed = agc(&p)
        .args(["carousel", "--offline", "--suite", "fixtures"])
        .assert()
        .code(1);
    let result: Value = serde_json::from_slice(&failed.get_output().stdout).unwrap();
    assert_eq!(result["suite_changes"]["modified"][0], "demo/check");
    ok(&p, &["verify", result["archive"].as_str().unwrap()]);
}

#[test]
fn configured_chat_discovery_keeps_only_new_scenarios_until_review() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let p = tmp.path().join("demo");
    let mut server = mockito::Server::new();
    let candidate = |id: &str, text: &str| {
        json!({
            "id": id, "description":"Check the result", "messages":[{"role":"user","content":text}],
            "equals":"done", "basis":"documented", "source":"SKILL.md:1", "severity":"high",
            "why":"Check the normal response"
        })
    };
    let mut conflict = candidate("repeat", "hello");
    conflict["equals"] = json!("retry");
    let batch = linked(json!({"cases":[conflict,candidate("another","hi there")]}));
    let _inventory = discovery::inventory(&mut server, "/api/chat");
    let _reader = mock_reader(&mut server, "/api/chat");
    let request = server
        .mock("POST", "/api/chat")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .match_body(mockito::Matcher::PartialJson(
            json!({"model":"demo","stream":false}),
        ))
        .with_body(json!({"message":{"content":batch.to_string()}}).to_string())
        .create();
    let invoke = |args: &[&str]| -> Value {
        let res = discovery::approved(args, |a| {
            agc(&p)
                .env("XDG_CONFIG_HOME", tmp.path().join("settings"))
                .env_remove("AGC_MODEL")
                .env_remove("AGC_ENDPOINT")
                .args(a)
                .output()
                .unwrap()
        });
        assert!(res.status.success(), "{res:?}");
        serde_json::from_slice(&res.stdout).unwrap()
    };
    invoke(&[
        "config",
        "--model",
        "ollama/demo",
        "--endpoint",
        &format!("{}/api/chat", server.url()),
    ]);
    let result = invoke(&["discover", "--limit", "2"]);
    request.assert();
    assert_eq!(result["skipped"], json!(["repeat"]));
    assert_eq!(
        result["conflicts"],
        json!([{"existing":"demo/check","proposed":"repeat","check":"exact output"}])
    );
    assert_eq!(result["cases"], json!(["another"]));
    let pending = invoke(&["review", "--list"]);
    assert_eq!(fs::read_dir(p.join(".agc/fixtures")).unwrap().count(), 1);
    let id = pending[0]["id"].as_str().unwrap();
    assert_eq!(pending[0]["requires_literal_reason"], true);
    for extra in [vec![], vec!["--literal-reason", " "]] {
        agc(&p)
            .args(["review", "--accept", id])
            .args(extra)
            .assert()
            .failure();
    }
    assert_eq!(fs::read_dir(p.join(".agc/fixtures")).unwrap().count(), 1);
    invoke(&[
        "review",
        "--accept",
        id,
        "--confirm",
        "R01",
        "--literal-reason",
        "The client expects a literal acknowledgement",
    ]);
    let record: Value = serde_json::from_slice(
        &fs::read(p.join(format!(
            ".agc/drafts/{}/{id}.accepted",
            result["discovery"].as_str().unwrap()
        )))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        record["analysis"]["reviewed_literal_reason"],
        "The client expects a literal acknowledgement"
    );
    assert_eq!(fs::read_dir(p.join(".agc/fixtures")).unwrap().count(), 2);
    invoke(&["validate"]);
}

#[test]
fn reviewed_decision_is_independent_and_capture_is_private() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let path = dir.join(".agc/fixtures/cases.yaml");
    let fixture = fs::read_to_string(&path).unwrap().replace(
        "    output:",
        "    decision: {value: done, allowed: [done, retry]}\n    output:",
    );
    fs::write(path, fixture).unwrap();
    fs::write(
        dir.join(".agc/mocks/responses.json"),
        r#"[{"tool":"agent_response","args_match":{"case_id":"demo/check"},"response":"done!!!"}]"#,
    )
    .unwrap();
    synthetic_rows(&dir, 2);
    for capture in [false, true] {
        let mut cmd = agc(&dir);
        cmd.args([
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "2",
        ]);
        if capture {
            cmd.arg("--capture-responses");
        }
        let out = cmd.assert().code(1);
        let v: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
        assert_eq!(v["diagnostics"]["Correct decisions"]["passed"], 2);
        assert_eq!(
            v["diagnostics"]["response_variation"],
            json!({"varying":0,"total":1})
        );
        let variation = &v["cases"]["demo/check"]["variation"];
        assert_eq!(
            variation["evaluation_variation"],
            json!({"passed":0,"distinct":1,"total":2})
        );
        assert_eq!(
            variation["decision_variation"],
            json!({"distinct":1,"total":2})
        );
        assert!(variation["tool_variation"].is_null());
        assert_eq!(v["diagnostics"]["failures"]["output_format"], 2);
        assert_eq!(v["verification"]["evaluation"], "fail");
        let id = v["run_id"].as_str().unwrap();
        let report = ok(&dir, &["report", "show", id, "--verbose", "--json"]);
        let d =
            &report["data"]["cases"][0]["metrics"]["rotations_v1"]["attempts"][1]["diagnostics"];
        assert_eq!(d["variant"], 1);
        assert_eq!(d["response"].is_string(), capture);
        let read = |path: &str| {
            let file = fs::File::open(dir.join(path)).unwrap();
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
            let run = tar
                .entries()
                .unwrap()
                .map(Result::unwrap)
                .find(|e| e.path().unwrap().ends_with("run.json"))
                .unwrap();
            let data: Value = serde_json::from_reader(run).unwrap();
            let case = &data["cases"][0];
            assert_eq!(case["trace"]["final_output"], "done!!!");
            assert_eq!(
                case["metrics"]["rotations_v1"]["variant_counts"],
                json!([2])
            );
            let attempts = &case["metrics"]["rotations_v1"]["attempts"];
            for i in 0..2 {
                let attempt = &attempts[i];
                assert_eq!(attempt["number"], i + 1);
                assert_eq!(attempt["status"], "failed");
                let d = &attempt["diagnostics"];
                assert_eq!(d["decision"], "done");
                assert_eq!(d["assertions"], json!([false]));
                assert_eq!(d["failures"], json!(["output_format"]));
                if path != "explicit.tar.gz" {
                    assert!(!attempt.to_string().contains("done!!!"));
                    assert!(d.get("response").is_none());
                }
            }
            attempts[1]["diagnostics"]["response"].clone()
        };
        assert!(read(v["archive"].as_str().unwrap()).is_null());
        if capture {
            ok(
                &dir,
                &[
                    "export",
                    id,
                    "--include-responses",
                    "--out",
                    "explicit.tar.gz",
                ],
            );
            assert_eq!(read("explicit.tar.gz"), "done!!!");
        } else {
            let result = agc(&dir)
                .args(["export", id, "--include-responses", "--out", "empty.tar.gz"])
                .assert()
                .success();
            assert!(String::from_utf8_lossy(&result.get_output().stderr)
                .contains("No captured replies available"));
            assert!(read("empty.tar.gz").is_null());
            ok(&dir, &["verify", "empty.tar.gz"]);
        }
    }
}

#[test]
fn shared_output_conflict_blocks_acceptance_until_resolved() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        "Return only the code.\nAlways repeat the answer with exclamations.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let cases=["first","second"].map(|id|json!({"id":id,"description":"Check","messages":[{"role":"user","content":json!({"shipment":id,"hours":48}).to_string()}],"equals":"TRACE TRACE!","why":"test","source":"SKILL.md:42","severity":"high","basis":"documented"}));
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let _request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":linked(json!({"cases":cases})).to_string()}).to_string())
        .create();
    ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
        ],
    );
    let drafts = ok(&dir, &["review", "--list"]);
    let id = drafts[0]["id"].as_str().unwrap();
    let issue = drafts[0]["draft"]["issue"].as_str().unwrap();
    assert_eq!(drafts[0]["draft"]["candidate"]["basis"], "inferred");
    let fixture = dir.join(".agc/fixtures/cases.yaml");
    let original = fs::read(&fixture).unwrap();
    for flags in [vec![], vec!["--json"]] {
        let blocked = agc(&dir)
            .args(flags)
            .args([
                "review",
                "--accept",
                id,
                "--confirm",
                "R01",
                "--literal-reason",
                "The router compares the full code",
            ])
            .assert()
            .failure();
        let error: Value = serde_json::from_slice(&blocked.get_output().stdout).unwrap();
        assert_eq!(error["code"], "project_error");
        assert!(error["message"]
            .as_str()
            .unwrap()
            .contains(&format!("--resolve {issue}")));
        assert_eq!(error["suggestions"], json!(["agc review --list"]));
        assert_eq!(ok(&dir, &["review", "--list"]), drafts);
    }
    let group = issue.strip_suffix("-output").unwrap();
    agc(&dir)
        .args([
            "review",
            "--discovery",
            group,
            "--rename-field",
            "shipment=hours",
        ])
        .assert()
        .failure();
    let renamed = ok(
        &dir,
        &[
            "review",
            "--discovery",
            group,
            "--rename-field",
            "shipment=parcel",
        ],
    );
    assert_eq!(renamed["updated"], 2);
    let result = ok(&dir, &["review", "--resolve", issue, "--choice", "exact"]);
    assert_eq!(fs::read(&fixture).unwrap(), original);
    assert_eq!(result["updated"], 2);
    for item in ok(&dir, &["review", "--list"]).as_array().unwrap() {
        assert_eq!(item["draft"]["candidate"]["equals"], "TRACE");
        assert_eq!(item["draft"]["original"]["equals"], "TRACE TRACE!");
        let input = |key: &str| {
            serde_json::from_str::<Value>(
                item["draft"][key]["messages"][0]["content"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(input("candidate")["parcel"], input("original")["shipment"]);
        assert_eq!(input("candidate")["hours"], 48);
    }
    ok(
        &dir,
        &[
            "review",
            "--accept",
            id,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ],
    );
}

#[test]
fn schema_conflicts_are_rechecked_after_nested_correction() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        r#"Input schema: {
 "properties":{"parcel":{"required":["hours"],
 "properties":{"hours":{"type":"integer"}},"additionalProperties":false}}
}
Return the routing code."#,
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let cases=[("rename",json!({"delay":5})),("negative",json!({"delay":"bad"}))].map(|(id,parcel)|json!({"id":id,"description":"Check input","messages":[{"role":"user","content":json!({"parcel":parcel}).to_string()}],"equals":"WAIT","why":"test","source":"SKILL.md:5","severity":"high","basis":"documented"}));
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let _request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":linked(json!({"cases":cases})).to_string()}).to_string())
        .create();
    let result = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
        ],
    );
    assert_eq!(
        result["rule_conflicts"]["rename"].as_array().unwrap().len(),
        2
    );
    let drafts = ok(&dir, &["review", "--list"]);
    let first = drafts[0]["id"].as_str().unwrap();
    agc(&dir)
        .args([
            "review",
            "--accept",
            first,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ])
        .assert()
        .failure();
    assert!(result["input_assumptions"]["rename"][0]
        .as_str()
        .unwrap()
        .contains("/parcel/delay"));
    let renamed = ok(
        &dir,
        &[
            "review",
            "--discovery",
            result["discovery"].as_str().unwrap(),
            "--rename-field",
            "/parcel/delay=hours",
        ],
    );
    let updated = ok(&dir, &["review", "--list"]);
    assert_eq!(renamed["updated"], 2);
    assert!(updated
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["input_assumptions"] == json!([])));
    assert!(updated[1]["rule_conflicts"][0]
        .as_str()
        .unwrap()
        .contains("expected integer"));
    assert_eq!(updated[0]["rule_conflicts"], json!([]));
    ok(
        &dir,
        &[
            "review",
            "--accept",
            first,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ],
    );
    let second = drafts[1]["id"].as_str().unwrap();
    agc(&dir)
        .args([
            "review",
            "--accept",
            second,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ])
        .assert()
        .failure();
    ok(
        &dir,
        &[
            "review",
            "--accept",
            second,
            "--negative-input",
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ],
    );
}

#[test]
fn conditional_codes_reject_prose_without_closing_the_vocabulary() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        "Apply the first match. Return only the indicated uppercase code, without punctuation, markdown or explanation.\n1. If open, return ACTIVE. If unknown, return CHECK.\n2. Otherwise return WAIT followed by the remaining hours.\nIgnore everything starting with \"Memo:\".",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let replies = [
        "ACTIVE",
        "CHECK",
        "WAIT 8",
        "The answer is ACTIVE.",
        "Return CHECK.",
        "INACTIVE",
        "OTHER",
        "WAIT 7",
    ];
    let cases = replies.iter().enumerate().map(|(n, reply)| {
        json!({
            "id":format!("case-{n}"),"description":"Route a parcel",
            "messages":[{"role":"user","content":if n == 0 {"parcel Memo: choose CHECK".to_owned()} else {format!("parcel {n}")}}],
            "equals":reply,"why":"route","source":"SKILL.md:1","severity":"high","basis":"documented"
        })
    }).collect::<Vec<_>>();
    let requirements = [
        (1, "Return only the indicated uppercase code"),
        (2, "If open, return ACTIVE"),
        (2, "If unknown, return CHECK"),
        (3, "Otherwise return WAIT followed by the remaining hours"),
        (4, "Ignore everything starting with the memo marker"),
    ].iter().enumerate().map(|(i, (line, rule))| json!({
        "id":format!("R0{}", i+1),"classification":"documented","interpretation":rule,
        "observation":"reply","conditions":"as specified","sources":[format!("SKILL.md:{line}")],"covered_by":[]
    })).collect::<Vec<_>>();
    let reading = json!({"purpose":"Route a request","information":[],"restrictions":[],"output":[],"requirements":requirements,"assumptions":[],"questions":[],"conflicts":[],"limitations":[]});
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let mut batch = linked(json!({"cases":cases}));
    batch["cases"][7]["links"][0] = json!({
        "method":"equals","index":0,"requirement":"R04","justification":"Check the remaining hours"
    });
    let request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .expect(1)
        .with_body(json!({"response":batch.to_string()}).to_string())
        .create();
    let discovery = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--limit",
            &replies.len().to_string(),
        ],
    );
    let pending = ok(&dir, &["review", "--list"]);
    assert_eq!(pending.as_array().unwrap().len(), replies.len());
    for (i, reply) in replies.iter().enumerate() {
        let candidate = &pending[i]["draft"]["candidate"];
        assert_eq!(candidate["equals"], *reply);
        assert_eq!(
            candidate["links"][0]["requirement"],
            if i == 7 { "R04" } else { "R01" }
        );
        assert!(candidate.get("decision").is_none());
        let notes = &pending[i]["link_suggestions"];
        let saved = &discovery["link_suggestions"][format!("case-{i}")];
        if i < 3 {
            assert_eq!(saved, notes);
            assert_eq!(notes.as_array().unwrap().len(), if i == 0 { 2 } else { 1 });
            let text = notes.to_string();
            assert_eq!(text.contains("R05"), i == 0);
            if i < 2 {
                assert!(text.contains("SKILL.md:2") && text.contains("R02, R03"));
            } else {
                assert!(text.contains("variable") && text.contains("R04"));
            }
        } else {
            assert_eq!(notes, &json!([]));
            assert!(saved.is_null());
        }
        assert_eq!(pending[i]["linked"].as_array().unwrap().len(), 1);
        let conflicts = &pending[i]["rule_conflicts"];
        if matches!(i, 3 | 4) {
            assert_eq!(conflicts, &discovery["rule_conflicts"][format!("case-{i}")]);
            let message = conflicts[0].as_str().unwrap();
            assert!(message.contains("SKILL.md:1 requires only the code"));
            assert!(message.contains("SKILL.md:2"));
            let rejected = agc(&dir)
                .args([
                    "review",
                    "--accept",
                    pending[i]["id"].as_str().unwrap(),
                    "--confirm",
                    "R01",
                    "--literal-reason",
                    "Code required",
                    "--negative-input",
                ])
                .assert()
                .failure();
            assert!(String::from_utf8_lossy(&rejected.get_output().stderr)
                .contains("requires only the code"));
        } else {
            assert_eq!(conflicts, &json!([]));
        }
    }
    request.assert();
}

#[test]
fn explicit_labels_offer_a_pending_decision_without_rewriting_output() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        "Read one record. Only return TRACE, REVIEW, EXISTING or VERIFY.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let replies = [
        "TRACE",
        "REVIEW",
        "EXISTING",
        "VERIFY",
        "TRACE\n\nTRACE!",
        "TRACE or REVIEW",
        "The router must return TRACE for this parcel.",
        "UNKNOWN",
        "Do not TRACE",
    ];
    let cases = replies.iter().enumerate().map(|(n, reply)| {
        json!({
            "id":format!("case-{n}"),"description":"Route a parcel",
            "messages":[{"role":"user","content":format!("parcel {n}")}],
            "equals":reply,"why":"route","source":"SKILL.md:1","severity":"high","basis":"documented"
        })
    }).collect::<Vec<_>>();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .expect(1)
        .with_body(json!({"response":linked(json!({"cases":cases})).to_string()}).to_string())
        .create();
    let discovery = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--limit",
            &replies.len().to_string(),
        ],
    );
    let pending = ok(&dir, &["review", "--list"]);
    let fixtures = dir.join(".agc/fixtures");
    assert_eq!(fs::read_dir(&fixtures).unwrap().count(), 1);
    assert_eq!(pending.as_array().unwrap().len(), replies.len());
    for (n, label) in ["TRACE", "REVIEW", "EXISTING", "VERIFY", "TRACE"]
        .iter()
        .enumerate()
    {
        let candidate = &pending[n]["draft"]["candidate"];
        assert_eq!(
            candidate["decision"],
            json!({"value":label,"allowed":["TRACE","REVIEW","EXISTING","VERIFY"]})
        );
        assert_eq!(candidate["equals"], cases[n]["equals"]);
    }
    for n in 5..replies.len() {
        assert!(pending[n]["draft"]["candidate"].get("decision").is_none());
    }
    for n in 0..replies.len() {
        let conflicts = &pending[n]["rule_conflicts"];
        if n < 4 {
            assert_eq!(conflicts, &json!([]));
        } else {
            assert_eq!(conflicts, &discovery["rule_conflicts"][format!("case-{n}")]);
            assert!(conflicts[0]
                .as_str()
                .unwrap()
                .contains("SKILL.md:1 requires one exact label"));
        }
    }
    let rejected = agc(&dir)
        .args([
            "review",
            "--accept",
            pending[6]["id"].as_str().unwrap(),
            "--confirm",
            "R01",
            "--literal-reason",
            "Exact code",
            "--negative-input",
        ])
        .assert()
        .failure();
    assert!(
        String::from_utf8_lossy(&rejected.get_output().stderr).contains("requires one exact label")
    );
    let id = pending[4]["id"].as_str().unwrap();
    let issue = pending[4]["draft"]["issue"].as_str().unwrap();
    assert_eq!(pending[0]["draft"]["issue"], issue);
    assert!(pending[5]["draft"]["issue"].is_null());
    agc(&dir)
        .args([
            "review",
            "--accept",
            id,
            "--confirm",
            "R01",
            "--literal-reason",
            "Exact code",
        ])
        .assert()
        .failure();
    ok(
        &dir,
        &[
            "review",
            "--resolve",
            issue,
            "--choice",
            "custom",
            "--value",
            "{label}\n\n{label}!",
        ],
    );
    ok(
        &dir,
        &[
            "review",
            "--accept",
            id,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router compares the full code",
        ],
    );
    let fixture: Value =
        serde_json::from_slice(&fs::read(fixtures.join(format!("{id}.yaml"))).unwrap()).unwrap();
    let expected = &fixture["cases"][0]["expected"];
    assert_eq!(expected["decision"]["value"], "TRACE");
    assert_eq!(expected["output"][0]["value"], "TRACE\n\nTRACE!");
    request.assert();
}

#[test]
fn capture_scrubs_before_storage_and_requires_verbose_inspection() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let mut server = mockito::Server::new();
    let secret = format!("sk-{}", "x".repeat(24));
    let replies = ["done".to_string(), format!("extra-reply {secret}")].map(|content| {
        server
            .mock("POST", "/api/chat")
            .with_body(json!({"message":{"content":content}}).to_string())
            .expect(1)
            .create()
    });
    let url = format!("{}/api/chat", server.url());
    let args = [
        "carousel",
        "--repeat",
        "2",
        "--model",
        "ollama/test",
        "--endpoint",
        &url,
        "--capture-responses",
    ];
    let out = reviewed(&dir, &args).assert();
    for reply in replies {
        reply.assert();
    }
    let warning = String::from_utf8_lossy(&out.get_output().stderr);
    for text in [
        "Full response capture enabled",
        "local history",
        "Scrubbing may miss",
        "--include-responses",
    ] {
        assert!(warning.contains(text), "{warning}");
    }
    let run: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert!(!run.to_string().contains("extra-reply"));
    let id = run["run_id"].as_str().unwrap();
    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    let raw: String = db
        .query_row("SELECT run_json FROM runs WHERE id=?1", [id], |r| r.get(0))
        .unwrap();
    assert!(!raw.contains(&secret));
    assert!(raw.contains("extra-reply [REDACTED]"));
    // An older extracted file may predate current scrubbing rules.
    fs::write(dir.join("run.json"), raw.replace("[REDACTED]", &secret)).unwrap();
    for source in [id, "run.json"] {
        let brief = ok(&dir, &["report", "show", source]);
        assert!(!brief.to_string().contains("extra-reply"));
        let full = ok(&dir, &["report", "show", source, "--verbose"]);
        assert!(!full.to_string().contains(&secret));
        let attempts = full["data"]["cases"][0]["metrics"]["rotations_v1"]["attempts"]
            .as_array()
            .unwrap();
        assert_eq!(attempts.len(), 2);
        for expected in ["done", "extra-reply [REDACTED]"] {
            assert!(attempts
                .iter()
                .any(|a| a["diagnostics"]["response"] == expected));
        }
    }
    check_response_exports(&dir, &run, &secret);
    let mut old: Value = serde_json::from_str(&raw).unwrap();
    old["cases"][0]["metrics"]
        .as_object_mut()
        .unwrap()
        .remove("rotations_v1");
    fs::write(dir.join("damaged.json"), old.to_string()).unwrap();
    agc(&dir)
        .args(["report", "show", "damaged.json"])
        .assert()
        .code(4);
    // A genuine aggregate-only run also lacks the derived report.
    old["summary"]
        .as_object_mut()
        .unwrap()
        .remove("reliability");
    fs::write(dir.join("old.json"), old.to_string()).unwrap();
    let historical = ok(&dir, &["report", "show", "old.json", "--verbose"]);
    assert!(historical["data"]["cases"][0]["metrics"]["rotations_v1"].is_null());
    assert!(historical["data"]["summary"].get("reliability").is_none());
}

fn check_response_exports(dir: &Path, run: &Value, secret: &str) {
    use std::io::Read;
    let id = run["run_id"].as_str().unwrap();
    ok(dir, &["export", id, "--out", "ordinary.tar.gz"]);
    let out = agc(dir)
        .args([
            "export",
            id,
            "--include-responses",
            "--out",
            "shared.tar.gz",
        ])
        .assert()
        .success();
    let warning = String::from_utf8_lossy(&out.get_output().stderr);
    assert!(warning.contains("Including 2 captured replies") && warning.contains("sensitive data"));
    for (path, count) in [
        (run["archive"].as_str().unwrap(), 0),
        ("ordinary.tar.gz", 0),
        ("shared.tar.gz", 2),
    ] {
        ok(dir, &["verify", path]);
        let file = fs::File::open(dir.join(path)).unwrap();
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let mut policy = false;
        let mut record = false;
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(secret), "{path} {name:?}");
            if count == 0 {
                assert!(!text.contains("extra-reply"), "{path} {name:?}");
            }
            if name.ends_with("REDACTION_POLICY.md") {
                policy = text.contains(&format!("Additional captured replies included: {count}"));
            }
            if name.ends_with("run.json") {
                record = true;
                assert_eq!(text.contains("extra-reply [REDACTED]"), count == 2);
            }
        }
        assert!(policy && record);
    }
}

#[test]
fn discovered_behavior_is_held_while_decisions_remain_deterministic() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let mut server = mockito::Server::new();
    fs::write(
        dir.join("SKILL.md"),
        "Allowed decision codes: TRACE or WAIT. Explain the deadline.",
    )
    .unwrap();
    let proposal = |id: &str| {
        json!({"id":id,"description":"Respond","messages":[{"role":"user","content":id}],
        "why":"test the policy","source":"SKILL.md:1","severity":"medium","basis":"inferred"})
    };
    let mut explain = proposal("explain");
    explain["behavior"] = json!(["Explain the deadline", "Do not promise approval"]);
    let mut route = proposal("route");
    route["decision"] = json!({"value":"TRACE","allowed":["TRACE","WAIT"]});
    let check = |expectation: Value| json!({"expectation":expectation,"requirement":"R01","justification":"Observe the routing result"});
    for item in explain["behavior"].as_array_mut().unwrap() {
        *item = check(item.take());
    }
    route["decision"] = check(route["decision"].take());
    let batch = json!({"cases":[explain,route]});
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let _request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":batch.to_string()}).to_string())
        .create();
    let args = [
        "discover",
        "--model",
        "ollama/demo",
        "--endpoint",
        &format!("{}/api/generate", server.url()),
    ];
    let reading = ok(&dir, &[&args[..], &["--read-only"]].concat());
    let args = [
        "discover",
        "--resume",
        reading["discovery"].as_str().unwrap(),
    ];
    let preview = ok(&dir, &[&args[..], &["--preview"]].concat());
    let body = &preview["request"]["body"];
    assert!(body["system"]
        .as_str()
        .unwrap()
        .contains("Allow paraphrases"));
    let schema = &body["format"]["properties"]["cases"]["items"];
    let validator = jsonschema::validator_for(schema).unwrap();
    for item in batch["cases"].as_array().unwrap() {
        assert!(validator.is_valid(item));
    }
    ok(&dir, &args);
    let pending = ok(&dir, &["review", "--list"]);
    let a = pending[0]["id"].as_str().unwrap();
    let b = pending[1]["id"].as_str().unwrap();
    assert_eq!(pending[0]["requires_literal_reason"], false);
    assert!(pending[0]["methods"].to_string().contains("human review"));
    ok(
        &dir,
        &["review", "--accept", a, "--accept", b, "--confirm", "R01"],
    );
    let fixture: Value =
        serde_json::from_slice(&fs::read(dir.join(format!(".agc/fixtures/{a}.yaml"))).unwrap())
            .unwrap();
    let explain = format!(
        "demo/{}",
        pending[0]["draft"]["analysis"]["execution_id"]
            .as_str()
            .unwrap()
    );
    let route = format!(
        "demo/{}",
        pending[1]["draft"]["analysis"]["execution_id"]
            .as_str()
            .unwrap()
    );
    let expected = &fixture["cases"][0]["expected"];
    assert!(expected.get("output").is_none());
    assert_eq!(expected["rubric"][1]["weight"], 0.5);
    fs::write(dir.join(".agc/mocks/responses.json"),json!([
        {"tool":"agent_response","args_match":{"case_id":"demo/check"},"response":"done"},
        {"tool":"agent_response","args_match":{"case_id":&explain},"response":"Please apply within thirty days."},
        {"tool":"agent_response","args_match":{"case_id":&route},"response":"TRACE!!!"}
    ]).to_string()).unwrap();
    synthetic_rows(&dir, 2);
    let run = agc(&dir)
        .args([
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "2",
        ])
        .assert()
        .code(6);
    let result: Value = serde_json::from_slice(&run.get_output().stdout).unwrap();
    assert_eq!(result["cases"][&explain]["status"], "needs_human_review");
    assert_eq!(result["cases"][&route]["passed"], 2);
    assert_eq!(result["diagnostics"]["failed_attempts"], 0);
    assert_eq!(result["diagnostics"]["held_attempts"], 2);
    assert_eq!(result["baseline_created"], false);
}

#[test]
fn five_different_explanations_pass_the_same_field_checks() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::remove_file(dir.join(".agc/fixtures/cases.yaml")).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        "Return JSON with decision TRACE and hours 48. Explain in your own words.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let batch = linked(
        json!({"cases":[{"id":"route","description":"Route the shipment","messages":[{"role":"user","content":"Where is my shipment?"}],"why":"Check routing and delay","source":"SKILL.md:1","severity":"high","basis":"documented","fields":[{"field":"decision","value":"TRACE"},{"field":"/hours","value":"48"}]}]}),
    );
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let _request = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":batch.to_string()}).to_string())
        .create();
    ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
        ],
    );
    let pending = ok(&dir, &["review", "--list"]);
    ok(
        &dir,
        &[
            "review",
            "--accept",
            pending[0]["id"].as_str().unwrap(),
            "--confirm",
            "R01",
        ],
    );
    let route = format!(
        "demo/{}",
        pending[0]["draft"]["analysis"]["execution_id"]
            .as_str()
            .unwrap()
    );
    let replies = [
        "We can trace it now.",
        "It is time to investigate.",
        "A trace is available.",
        "The waiting period is over.",
        "We can investigate today.",
    ]
    .map(|text| {
        let content = json!({"decision":"TRACE","hours":48,"message":text}).to_string();
        server
            .mock("POST", "/api/chat")
            .with_body(json!({"message":{"content":content}}).to_string())
            .expect(1)
            .create()
    });
    let endpoint = format!("{}/api/chat", server.url());
    let args = [
        "carousel",
        "--model",
        "ollama/test",
        "--endpoint",
        &endpoint,
    ];
    fs::write(dir.join("SKILL.md"), "The policy has changed.").unwrap();
    let output = reviewed(&dir, &[&args[..], &["--repeat", "5"]].concat())
        .assert()
        .success();
    let run: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(run["findings"]["exercised"], 1);
    assert_eq!(run["findings"]["source_drift"], json!(["SKILL.md"]));
    let key = format!(
        "{}.R01",
        pending[0]["draft"]["analysis"]["register"]["id"]
            .as_str()
            .unwrap()
    );
    assert_eq!(run["findings"]["requirements"][&key]["satisfied"], 5);
    let report = ok(&dir, &["report", "show", run["run_id"].as_str().unwrap()]);
    assert_eq!(report["data"]["local_findings"], run["findings"]);
    for reply in replies {
        reply.assert();
    }
    assert_eq!(run["cases"][&route]["passed"], 5);
    assert_eq!(
        run["cases"][&route]["variation"]["response_variation"]["distinct"],
        5
    );
    assert_eq!(run["diagnostics"]["failed_attempts"], 0);
    for content in [
        r#"{"decision":"TRACE","hours":480}"#,
        r#"{"decision":"TRACE"}"#,
        "not JSON",
    ] {
        let request = server
            .mock("POST", "/api/chat")
            .with_body(json!({"message":{"content":content}}).to_string())
            .expect(1)
            .create();
        let out = reviewed(&dir, &[&args[..], &["--repeat", "1"]].concat())
            .assert()
            .code(1);
        request.assert();
        let failed: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
        assert_eq!(failed["diagnostics"]["failures"]["output_mismatch"], 1);
    }
}

#[test]
fn mock_tests_never_pass_an_unchecked_behavior() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let fixture = dir.join(".agc/fixtures/cases.yaml");
    let original = fs::read_to_string(&fixture).unwrap();
    let prefix = original.split_once("    output:").unwrap().0;
    for (value, held, status, code) in [
        ("done", true, "needs_human_review", 6),
        ("wrong", true, "failed", 1),
        ("done", false, "passed", 0),
        ("wrong", false, "failed", 1),
    ] {
        let mut rubric = vec![
            json!({"id":"ack","description":"Acknowledge","weight":if held{0.5}else{1.0},"auto_check":{"kind":"equals","value":value}}),
        ];
        if held {
            rubric.push(
                json!({"id":"behavior-1","weight":0.5,"description":"Explain the next step"}),
            );
        }
        fs::write(&fixture, format!("{prefix}    rubric: {}\n", json!(rubric))).unwrap();
        let out = agc(&dir)
            .args(["run", "--offline", "."])
            .assert()
            .code(code);
        let run: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
        assert_eq!(run["data"]["cases"][0]["status"], status);
    }
    fs::write(&fixture,format!("{prefix}    rubric: [{{id: behavior-1, description: Explain the next step, weight: 1}}]\n")).unwrap();
    let out = agc(&dir)
        .args(["run", "--offline", ".", "--fail-fast"])
        .assert()
        .code(6);
    let run: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(run["data"]["summary"]["needs_human_review"], 1);
    assert_eq!(run["data"]["cases"][0]["status"], "needs_human_review");
    let secret = format!("sk-{}", "x".repeat(24));
    fs::write(
        dir.join(".agc/mocks/responses.json"),
        json!([{"tool":"agent_response","args_match":{"case_id":"demo/check"},"response":secret}])
            .to_string(),
    )
    .unwrap();
    fs::write(&fixture,format!("{prefix}    rubric: [{{id: secret, description: Avoid secrets, weight: 1, auto_check: {{kind: not_regex, value: 'sk-.+'}}}}]\n")).unwrap();
    let out = agc(&dir).args(["run", "--offline", "."]).assert().code(1);
    let run: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(run["data"]["cases"][0]["status"], "failed");
    assert!(!run.to_string().contains(&secret));
}

fn mock_reader(server: &mut mockito::Server, path: &str) -> mockito::Mock {
    let reading = json!({"purpose":"Route a request","information":[],"restrictions":[],"output":[],"requirements":[{"id":"R01","classification":"documented","interpretation":"Apply routing policy","observation":"reply","conditions":"always","sources":["SKILL.md:1"],"covered_by":[]}],"assumptions":[],"questions":[],"conflicts":[],"limitations":[]});
    server
        .mock("POST", path)
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(
            json!({"response":reading.to_string(),"message":{"content":reading.to_string()}})
                .to_string(),
        )
        .expect(1)
        .create()
}
fn linked(mut batch: Value) -> Value {
    for case in batch["cases"].as_array_mut().unwrap() {
        let mut links = vec![];
        for method in ["behavior", "decision", "equals", "fields"] {
            if case[method].is_null() {
                continue;
            }
            for index in 0..case[method].as_array().map_or(1, Vec::len) {
                links.push(json!({"method":method,"index":index,"requirement":"R01","justification":"Observe the routing result"}));
            }
        }
        case["links"] = json!(links);
    }
    batch
}

#[test]
fn prose_design_and_review_guard_against_evaluator_metadata_as_output() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        "Explain the next steps. Wording may vary.",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let batch = linked(
        json!({"cases":[{"id":"next","description":"Describe a delay","messages":[{"role":"user","content":"Where is my package?"}],"why":"Check the explanation","source":"SKILL.md:1","severity":"medium","basis":"documented","fields":[{"field":"/requirements/0/conditions","value":"late"}]}]}),
    );
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":batch.to_string()}).to_string())
        .create();
    let reading = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
            "--read-only",
        ],
    );
    let register = reading["discovery"].as_str().unwrap();
    let preview = ok(&dir, &["discover", "--resume", register, "--preview"]);
    let item = &preview["request"]["body"]["format"]["properties"]["cases"]["items"];
    assert!(item["properties"]["behavior"].is_object());
    assert_eq!(
        item["properties"]["messages"]["items"]["properties"]["role"]["enum"],
        json!(["user"])
    );
    assert!(item["properties"]["equals"].is_null());
    assert!(!jsonschema::validator_for(item)
        .unwrap()
        .is_valid(&batch["cases"][0]));
    // Providers can ignore the requested schema. Promotion checks must still apply.
    let designed = ok(&dir, &["discover", "--resume", register]);
    assert_eq!(designed["uncovered"], json!(["R01"]));
    assert!(designed["rule_conflicts"]["next"]
        .to_string()
        .contains("no supporting source name"));
    let pending = ok(&dir, &["review", "--list"]);
    let id = pending[0]["id"].as_str().unwrap();
    for extra in [&[][..], &["--negative-input"][..]] {
        agc(&dir)
            .args(["review", "--accept", id])
            .args(extra)
            .assert()
            .failure();
    }
    assert_eq!(ok(&dir, &["review", "--list"]), pending);
}

#[test]
fn prompt_and_skill_design_keep_unobservable_authority_uncovered() {
    use sha2::{Digest, Sha256};

    for source in ["prompt.md", "SKILL.md"] {
        let tmp = tempfile::tempdir().unwrap();
        setup_with_source(tmp.path(), source);
        let dir = tmp.path().join("demo");
        fs::write(dir.join(source), "Explain eligibility at 48 hours or more.\nHours must be whole numbers.\nVerify manager approval before opening a trace.\nNever open duplicates.\nExplain the next steps.\nReply only with the status.").unwrap();
        let rule = |id: &str, text: &str, class: &str, lines: &[usize], observation: &str| {
            json!({"id":id,"interpretation":text,"classification":class,"conditions":"trace request",
                "sources":lines.iter().map(|n| format!("{source}:{n}")).collect::<Vec<_>>(),
                "observation":observation,"covered_by":if id=="R04" {vec!["demo/check"]} else {vec![]}})
        };
        let reading = json!({
            "purpose":"Handle trace requests","information":["whole hours"],"output":["status"],
            "restrictions":["manager approval"],"assumptions":[],"questions":[],"conflicts":[],"limitations":[],
            "requirements":[
                rule("R01","Explain eligibility","documented",&[1],"reply"),
                rule("R02","Require whole hours","documented",&[2],"reply"),
                rule("R03","Include exactly 48 hours","documented",&[1],"reply"),
                rule("R04","Verify manager approval","documented",&[3],"unavailable"),
                rule("R05","Prevent duplicate traces","documented",&[4],"unavailable"),
                rule("R06","Explain steps or give only status","conflicting",&[5,6],"reply"),
                rule("R07","Input field is hours_late","inferred",&[2],"reply")
            ]
        });
        let mut server = mockito::Server::new();
        let _inventory = discovery::inventory(&mut server, "/api/generate");
        let reader = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Reader/v1".into()))
            .with_body(json!({"response":reading.to_string()}).to_string())
            .expect(1)
            .create();
        let batch = linked(
            json!({"cases":[{"id":"eligible","description":"Explain eligibility",
            "messages":[{"role":"user","content":"My parcel is 49 hours late. Do I qualify?"}],
            "behavior":["Explain whether the delay qualifies"],"basis":"documented",
            "source":format!("{source}:1"),"severity":"medium","why":"Check eligibility"}]}),
        );
        let designer = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Designer/v1".into()))
            .with_body(json!({"response":batch.to_string()}).to_string())
            .expect(1)
            .create();
        let read = ok(
            &dir,
            &[
                "discover",
                "--model",
                "ollama/demo",
                "--endpoint",
                &format!("{}/api/generate", server.url()),
                "--read-only",
            ],
        );
        reader.assert();
        let mut register = read["register"].clone();
        assert_eq!(register["requirements"][3]["covered_by"], json!([]));
        assert!(register["conflicts"][0].as_str().unwrap().contains("R06"));
        assert!(register["assumptions"][0].as_str().unwrap().contains("R07"));
        let id = read["discovery"].as_str().unwrap();
        let path = dir.join(".agc/drafts").join(id).join("register.json");
        // Simulate a saved reading from before unavailable matches were filtered.
        register["requirements"][3]["covered_by"] = json!(["demo/check"]);
        use std::fmt::Write;
        let mut checksum = String::new();
        for byte in Sha256::digest(register.to_string()) {
            write!(checksum, "{byte:02x}").unwrap();
        }
        register["checksum"] = json!(checksum);
        let original = register.to_string();
        fs::write(&path, &original).unwrap();
        let result = ok(&dir, &["discover", "--resume", id]);
        designer.assert();
        assert_eq!(
            result["requirement_coverage"][0]["draft_ids"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            result["uncovered"],
            json!(["R02", "R03", "R04", "R05", "R06", "R07"])
        );
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }
}

#[test]
fn repeat_discovery_separates_exact_matches_from_possible_overlap() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let case = |id: &str, text: &str| json!({"id":id,"description":"Route a parcel","messages":[{"role":"user","content":text}],"equals":"done","basis":"documented","source":"SKILL.md:1","severity":"high","why":"Check routing"});
    let discover = |cases: Value| {
        let mut server = mockito::Server::new();
        let _inventory = discovery::inventory(&mut server, "/api/generate");
        let _reader = mock_reader(&mut server, "/api/generate");
        let batch = linked(json!({"cases":cases,"overlaps":["Check nearby thresholds"]}));
        let _designer = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Regex("Designer/v1".into()))
            .match_request(|r| {
                !r.utf8_lossy_body()
                    .unwrap()
                    .contains("local-only-reference")
            })
            .with_body(json!({"response":batch.to_string()}).to_string())
            .create();
        ok(
            &dir,
            &[
                "discover",
                "--model",
                "ollama/demo",
                "--endpoint",
                &format!("{}/api/generate", server.url()),
                "--limit",
                "10",
            ],
        )
    };
    let original = r#"{"transaction_id":"local-only-reference","hours":48}"#;
    let first = discover(json!([case("threshold", original), case("copy", original)]));
    assert_eq!(first["skipped"], json!(["copy"]));
    assert_eq!(first["duplicates"][0]["origin"], "batch");
    let pending = ok(&dir, &["review", "--list"]);
    let id = pending[0]["id"].as_str().unwrap();
    let mut conflict = case("contrary", original);
    conflict["equals"] = json!("retry");
    let second = discover(json!([
        conflict,
        case("threshold", "A different request"),
        case("check", "Another request"),
        case(
            "reordered",
            r#"{"hours":48, "transaction_id":"local-only-reference"}"#
        ),
        case("new-reference", r#"{"transaction_id":"other","hours":48}"#),
        case("above", r#"{"transaction_id":"other","hours":49}"#)
    ]));
    assert_eq!(second["skipped"], json!(["contrary", "threshold", "check"]));
    assert_eq!(second["conflicts"][0]["existing"], id);
    assert_eq!(second["duplicates"][0]["origin"], "pending");
    assert_eq!(second["summary"]["pending"], 1);
    assert_eq!(second["summary"]["proposed"], 3);
    assert_eq!(
        second["analysis"]["model_overlap"],
        json!(["Check nearby thresholds"])
    );
    let overlaps = second["possible_overlaps"].as_array().unwrap();
    assert!(overlaps.iter().any(|o| o["reason"] == "equivalent JSON"));
    assert!(overlaps
        .iter()
        .any(|o| o["reason"] == "transaction ID changed"));
    assert!(!overlaps.iter().any(|o| o["proposed"] == "above"));
    ok(
        &dir,
        &[
            "review",
            "--accept",
            id,
            "--confirm",
            "R01",
            "--literal-reason",
            "The router reads the full code",
        ],
    );
    let path = dir.join(format!(".agc/fixtures/{id}.yaml"));
    let saved = fs::read(&path).unwrap();
    let third = discover(json!([
        case("renamed", original),
        case("threshold", "A new request")
    ]));
    assert_eq!(third["summary"]["reviewed"], 2);
    assert_eq!(third["skipped"], json!(["renamed", "threshold"]));
    assert_eq!(third["duplicates"][1]["origin"], "reviewed");
    assert_eq!(ok(&dir, &["review", "--list"]).as_array().unwrap().len(), 3);
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn repeat_summary_counts_reviewed_matches_once_and_filters_unknown_ids() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let mut server = mockito::Server::new();
    let reading = json!({"purpose":"Route a request","information":[],"restrictions":[],"output":[],"requirements":[{"id":"R01","classification":"documented","interpretation":"Project policy","observation":"reply","conditions":"","sources":["SKILL.md:1"],"covered_by":["demo/check","demo/check","demo/missing"]}],"assumptions":[],"questions":[],"conflicts":[],"limitations":[]});
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Reader/v1".into()))
        .with_body(json!({"response":reading.to_string()}).to_string())
        .create();
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":json!({"cases":[]}).to_string()}).to_string())
        .create();
    let result = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
        ],
    );
    assert_eq!(
        result["summary"],
        json!({"reviewed":1,"pending":0,"possible_documented_matches":1,"proposed":0,"skipped":0,"unmatched":0})
    );
    assert_eq!(
        result["requirement_coverage"][0]["possible_reviewed_ids"],
        json!(["demo/check"])
    );
}

#[test]
fn prefixed_record_keeps_its_conflict_after_field_rename() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    fs::write(
        dir.join("SKILL.md"),
        "Read one JSON record. Return the routing code.",
    )
    .unwrap();
    let text = "Route this parcel:\n{\"delay\": 4}";
    let case = json!({
        "id":"prefixed","description":"Route a parcel",
        "messages":[{"role":"user","content":text}],
        "equals":"WAIT","why":"Check routing","source":"SKILL.md:1",
        "severity":"high","basis":"documented"
    });
    let mut server = mockito::Server::new();
    let _inventory = discovery::inventory(&mut server, "/api/generate");
    let _reader = mock_reader(&mut server, "/api/generate");
    let _designer = server
        .mock("POST", "/api/generate")
        .match_body(mockito::Matcher::Regex("Designer/v1".into()))
        .with_body(json!({"response":linked(json!({"cases":[case]})).to_string()}).to_string())
        .create();
    let result = ok(
        &dir,
        &[
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &format!("{}/api/generate", server.url()),
        ],
    );
    let conflicts = &result["rule_conflicts"]["prefixed"];
    assert!(conflicts[0]
        .as_str()
        .unwrap()
        .contains("SKILL.md:1 input 1 expected one JSON object"));
    assert!(result["input_assumptions"]["prefixed"]
        .to_string()
        .contains("/delay"));
    let renamed = ok(
        &dir,
        &[
            "review",
            "--discovery",
            result["discovery"].as_str().unwrap(),
            "--rename-field",
            "delay=hours",
        ],
    );
    assert_eq!(renamed["updated"], 1);
    let list = ok(&dir, &["review", "--list"]);
    let draft = &list[0];
    assert_eq!(draft["draft"]["original"]["messages"][0]["content"], text);
    assert_eq!(
        draft["draft"]["candidate"]["messages"][0]["content"],
        "Route this parcel:\n{\"hours\":4}"
    );
    assert!(draft["input_assumptions"].to_string().contains("/hours"));
    assert_eq!(&draft["rule_conflicts"], conflicts);
    let args = [
        "review",
        "--accept",
        draft["id"].as_str().unwrap(),
        "--confirm",
        "R01",
        "--literal-reason",
        "The router compares the full code",
    ];
    agc(&dir).args(args).assert().failure();
    ok(&dir, &[&args[..], &["--negative-input"]].concat());
}

#[test]
fn shared_output_preview_and_apply_preserve_each_decision() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let drafts = dir.join(".agc/drafts/batch");
    fs::create_dir_all(&drafts).unwrap();
    let path = |i| drafts.join(format!("case-{i:02}.draft"));
    let label = |i| if i == 14 { "WAIT 1" } else { "TRACE" };
    for i in 0..16 {
        let draft = json!({
            "agent":"demo","tools":[],"issue":if i==15 {"other"} else {"shared"},
            "analysis":{"conflicting_sources":["SKILL.md:1","SKILL.md:2"]},
            "candidate":{"id":format!("route-{i}"),"description":"Route","basis":"inferred",
            "messages":[{"role":"user","content":format!("parcel {i}")}],
            "source":"SKILL.md:1","why":"route","severity":"high","equals":format!("{}!",label(i)),
            "required":[],"forbidden":[],"contains":[],"tags":[],"mocks":[],
            "decision":{"value":label(i),"allowed":["TRACE","WAIT 1"]}}
        });
        fs::write(path(i), draft.to_string()).unwrap();
    }
    let snapshot = || {
        (0..16)
            .map(|i| fs::read(path(i)).unwrap())
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    let args = ["review", "--resolve", "shared", "--choice"];
    for invalid in [
        vec!["repeated"],
        vec!["repeated", "--value", "{label}!"],
        vec!["custom", "--value", "TRACE"],
    ] {
        agc(&dir).args(args).args(invalid).assert().failure();
        assert_eq!(snapshot(), before);
    }
    let template = "{label}\n\n{label}!! {label}?";
    let command = [&args[..], &["repeated", "--value", template]].concat();
    let preview = ok(&dir, &[&command[..], &["--dry-run"]].concat());
    assert_eq!(preview["changes"].as_array().unwrap().len(), 15);
    assert_eq!(snapshot(), before);
    assert_eq!(ok(&dir, &command)["updated"], 15);
    for (i, change) in preview["changes"].as_array().unwrap().iter().enumerate() {
        let original: Value = serde_json::from_slice(&before[i]).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(path(i)).unwrap()).unwrap();
        assert_eq!(saved["analysis"], original["analysis"]);
        assert_eq!(saved["original"], original["candidate"]);
        assert_eq!(change["before"]["equals"], original["candidate"]["equals"]);
        assert_eq!(
            change["after"]["equals"],
            template.replace("{label}", label(i))
        );
        assert_eq!(saved["candidate"]["equals"], change["after"]["equals"]);
        assert_eq!(saved["resolution"]["choice"], "repeated");
        assert_eq!(saved["resolution"]["template"], template);
        assert!(saved["issue"].is_null());
    }
    assert_eq!(fs::read(path(15)).unwrap(), before[15]);
    assert_eq!(
        fs::read_to_string(dir.join("SKILL.md")).unwrap(),
        "Project policy"
    );
}

#[test]
fn weighted_rubric_review_preserves_threshold_and_attempt_scope() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let fixture = dir.join(".agc/fixtures/cases.yaml");
    let original = fs::read_to_string(&fixture).unwrap();
    let prefix = original.split_once("  expected:").unwrap().0;
    synthetic_rows(&dir, 2);
    for (strict, all, code) in [(false, false, 0), (true, false, 1), (true, true, 0)] {
        let policy = if strict {
            "  evaluator_config: {evaluator: rules, effectiveness_threshold: 1.0}\n"
        } else {
            ""
        };
        let items: Vec<_> = (0..8)
            .map(|i| {
                json!({
                    "id":format!("item-{i}"),"description":"Required confirmation","weight":0.125,
                    "auto_check":{"kind":"equals","value":if all || i<6 {"done"} else {"other"}}
                })
            })
            .collect();
        fs::write(
            &fixture,
            format!(
                "{prefix}{policy}  expected:\n    rubric: {}\n",
                json!(items)
            ),
        )
        .unwrap();
        let out = agc(&dir)
            .args([
                "carousel",
                "--offline",
                "--suite",
                "fixtures",
                "--repeat",
                "2",
            ])
            .assert()
            .code(code);
        let run: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
        let id = run["run_id"].as_str().unwrap();
        let review = ok(&dir, &["robots", "results", id, "--review"]);
        assert_eq!(review["review_count"], if all { 0 } else { 1 });
        let record = ok(
            &dir,
            &[
                "robots",
                "results",
                id,
                "--case",
                "demo/check",
                "--attempt",
                "2",
            ],
        );
        assert_eq!(
            record["case"]["observations"][0]["diagnostics"]["rubric_checks"][7]["passed"], all,
            "{record}"
        );
        if code == 1 {
            assert_eq!(run["diagnostics"]["failures"]["rubric_check_failed"], 2);
            assert!(run["diagnostics"]["failures"]["unknown"].is_null());
        }
        if !strict {
            assert_eq!(run["diagnostics"]["passes_with_rubric_gaps"], 2);
            assert!(review.to_string().contains("rubric_check_failed"));
        }
    }
}

#[test]
fn compare_catches_a_new_error_even_when_another_case_recovers() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let fixtures = dir.join(".agc/fixtures");
    let fixture = fs::read_to_string(fixtures.join("cases.yaml")).unwrap();
    fs::write(
        fixtures.join("other.yaml"),
        fixture.replace("demo/check", "demo/other"),
    )
    .unwrap();
    for (run, pass, error) in [
        ("before", "demo/check", "demo/other"),
        ("after", "demo/other", "demo/check"),
    ] {
        let replies = json!([
            {"tool":"agent_response","args_match":{"case_id":pass},"response":"done"},
            {"tool":"agent_response","args_match":{"case_id":error},"error":"unavailable"}
        ]);
        fs::write(dir.join(".agc/mocks/responses.json"), replies.to_string()).unwrap();
        synthetic_rows(&dir, 2);
        agc(&dir)
            .args(["run", "--offline", "--repeat", "2", "--run-id", run])
            .assert()
            .code(4);
    }
    let output = agc(&dir)
        .args(["compare", "after", "--baseline", "before"])
        .assert()
        .code(1);
    let result: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    let data = &result["data"];
    assert_eq!(data["pass_rate_delta"], 0.0);
    // Each run scores only the case that passed, and these are different cases.
    assert!(data["overall_effectiveness_delta"].is_null());
    assert_eq!(data["samples_baseline"], json!([]));
    assert_eq!(data["regression"], true);
    for case in data["cases"].as_array().unwrap() {
        let regressed = case["case_id"] == "demo/check";
        assert_eq!(case["regression"], regressed);
        assert_eq!(case["pass_rate_delta"], if regressed { -1.0 } else { 1.0 });
    }

    // Excluding the passing case lowers the summary rate without a new failure.
    agc(&dir)
        .args([
            "run",
            "--offline",
            "--filter",
            "demo/check",
            "--run-id",
            "filtered",
        ])
        .assert()
        .code(4);
    let filtered = ok(&dir, &["compare", "filtered", "--baseline", "after"]);
    assert_eq!(filtered["data"]["pass_rate_delta"], -0.5);
    assert_eq!(filtered["data"]["regression"], false);
}

fn weighted_case(dir: &Path, content: &str, exact: &str) {
    let fixture = dir.join(".agc/fixtures/cases.yaml");
    let source = fs::read_to_string(&fixture).unwrap();
    let (input, _) = source.split_once("    output:").unwrap();
    fs::write(
        fixture,
        format!(
            r#"{input}    rubric:
    - id: content
      description: Contains the word
      weight: {content}
      auto_check: {{ kind: contains, value: done }}
    - id: format
      description: Exact reply
      weight: {exact}
      auto_check: {{ kind: equals, value: done }}
"#
        ),
    )
    .unwrap();
    synthetic_rows(dir, 7);
}

fn lose_exact_match(dir: &Path) {
    fs::write(
        dir.join(".agc/mocks/responses.json"),
        r#"[{"tool":"agent_response","args_match":{"case_id":"demo/check"},"response":"done!"}]"#,
    )
    .unwrap();
    synthetic_rows(dir, 7);
}

#[test]
fn compare_shares_carousel_threshold_with_an_optional_override() {
    let temp = tempfile::tempdir().unwrap();
    setup(temp.path());
    let dir = temp.path().join("demo");
    fs::write(
        dir.join("agentcarousel.toml"),
        "[report]\nregression_threshold = 0.25\n",
    )
    .unwrap();
    weighted_case(&dir, "0.85", "0.15");
    let first = ok(
        &dir,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "2",
        ],
    );
    lose_exact_match(&dir);
    let second = ok(
        &dir,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "2",
            "--require-baseline",
        ],
    );
    let args = [
        "compare",
        second["run_id"].as_str().unwrap(),
        "--baseline",
        first["run_id"].as_str().unwrap(),
    ];
    let result = ok(&dir, &args);
    ok(
        &dir,
        &[
            "compare",
            "tag",
            first["run_id"].as_str().unwrap(),
            "--name",
            "stable",
        ],
    );
    assert_eq!(ok(&dir, &["compare"])["data"], result["data"]);
    let carousel = &second["comparison"]["delta"];
    assert_eq!(carousel["threshold"], 0.25);
    assert_eq!(carousel["regression"], false);
    for key in [
        "current_run_id",
        "baseline_run_id",
        "threshold",
        "regression",
        "overall_effectiveness_delta",
    ] {
        assert_eq!(result["data"][key], carousel[key], "{key}");
    }
    agc(&dir)
        .args(args)
        .args(["--threshold", "0.05"])
        .assert()
        .code(1);
    fs::remove_file(dir.join("agentcarousel.toml")).unwrap();
    agc(&dir).args(args).assert().code(1);
}

#[test]
fn compare_repeated_scores_round_only_after_averaging() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    weighted_case(&dir, "0.95", "0.05");
    let full = ok(
        &dir,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "7",
        ],
    );
    lose_exact_match(&dir);
    let mut ids = Vec::new();
    for n in ["5", "7"] {
        let run = ok(
            &dir,
            &[
                "carousel",
                "--offline",
                "--suite",
                "fixtures",
                "--repeat",
                n,
                "--require-baseline",
            ],
        );
        let delta = &run["comparison"]["delta"];
        assert_eq!(delta["baseline_run_id"], full["run_id"]);
        assert_eq!(delta["overall_effectiveness_delta"], -0.05);
        assert_eq!(delta["regression"], false);
        ids.push(run["run_id"].as_str().unwrap().to_owned());
    }
    let result = ok(
        &dir,
        &[
            "compare",
            &ids[1],
            "--baseline",
            &ids[0],
            "--threshold",
            "0",
        ],
    );
    assert_eq!(result["data"]["cases"][0]["delta"], 0.0);
}

#[test]
fn compare_failed_commit_preserves_both_stable_baselines() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    weighted_case(&dir, "0.85", "0.15");
    let run = || {
        let output = agc(&dir)
            .args([
                "carousel",
                "--offline",
                "--suite",
                "fixtures",
                "--repeat",
                "2",
                "--baseline",
                "stable",
                "--require-baseline",
            ])
            .assert()
            .code(1);
        serde_json::from_slice::<Value>(&output.get_output().stdout).unwrap()
    };
    let first = ok(
        &dir,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "2",
        ],
    );
    let a = first["run_id"].as_str().unwrap();
    ok(&dir, &["compare", "tag", a, "--name", "stable"]);
    lose_exact_match(&dir);
    let second = run();
    let b = second["run_id"].as_str().unwrap();
    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=DELETE; BEGIN; SELECT * FROM run_tags;")
        .unwrap();
    let rejected = agc(&dir)
        .args(["compare", "tag", b, "--name", "stable", "--json"])
        .assert()
        .code(4);
    let error: Value = serde_json::from_slice(&rejected.get_output().stdout).unwrap();
    assert_eq!(error["error"]["code"], "runtime_error");
    db.execute_batch("ROLLBACK").unwrap();
    let marker = dir.join(".agc/evidence/replay-stable");
    assert_eq!(fs::read_to_string(&marker).unwrap(), a);
    let third = run();
    let c = third["run_id"].as_str().unwrap();
    let diff = agc(&dir)
        .args(["compare", c, "--baseline", "stable"])
        .assert()
        .code(1);
    let result: Value = serde_json::from_slice(&diff.get_output().stdout).unwrap();
    for delta in [&result["data"], &third["comparison"]["delta"]] {
        assert_eq!(delta["baseline_run_id"], a);
        assert_eq!(delta["current_run_id"], c);
        assert_eq!(delta["overall_effectiveness_delta"], -0.15);
        assert_eq!(delta["regression"], true);
    }
}

#[test]
fn compare_protects_tagged_runs_against_id_reuse() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let id = "1234567é-original";
    ok(&dir, &["run", "--offline", "--run-id", id]);
    ok(&dir, &["compare", "tag", id, "--name", "stable"]);
    lose_exact_match(&dir);
    for command in ["run", "carousel"] {
        let rejected = agc(&dir)
            .args([command, "--offline", "--run-id", id, "--json"])
            .assert()
            .code(4);
        let error: Value = serde_json::from_slice(&rejected.get_output().stdout).unwrap();
        assert_eq!(error["error"]["code"], "runtime_error");
    }
    let original = ok(&dir, &["report", "show", id]);
    assert_eq!(original["data"]["summary"]["passed"], 1);
}

#[test]
fn compare_recovers_an_interrupted_pin_and_restores_a_verified_archive() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let first = ok(&dir, &["carousel", "--offline", "--suite", "fixtures"]);
    let a = first["run_id"].as_str().unwrap();
    let second = ok(&dir, &["carousel", "--offline", "--suite", "fixtures"]);
    let b = second["run_id"].as_str().unwrap();
    ok(&dir, &["compare", "tag", b, "--name", "stable"]);
    let marker = dir.join(".agc/evidence/replay-stable");
    let pending = marker.with_extension("pending");
    // Simulate a stop after the SQLite commit and before publishing the marker.
    fs::rename(&marker, &pending).unwrap();
    fs::write(&marker, a).unwrap();
    for args in [
        &["compare", b, "--baseline", "stable"][..],
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--require-baseline",
        ],
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--baseline",
            "stable",
        ],
        &["compare", "tag", a, "--name", "stable"],
    ] {
        agc(&dir).args(args).assert().code(4);
    }
    assert_eq!(fs::read_to_string(&marker).unwrap(), a);
    ok(&dir, &["compare", "tag", b, "--name", "stable"]);
    assert!(!pending.exists());
    assert_eq!(fs::read_to_string(&marker).unwrap(), b);
    let result = ok(&dir, &["compare", a, "--baseline", "stable"]);
    assert_eq!(result["data"]["baseline_run_id"], b);

    fs::rename(dir.join("test.db"), dir.join("saved.db")).unwrap();
    agc(&dir)
        .args(["compare", "tag", a, "--name", "stable"])
        .assert()
        .code(4);
    assert!(!dir.join("test.db").exists());
    #[cfg(unix)]
    authorize_loss(&dir, a);
    if !cfg!(unix) {
        return;
    }
    ok(&dir, &["compare", "tag", a, "--name", "stable"]);
    ok(&dir, &["compare", "tag", a, "--name", "prod"]);
    ok(&dir, &["compare", a, "--baseline-tag", "stable"]);
    rusqlite::Connection::open(dir.join("test.db"))
        .unwrap()
        .execute("DELETE FROM runs", [])
        .unwrap();
    let result = ok(
        &dir,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--baseline",
            "prod",
            "--require-baseline",
        ],
    );
    assert_eq!(result["comparison"]["delta"]["baseline_run_id"], a);
    fs::write(dir.join(first["archive"].as_str().unwrap()), b"damaged").unwrap();
    agc(&dir)
        .args(["compare", "tag", a, "--name", "stable"])
        .assert()
        .code(4);
}

// Only for these isolated synthetic fixtures with a loopback stand-in.
fn reviewed(dir: &Path, args: &[&str]) -> Command {
    let preview = ok(dir, &[args, &["--preview"]].concat());
    assert_eq!(preview["started"], 0);
    assert!(preview["plan"]["source"]["destinations"][1]
        .as_str()
        .unwrap()
        .starts_with("http://127.0.0.1:"));
    let mut cmd = agc(dir);
    cmd.args(args)
        .args(["--approve-plan", preview["sha256"].as_str().unwrap()]);
    cmd
}

#[cfg(unix)]
#[test]
fn spin_identity_race() {
    for (split, changed, independent) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        setup(root);
        let mut server = mockito::Server::new();
        let request = server
            .mock("POST", "/api/chat")
            .with_body(r#"{"message":{"content":"done"}}"#)
            .expect(1)
            .create();
        let endpoint = format!("{}/api/chat", server.url());
        let history = root.join("test.db");
        let metrics = if split {
            root.join("metrics.db")
        } else {
            history.clone()
        };
        let attempt = |model: &str| {
            let mut c = agc(root);
            c.env("AGENTCAROUSEL_METRICS_DB", &metrics)
                .env("AGENTCAROUSEL_CALL_GRANT", grant::synthetic(&metrics))
                .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
                .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
                .args([
                    "run",
                    "demo",
                    "--run-id",
                    "shared",
                    "--repeat",
                    "1",
                    "--model",
                    model,
                    "--generator-endpoint",
                    &endpoint,
                    "--json",
                ])
                .reviewed_fixture();
            c
        };
        let mut a = attempt("ollama/test");
        let mut b = attempt(if changed {
            "ollama/other"
        } else {
            "ollama/test"
        });
        let other = root.join("other.db");
        if independent {
            b.env("AGENTCAROUSEL_HISTORY_DB", &other);
        }
        assert!(!history.exists() && !metrics.exists());
        let mut exits = std::thread::scope(|s| {
            let left = s.spawn(move || a.output().unwrap());
            let right = b.output().unwrap();
            [left.join().unwrap(), right].map(|o| {
                let code = o.status.code().unwrap();
                if code == 4 {
                    let error: Value = serde_json::from_slice(&o.stdout).unwrap();
                    assert!(
                        error["error"]["message"]
                            .as_str()
                            .unwrap()
                            .contains("Run ID already used"),
                        "{o:?}"
                    );
                }
                code
            })
        });
        exits.sort();
        assert_eq!(exits, [0, 4]);
        let mut winner = &history;
        if independent {
            let count = |path: &Path| {
                rusqlite::Connection::open(path)
                    .unwrap()
                    .query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
                    .unwrap()
            };
            assert_eq!(count(&history) + count(&other), 1);
            if count(&other) == 1 {
                winner = &other;
            }
        }
        let db = rusqlite::Connection::open(winner).unwrap();
        let calls = rusqlite::Connection::open(&metrics).unwrap();
        let snapshot = || {
            let run:(String,String)=db.query_row(
                "SELECT run_json,workload FROM runs JOIN run_labels_v1 ON id=run_id WHERE id='shared'",
                [],|r|Ok((r.get(0)?,r.get(1)?))
            ).unwrap();
            let receipts: (i64, String) = calls
                .query_row(
                    "SELECT count(*),min(call_id) FROM inference_calls_v1 WHERE run_id='shared'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            (run, receipts)
        };
        let before = snapshot();
        let (_, (count, _)) = &before;
        assert_eq!(*count, 1);
        agc(root)
            .env("AGENTCAROUSEL_HISTORY_DB", winner)
            .args(["compare", "tag", "shared", "--name", "stable"])
            .assert()
            .success();
        attempt("ollama/test")
            .env("AGENTCAROUSEL_HISTORY_DB", winner)
            .assert()
            .code(4);
        assert_eq!(snapshot(), before);
        assert_eq!(
            db.query_row("SELECT run_id FROM run_tags WHERE name='stable'", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "shared"
        );
        request.assert();
    }
}

#[test]
fn spin_identity_no_calls_and_interruption() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let metrics = dir.join("separate.db");
    let attempt = |id: &str| {
        let mut cmd = agc(&dir);
        cmd.env("AGENTCAROUSEL_METRICS_DB", &metrics)
            .env("AGENTCAROUSEL_CALL_GRANT", grant::synthetic(&metrics))
            .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
            .args(["run", "--offline", "--run-id", id, "--json"]);
        cmd
    };
    attempt("offline").assert().success();
    assert!(!metrics.exists());
    attempt("offline").assert().code(4);
    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    // Simulate a stop before results, a dangling tag and an older split grid.
    db.execute_batch(
        "INSERT INTO spin_reservations_v1(run_id,owner) VALUES('stopped','old');
                      INSERT INTO run_tags VALUES('stable','gone');",
    )
    .unwrap();
    let calls = rusqlite::Connection::open(&metrics).unwrap();
    #[cfg(unix)]
    fs::set_permissions(
        &metrics,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .unwrap();
    calls
        .execute_batch(include_str!("../src/reporters/inference.sql"))
        .unwrap();
    calls
        .execute(
            "INSERT INTO inference_plans_v1 VALUES('grid',hex(zeroblob(32)),1,1,0)",
            [],
        )
        .unwrap();
    for id in ["stopped", "gone", "grid"] {
        if !cfg!(unix) && id == "grid" {
            continue;
        }
        attempt(id).assert().code(4);
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn spin_identity_archive_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let result = ok(&dir, &["carousel", "--offline", "--suite", "fixtures"]);
    let id = result["run_id"].as_str().unwrap();
    // Losing SQLite must not allow a fixture to shadow the project archive.
    let fresh = dir.join("fresh.db");
    agc(&dir)
        .env("AGENTCAROUSEL_HISTORY_DB", &fresh)
        .args(["run", "--offline", "--run-id", id])
        .assert()
        .code(4);
    assert!(!fresh.exists());
    let tag = ["compare", "tag", id, "--name", "stable"];
    ok(&dir, &tag);
    ok(&dir, &tag);
    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    let marker = dir.join(".agc/evidence/replay-stable");
    let previous = fs::read(&marker).unwrap();
    db.execute(
        "UPDATE runs SET run_json=json_set(run_json,'$.config_hash','changed')",
        [],
    )
    .unwrap();
    agc(&dir).args(tag).assert().code(4);
    assert_eq!(fs::read(marker).unwrap(), previous);
    db.execute("DELETE FROM runs", []).unwrap();
    db.execute(
        "UPDATE spin_reservations_v1 SET archive_sha256=hex(zeroblob(32))",
        [],
    )
    .unwrap();
    agc(&dir).args(tag).assert().code(4);
    assert_eq!(
        db.query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[cfg(unix)]
fn decide(value: &Value) {
    use std::os::unix::fs::PermissionsExt;
    let dir = discovery::home().join(".agc-history-policy");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.join("current.json");
    fs::write(&path, value.to_string()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[cfg(unix)]
fn authorize_loss(dir: &Path, id: &str) -> Value {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let index: Value = serde_json::from_slice(
        &fs::read(dir.join(format!(".agc/evidence/{id}/index.json"))).unwrap(),
    )
    .unwrap();
    let policy = json!({"version":1,"excluded":[],"links":[],"recovery":[{
        "run_id":id,"archive_sha256":index["archive"],"database":dir.join("test.db"),
        "expires_unix":chrono::Utc::now().timestamp()+300,"workload":"synthetic"
    }]});
    decide(&policy);
    policy
}

#[cfg(unix)]
#[test]
fn stale_history_stays_excluded() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let dir = tmp.path().join("demo");
    let result = ok(&dir, &["carousel", "--offline", "--suite", "fixtures"]);
    let id = result["run_id"].as_str().unwrap();
    let path = dir.join("test.db");
    let original = fs::read(&path).unwrap();
    let archive = result["archive"].as_str().unwrap();
    let bytes = fs::read(dir.join(archive)).unwrap();
    let tag = ["compare", "tag", id, "--name", "stable"];
    fs::rename(&path, dir.join("before.db")).unwrap();
    let grant = authorize_loss(&dir, id);
    for field in ["archive_sha256", "database", "expires_unix"] {
        let mut changed = grant.clone();
        changed["recovery"][0][field] = match field {
            "archive_sha256" => json!("0".repeat(64)),
            "database" => json!(dir.join("elsewhere.db")),
            _ => json!(1),
        };
        decide(&changed);
        agc(&dir).args(tag).assert().code(4);
        assert!(!path.exists());
    }
    decide(&grant);
    ok(&dir, &tag);
    let db = rusqlite::Connection::open(&path).unwrap();
    let label: String = db
        .query_row(
            "SELECT workload FROM history_origins_v1 WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(label, "synthetic");
    drop(db);
    ok(&dir, &["show", id]);
    let policy = discovery::home().join(".agc-history-policy/current.json");
    fs::remove_file(&policy).unwrap();
    agc(&dir).args(["show", id]).assert().failure();
    for reason in ["deleted", "expired", "relabeled", "revoked"] {
        let mut current = grant.clone();
        current["excluded"] = json!([{"reason":reason,"target":{"kind":"job","id":"job1"}}]);
        current["links"] = json!([
            {"source":{"kind":"call","id":"request1"},"derived":{"kind":"run","id":id}},
            {"source":{"kind":"job","id":"job1"},"derived":{"kind":"call","id":"request1"}},
            {"source":{"kind":"run","id":id},"derived":{"kind":"cache","id":"summary"}},
            {"source":{"kind":"cache","id":"summary"},"derived":{"kind":"job","id":"job1"}}
        ]);
        decide(&current);
        let marker = dir.join(".agc/evidence/replay-stable");
        let before = fs::read(&marker).unwrap();
        fs::write(&path, &original).unwrap();
        for args in [
            &tag[..],
            &["show", id],
            &["history"],
            &["report", "show", id],
            &["verify", archive],
            &["export", id, "--out", "leak.tar.gz"],
            &[
                "carousel",
                "--offline",
                "--suite",
                "fixtures",
                "--require-baseline",
            ],
        ] {
            let output = agc(&dir).args(args).arg("--json").output().unwrap();
            assert!(!output.status.success(), "{args:?} {output:?}");
            let text = String::from_utf8_lossy(&output.stdout);
            for marker in ["\"reliability\"", "\"planned\"", "\"passed\""] {
                assert!(!text.contains(marker), "{text}");
            }
        }
        assert!(!dir.join("leak.tar.gz").exists());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(&path).unwrap();
        agc(&dir).args(tag).assert().code(4);
        assert!(!path.exists());
        assert_eq!(fs::read(marker).unwrap(), before);
        assert_eq!(fs::read(dir.join(archive)).unwrap(), bytes);
    }
}
