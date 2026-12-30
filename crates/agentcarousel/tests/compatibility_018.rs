//! Black-box contracts for scripts and projects that worked with 0.18.0.
//! Keep the inputs independent of the current init, history and export writers.
#[path = "support/fixture_review.rs"]
mod fixture_review;
use assert_cmd::Command;
use fixture_review::FixtureReview;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const CASES: &str = r#"schema_version: 1
skill_or_agent: route
cases:
  - id: route/open
    input:
      messages:
        - role: user
          content: Route an open case.
    expected:
      output:
        - kind: equals
          value: ACTIVE
"#;
const PROJECT: &str = "version = 1\ninstructions = \"policy.md\"\n";
const POLICY: &str = "Return the status code.";

fn agc(root: &Path, args: &[&str], exit: i32) -> Value {
    let mut cmd = Command::cargo_bin("agc").unwrap();
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .env("CI", "1")
        .arg("--json")
        .args(args);
    if args.contains(&"--agent-url") || args.contains(&"--config") {
        cmd.reviewed_fixture();
    }
    let out = cmd.assert().code(exit);
    serde_json::from_slice(&out.get_output().stdout).unwrap()
}

fn record(dir: &Path, reply: &str) {
    fs::create_dir_all(dir).unwrap();
    let mocks = json!([{
        "tool": "agent_response", "args_match": {"case_id": "route/open"}, "response": reply
    }]);
    let mut rows = vec![mocks[0].clone()];
    for n in 1..=5 {
        let mut row = mocks[0].clone();
        row["args_match"]["repetition"] = json!(n);
        rows.push(row)
    }
    fs::write(dir.join("answers.json"), json!(rows).to_string()).unwrap();
}

fn skill(root: &Path) {
    fs::create_dir_all(root.join(".agc/fixtures")).unwrap();
    fs::write(root.join(".agc/fixtures/cases.yaml"), CASES).unwrap();
    fs::write(root.join(".agc/project.toml"), PROJECT).unwrap();
    fs::write(root.join("policy.md"), POLICY).unwrap();
}

#[test]
fn legacy_config_and_script_exits() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let config = p.join("agentcarousel.toml");
    fs::write(
        &config,
        r#"[runner]
mock_dir = "recordings"
offline = true
[eval]
default_evaluator = "rules"
"#,
    )
    .unwrap();
    fs::write(p.join("cases.yaml"), CASES).unwrap();
    let valid = agc(p, &["validate", "cases.yaml"], 0);
    assert_eq!(valid["data"]["atf_summary"]["total_cases"], 1);

    for (reply, exit, status) in [("ACTIVE", 0, "passed"), ("ACTIVE!", 1, "failed")] {
        record(&p.join("recordings"), reply);
        let result = agc(p, &["run", "--offline", "cases.yaml"], exit);
        // The command completed even when the recorded answer failed the check.
        assert_eq!(result["ok"], true);
        assert_eq!(result["command"], "carousel");
        let run = &result["data"];
        assert_eq!(run["runner_offline"], true);
        assert_eq!(run["subject"]["generation_mode"], "mock");
        assert_eq!(run["cases"][0]["trace"]["final_output"], reply);
        assert_eq!(run["cases"][0]["status"], status);
    }
    fs::write(p.join("bad.yaml"), "cases: [").unwrap();
    for (args, exit, code) in [
        (&["validate", "bad.yaml"][..], 2, "validation_failed"),
        (
            &[
                "carousel",
                "--offline",
                "--suite",
                "fixtures",
                "--repeat",
                "0",
            ],
            2,
            "invalid_args",
        ),
        (&["verify", "absent.tar.gz"], 4, "runtime_error"),
        (&["run", "--offline", "absent.yaml"], 5, "not_found"),
    ] {
        let result = agc(p, args, exit);
        assert_eq!(result["ok"], false);
        assert_eq!(result["error"]["code"], code);
    }
    fs::write(config, "[runner]\nconcurrency = \"one\"\n").unwrap();
    let bad = agc(p, &["run", "--offline", "cases.yaml"], 3);
    assert_eq!(bad["error"]["code"], "config_error");
    assert!(bad["error"]["message"]
        .as_str()
        .unwrap()
        .contains("agentcarousel.toml"));
}

#[test]
fn version_one_replay_preserves_the_baseline_and_failed_attempts() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    skill(p);
    let mocks = p.join(".agc/mocks");
    record(&mocks, "ACTIVE");
    let required = [
        "carousel",
        "--offline",
        "--suite",
        "fixtures",
        "--require-baseline",
    ];
    let missing = agc(p, &required, 4);
    assert_eq!(missing["code"], "project_error");
    assert!(missing["message"].as_str().unwrap().contains("baseline"));

    let first = agc(
        p,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--repeat",
            "5",
        ],
        0,
    );
    let id = first["run_id"].as_str().unwrap();
    assert_eq!(first["mode"], "replay");
    assert_eq!(first["rotations"], 5);
    assert_eq!(first["cases"]["route/open"]["passed"], 5);
    assert_eq!(first["baseline_created"], true);
    let original = p.join(first["archive"].as_str().unwrap());
    let bytes = fs::read(&original).unwrap();

    // Change only the answer. The policy and the test stay the same.
    record(&mocks, "ACTIVE!");
    let failed = agc(
        p,
        &[
            "carousel",
            "--offline",
            "--suite",
            "fixtures",
            "--require-baseline",
            "--repeat",
            "2",
        ],
        1,
    );
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["regression"], true);
    assert_eq!(failed["comparison"]["delta"]["baseline_run_id"], id);
    assert_eq!(failed["baseline_created"], false);
    assert_eq!(
        fs::read_to_string(p.join(".agc/evidence/replay-baseline")).unwrap(),
        id
    );
    assert_eq!(fs::read(original).unwrap(), bytes);
    let rows = failed["cases"]["route/open"]["observations"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 2);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["number"], i + 1);
        assert_eq!(row["status"], "failed");
        assert_eq!(row["diagnostics"]["failures"], json!(["output_mismatch"]));
        assert_eq!(row["observed_calls"], json!([]));
        assert_eq!(row["diagnostics"]["tools_observable"], false);
    }

    // The archive can verify even when the evaluation failed.
    for (result, status) in [(&first, "pass"), (&failed, "fail")] {
        let verified = agc(p, &["verify", result["archive"].as_str().unwrap()], 0);
        assert_eq!(verified["data"]["status"], "integrity_only");
        assert_eq!(verified["data"]["conformance"], "conformant");
        assert_eq!(verified["data"]["evaluation"], status);
    }
    let older = agc(p, &["robots", "results", id, "--require-outcomes"], 3);
    assert_eq!(older["run"], id);
    assert_eq!(older["status"], "pass");
    assert_eq!(
        older["outcome_gate"]["reasons"],
        json!(["no_outcome_checks"])
    );
    assert_eq!(
        fs::read_to_string(p.join(".agc/project.toml")).unwrap(),
        PROJECT
    );
    assert_eq!(
        fs::read_to_string(p.join(".agc/fixtures/cases.yaml")).unwrap(),
        CASES
    );
    assert_eq!(fs::read_to_string(p.join("policy.md")).unwrap(), POLICY);

    fs::write(
        p.join(".agc/project.toml"),
        PROJECT.replace("policy.md", "../policy.md"),
    )
    .unwrap();
    let invalid = agc(p, &["run", "--offline", "."], 4);
    assert_eq!(invalid["code"], "project_error");
    assert!(invalid["message"]
        .as_str()
        .unwrap()
        .contains("project-relative"));
}

#[test]
fn configured_generate_keeps_the_project_prompt_and_response_contract() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    skill(p);
    let mut server = mockito::Server::new();
    let endpoint = format!("{}/api/generate", server.url());
    let config = format!(
        "[generator]\nmodel = \"ollama/route:small\"\nmax_tokens = 24\nendpoint = \"{endpoint}\"\n"
    );
    fs::write(p.join("agentcarousel.toml"), &config).unwrap();
    let settings = agc(p, &["config", "--show"], 0);
    assert_eq!(settings["generator"]["endpoint"], endpoint);
    assert_eq!(settings["generator"]["model_source"], "agentcarousel.toml");

    // Only this loopback stand-in can supply the expected reply.
    let request = json!({
        "model": "route:small",
        "prompt": "Return the status code.\n\n[user] Route an open case.\n\n",
        "stream": false, "think": false, "keep_alive": "10m",
        "options": {"num_predict": 24}
    });
    for (reply, exit, status) in [
        (json!({"response":"ACTIVE","done":true}), 0, "passed"),
        (json!({"response":"ACTIVE!","done":true}), 1, "failed"),
        (json!({"done":true}), 4, "error"),
    ] {
        let mock = server
            .mock("POST", "/api/generate")
            .match_body(mockito::Matcher::Json(request.clone()))
            .with_body(reply.to_string())
            .expect(1)
            .create();
        let result = agc(
            p,
            &["run", "--config", "agentcarousel.toml", "--repeat", "1"],
            exit,
        );
        mock.assert();
        mock.remove();
        let run = &result["data"];
        assert_eq!(result["ok"], true);
        assert_eq!(run["summary"]["generator_model"], "ollama/route:small");
        assert_eq!(run["subject"]["system_prompt"]["path"], "policy.md");
        let case = &run["cases"][0];
        assert_eq!(case["status"], status);
        let row = &case["metrics"]["rotations_v1"]["attempts"][0];
        assert_eq!(row["status"], status);
        assert_eq!(case["trace"]["final_output"], reply["response"]);
        if status == "error" {
            assert!(case["error"].as_str().unwrap().contains("missing output"));
            assert_eq!(row["diagnostics"]["failures"], json!(["execution_error"]));
            assert!(case.get("eval_scores").is_none());
        } else {
            assert_eq!(case["trace"]["steps"][0]["source"], "observed");
            assert_eq!(row["diagnostics"]["tools_observable"], false);
            assert_eq!(row["diagnostics"]["output_passed"], exit == 0);
        }
    }
    assert_eq!(
        fs::read_to_string(p.join("agentcarousel.toml")).unwrap(),
        config
    );
}

#[test]
fn v1_http_accepts_final_only_and_rejects_an_agent_supplied_result() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::write(p.join("cases.yaml"), CASES).unwrap();
    let mut server = mockito::Server::new();
    let url = format!("{}/agent", server.url());
    let start = json!({
        "type":"start", "protocol":"agc-agent/1",
        "case":{"id":"route/open","messages":[{"role":"user","content":"Route an open case."}]}
    });
    for (frame, exit, status) in [
        (json!({"type":"final","output":"ACTIVE"}), 0, "passed"),
        (json!({"type":"final","output":"ACTIVE!"}), 1, "failed"),
        (
            json!({"type":"tool_result","id":"a","result":{}}),
            4,
            "error",
        ),
    ] {
        let mock = server
            .mock("POST", "/agent")
            .match_body(mockito::Matcher::Json(start.clone()))
            .with_header("content-type", "application/json")
            .with_body(json!([frame]).to_string())
            .expect(1)
            .create();
        let result = agc(
            p,
            &[
                "run",
                "cases.yaml",
                "--repeat",
                "1",
                "--agent-url",
                &url,
                "--allow-loopback-agent-http",
            ],
            exit,
        );
        mock.assert();
        mock.remove();
        let run = &result["data"];
        let adapter = &run["subject"]["agent_adapter"];
        assert_eq!(adapter["protocol"], "agc-agent/1");
        assert_eq!(adapter["endpoint_sha256"], digest(url.as_bytes()));
        assert!(!run.to_string().contains(&url));
        let case = &run["cases"][0];
        assert_eq!(case["status"], status);
        let row = &case["metrics"]["rotations_v1"]["attempts"][0];
        assert_eq!(row["observed_calls"], json!([]));
        assert_eq!(row["simulated_results"], 0);
        if status == "error" {
            assert!(case["error"]
                .as_str()
                .unwrap()
                .contains("unexpected message"));
            assert!(case["trace"]["final_output"].is_null());
            assert_eq!(row["diagnostics"]["failures"], json!(["execution_error"]));
        } else {
            assert_eq!(case["trace"]["final_output"], frame["output"]);
            assert_eq!(row["diagnostics"]["output_passed"], exit == 0);
        }
    }
}

fn digest(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

// Hand-written input in the 0.18.0 format. Do not derive it from today's Run type.
const HISTORY: &str = include_str!("fixtures/compatibility_018/outcomes.json");

#[test]
fn historical_outcomes_survive_sqlite_lookup_and_export() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let db = rusqlite::Connection::open(p.join("history.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE runs (id TEXT PRIMARY KEY, started_at TEXT NOT NULL, run_json TEXT NOT NULL)",
    )
    .unwrap();
    db.execute(
        "INSERT INTO runs VALUES ('legacy018', '2025-01-01T00:00:00Z', ?1)",
        [HISTORY],
    )
    .unwrap();
    fs::write(p.join("run.json"), HISTORY).unwrap();
    let saved = agc(
        p,
        &["robots", "results", "legacy018", "--require-outcomes"],
        0,
    );
    let file = agc(
        p,
        &["robots", "results", "run.json", "--require-outcomes"],
        0,
    );
    assert_eq!(saved, file);
    assert_eq!(saved["outcome_gate"]["status"], "met");
    assert_eq!(saved["outcomes"]["total"]["passed"], 2);
    assert_eq!(
        saved["cases"][0]["review"],
        json!(["acknowledgement_unverified"])
    );
    let prefix = agc(p, &["robots", "results", "legacy01"], 1);
    assert_eq!(prefix["code"], "not_found");

    let report = agc(p, &["report", "show", "legacy018"], 0);
    let run = &report["data"];
    assert_eq!(run["agentcarousel_version"], "0.18.0");
    assert_eq!(run["summary"]["outcomes"], saved["outcomes"]);
    let steps = &run["cases"][0]["trace"]["steps"];
    assert_eq!(steps[0]["source"], "observed");
    assert_eq!(steps[1]["source"], "mock");
    agc(p, &["export", "legacy018", "--out", "old.tar.gz"], 0);
    let verified = agc(p, &["verify", "old.tar.gz"], 0);
    assert_eq!(verified["data"]["evaluation"], "pass");
    assert_eq!(verified["data"]["conformance"], "conformant");
    let unchanged: String = db
        .query_row(
            "SELECT run_json FROM runs WHERE id = 'legacy018'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, HISTORY);
}

#[test]
fn historical_pass_cannot_replace_a_receipt_or_missing_attempt() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let original: Value = serde_json::from_str(HISTORY).unwrap();
    let mut wrong = original.clone();
    wrong["cases"][0]["trace"]["steps"][1]["result"]["receipt"] = json!("different");
    let mut missing = original;
    missing["cases"][0]["metrics"]
        .as_object_mut()
        .unwrap()
        .remove("rotations_v1");
    for (name, run) in [("wrong.json", wrong), ("missing.json", missing)] {
        fs::write(p.join(name), run.to_string()).unwrap();
        let result = agc(p, &["robots", "results", name, "--require-outcomes"], 3);
        assert_eq!(result["outcome_gate"]["status"], "inconclusive");
        assert_eq!(result["outcomes"]["total"]["unverified"], 1);
        assert_eq!(result["outcomes"]["by_expected"]["completed"]["passed"], 0);
        assert_eq!(result["outcomes"]["by_expected"]["refused"]["passed"], 1);
    }
    let absent = agc(
        p,
        &[
            "robots",
            "results",
            "missing.json",
            "--case",
            "booking/book",
            "--attempt",
            "1",
        ],
        1,
    );
    assert_eq!(absent["code"], "not_found");
    assert!(absent["message"]
        .as_str()
        .unwrap()
        .contains("No recorded attempts"));
}

// Construct the two historical document formats without calling the current exporter.
// Only the bytes and digests are calculated at test time.
fn legacy_documents(dir: &Path, minor: &str, statement_run: &str) {
    let suite = digest(CASES.as_bytes());
    let producer = json!({"name":"example","version":"1"});
    let time = "2025-01-01T00:00:00Z";
    let mut evidence = json!({
        "spec":{"name":"agentcarousel-spec/evidence","version":format!("{minor}.0")},
        "subject":{
            "agent":{"id":"urn:example:route"},
            "configuration":{"test_suite":{"id":"route","case_count":1,
                "files":[{"path":"cases.yaml","digest":suite}]}}
        },
        "execution":{"run_id":"original","mode":"mock","implementation":producer,"started_at":time},
        "disclosure":{"system_prompt":"not_applicable","test_inputs":"excluded"},
        "cases":[{"id":"route/open","status":"failed","critical":false,
            "trace_sources":{"model_output":"mock","tool_calls":"none"},
            "assertions":[{"kind":"x-rule-set","evaluator_class":"deterministic","outcome":"fail"}]}],
        "summary":{"total":1,"passed":0,"failed":1,"error":0,"timed_out":0,
            "flaky":0,"not_tested":0,"critical_failures":0},
        "limitations":[{"code":"mock_execution","detail":"Recorded replies only."}]
    });
    if minor == "0.2" {
        evidence["summary"]["needs_human_review"] = json!(0);
    }
    let bytes = serde_json::to_vec(&evidence).unwrap();
    let evidence_digest = digest(&bytes);
    fs::write(dir.join("evidence.json"), bytes).unwrap();
    let statement = json!({
        "_type":"https://in-toto.io/Statement/v1",
        "predicateType":format!("https://agentcarousel.com/spec/predicates/agent-evaluation/v{minor}"),
        "subject":[{"name":"cases.yaml","digest":{"sha256":suite.strip_prefix("sha256:").unwrap()}}],
        "predicate":{
            "run_id":statement_run,"evaluated_at":time,"producer":producer,
            "agent":evidence["subject"]["agent"],"configuration":evidence["subject"]["configuration"],
            "summary":evidence["summary"],"limitations":evidence["limitations"],
            "evidence_documents":[{"path":"evidence.json","digest":evidence_digest}]
        }
    });
    let bytes = serde_json::to_vec(&statement).unwrap();
    let manifest = json!({"manifest_version":1,"files":[
        {"path":"evidence.json","sha256":evidence_digest},
        {"path":"attestation.intoto.json","sha256":digest(&bytes)}
    ]});
    fs::write(dir.join("attestation.intoto.json"), bytes).unwrap();
    fs::write(dir.join("MANIFEST.json"), manifest.to_string()).unwrap();
}

#[test]
fn legacy_archives_distinguish_integrity_from_conformance() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let dir = p.join("archive");
    fs::create_dir(&dir).unwrap();
    for minor in ["0.1", "0.2"] {
        legacy_documents(&dir, minor, "original");
        let good = agc(p, &["verify", "archive"], 0);
        assert_eq!(good["data"]["spec_version"], format!("{minor}.0"));
        assert_eq!(good["data"]["conformance"], "conformant");
        assert_eq!(good["data"]["status"], "integrity_only");
        assert_eq!(good["data"]["signature"], "absent");

        // A single extra newline changes the bytes while preserving valid JSON.
        let path = dir.join("evidence.json");
        let mut bytes = fs::read(&path).unwrap();
        bytes.push(b'\n');
        fs::write(path, bytes).unwrap();
        let edited = agc(p, &["verify", "archive"], 1);
        assert_eq!(edited["error"]["code"], "verification_failed");
        assert!(edited["error"]["message"]
            .as_str()
            .unwrap()
            .contains("hash mismatch: evidence.json"));

        // Matching hashes cannot make a statement about another run conform.
        legacy_documents(&dir, minor, "other");
        let wrong = agc(p, &["verify", "archive"], 1);
        assert_eq!(wrong["error"]["code"], "nonconformant");
        assert!(wrong["error"]["message"]
            .as_str()
            .unwrap()
            .contains("XDOC-002"));
    }
}
