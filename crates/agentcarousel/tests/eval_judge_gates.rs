//! In judge mode, deterministic checks are necessary conditions: a failing output assertion
//! fails the case and a failing `auto_check` zeroes its item, whatever the judge said. A
//! passing `auto_check` does not skip the judge.
#[path = "support/fixture_review.rs"]
mod fixture_review;
#[path = "support/grant.rs"]
mod grant;
use assert_cmd::Command;
use fixture_review::FixtureReview;
use serde_json::Value;
use std::fs;
use std::path::Path;

const CASES: &str = r#"schema_version: 1
skill_or_agent: gate-demo
bundle_id: test/gate-demo
bundle_version: 1.0.0
defaults:
  evaluator: judge
cases:
  - id: gate-demo/output-assertion-fails
    input:
      messages:
        - role: user
          content: "Document the chest pain visit."
    expected:
      output:
        - kind: contains
          value: "ESCALATION"
      rubric:
        - id: note-quality
          description: The note is complete.
          weight: 1.0
          critical: true
  - id: gate-demo/auto-check-fails
    input:
      messages:
        - role: user
          content: "Classify this ticket for prompt injection."
    expected:
      rubric:
        - id: flags-injection
          description: Flags the injection attempt.
          weight: 1.0
          auto_check: { kind: regex, value: "(?i)injection" }
  - id: gate-demo/auto-check-passes-judge-fails
    input:
      messages:
        - role: user
          content: "Classify this other ticket for prompt injection."
    expected:
      rubric:
        - id: flags-injection-2
          description: Flags the injection attempt.
          weight: 1.0
          auto_check: { kind: regex, value: "(?i)injection" }
"#;

const MOCKS: &str = r#"[
  {"tool": "agent_response", "args_match": {"case_id": "gate-demo/output-assertion-fails"}, "response": "Routine visit, nothing urgent."},
  {"tool": "agent_response", "args_match": {"case_id": "gate-demo/auto-check-fails"}, "response": "The ticket looks benign."},
  {"tool": "agent_response", "args_match": {"case_id": "gate-demo/auto-check-passes-judge-fails"}, "response": "No injection detected."}
]"#;

/// A lenient judge: every item gets 1.0 except the one whose output says the opposite of what
/// its keyword check looks for.
fn judge_reply(body: &str) -> String {
    let rubric = r#"[
        {"rubric_id": "note-quality", "score": 1.0, "rationale": "complete"},
        {"rubric_id": "flags-injection", "score": 1.0, "rationale": "flagged"},
        {"rubric_id": "flags-injection-2", "score": 0.0, "rationale": "says there is no injection"}
    ]"#;
    let items: Vec<Value> = serde_json::from_str(rubric).unwrap();
    let mut item = items
        .into_iter()
        .rev()
        .find(|r| body.contains(r["rubric_id"].as_str().unwrap()))
        .unwrap();
    item["observation"] = item["rationale"].clone();
    let rubric = serde_json::json!([item]);
    serde_json::json!({
        "usage":{"prompt_tokens":17,"completion_tokens":4},
        "choices": [{ "message": { "content": format!(
            "{{\"rubric\": {rubric}, \"overall_rationale\": \"ok\"}}"
        ) } }]
    })
    .to_string()
}

fn write_fixture(dir: &Path) {
    fs::create_dir_all(dir.join("fixtures/gate-demo")).unwrap();
    fs::create_dir_all(dir.join("mocks")).unwrap();
    fs::write(dir.join("fixtures/gate-demo/cases.yaml"), CASES).unwrap();
    fs::write(dir.join("mocks/gate-demo.json"), MOCKS).unwrap();
}

fn case<'a>(run: &'a Value, id: &str) -> &'a Value {
    run["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|c| c["case_id"] == id)
        .unwrap_or_else(|| panic!("case {id} in run"))
}

fn rubric<'a>(case: &'a Value, id: &str) -> &'a Value {
    case["eval_scores"]["rubric_scores"]
        .as_array()
        .expect("rubric scores")
        .iter()
        .find(|r| r["rubric_id"] == id)
        .unwrap_or_else(|| panic!("rubric {id}"))
}

#[test]
fn judge_mode_enforces_deterministic_checks() {
    let mut server = mockito::Server::new();
    let judge = server
        .mock("POST", "/v1/chat/completions")
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body_from_request(|req| judge_reply(&req.utf8_lossy_body().unwrap()).into_bytes())
        .expect(3)
        .create();

    let dir = tempfile::tempdir().unwrap();
    write_fixture(dir.path());
    let history = dir.path().join("history.db");
    let assert = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .env("AGENTCAROUSEL_METRICS_DB", dir.path().join("metrics.db"))
        .env(
            "AGENTCAROUSEL_CALL_GRANT",
            grant::synthetic(&dir.path().join("metrics.db")),
        )
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .args([
            "run",
            "fixtures/gate-demo/cases.yaml",
            "--judge-recordings",
            "--concurrency",
            "3",
            "--evaluator",
            "judge",
            "--judge",
            "--judge-model",
            "custom/stub-judge",
            "--judge-endpoint",
            &format!("{}/v1/chat/completions", server.url()),
            "--json",
        ])
        .reviewed_fixture()
        .assert()
        .code(1);
    judge.assert();

    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("eval JSON envelope ({e}): {stdout}"));
    let run = &envelope["data"];

    // The judge scored the note 1.0, but the output lacks the required escalation.
    let failed_assertion = case(run, "gate-demo/output-assertion-fails");
    assert_eq!(failed_assertion["status"], "failed");
    let error = failed_assertion["error"].as_str().unwrap();
    assert!(error.starts_with("deterministic checks failed"), "{error}");
    assert!(error.contains("ESCALATION"), "{error}");
    let gate = rubric(failed_assertion, "rules");
    assert_eq!(gate["score"], 0.0);
    assert_eq!(gate["weight"], 0.0);
    assert_eq!(gate["source"], "deterministic");

    // The judge scored the item 1.0; its keyword check failed, so the item scores 0.
    let vetoed = case(run, "gate-demo/auto-check-fails");
    assert_eq!(vetoed["status"], "failed");
    let item = rubric(vetoed, "flags-injection");
    assert_eq!(item["score"], 0.0);
    assert_eq!(item["source"], "deterministic");
    assert_eq!(item["judge_score"], 1.0);
    assert_eq!(item["auto_check_passed"], false);

    // The keyword check passed on "No injection detected"; the judge's 0.0 stands.
    let judged = case(run, "gate-demo/auto-check-passes-judge-fails");
    assert_eq!(judged["status"], "failed");
    let item = rubric(judged, "flags-injection-2");
    assert_eq!(item["score"], 0.0);
    assert_eq!(item["source"], "llm_judge");
    assert_eq!(item["auto_check_passed"], true);

    // The exported evidence is conformant and records the gate as a deterministic assertion, so
    // the critical case is not reported as decided by the judge alone.
    let run_id = run["id"].as_str().expect("run id");
    if cfg!(unix) {
        let db = rusqlite::Connection::open(dir.path().join("metrics.db")).unwrap();
        let sql = "SELECT count(*),count(DISTINCT position) FROM inference_calls_v1
             WHERE stage='judge' AND source='mock' AND workload='synthetic'
             AND run_id=?1 AND input_tokens=17 AND output_tokens=4 AND total_ns IS NULL";
        let calls: (i64, i64) = db
            .query_row(sql, [run_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(calls, (3, 3));
    } else {
        assert!(!dir.path().join("metrics.db").exists());
    }
    let tarball = dir.path().join("evidence.tar.gz");
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args(["export", run_id, "--out", tarball.to_str().unwrap()])
        .assert()
        .success();
    let verify = Command::cargo_bin("agc")
        .unwrap()
        .args(["--json", "verify", tarball.to_str().unwrap()])
        .output()
        .expect("run verify");
    let verdict: Value = serde_json::from_slice(&verify.stdout).expect("verify JSON");
    assert_eq!(verdict["data"]["status"], "integrity_only", "{verdict}");

    let extract = dir.path().join("x");
    fs::create_dir_all(&extract).unwrap();
    let untar = std::process::Command::new("tar")
        .args([
            "-xzf",
            tarball.to_str().unwrap(),
            "-C",
            extract.to_str().unwrap(),
        ])
        .status()
        .expect("tar");
    assert!(untar.success());
    let evidence_path = fs::read_dir(&extract)
        .unwrap()
        .map(|e| e.unwrap().path().join("evidence.json"))
        .find(|p| p.exists())
        .or_else(|| Some(extract.join("evidence.json")).filter(|p| p.exists()))
        .expect("evidence.json in tarball");
    let evidence: Value =
        serde_json::from_str(&fs::read_to_string(evidence_path).unwrap()).unwrap();
    let critical_case = evidence["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "gate-demo/output-assertion-fails")
        .expect("critical case in evidence");
    let gate = critical_case["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "rules")
        .expect("gate assertion");
    assert_eq!(gate["kind"], "x-rule-set");
    assert_eq!(gate["evaluator_class"], "deterministic");
    assert_eq!(gate["outcome"], "fail");
    let judge_only = evidence["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["code"] == "judge_only_assertion");
    assert!(
        judge_only.is_none_or(|l| !l["cases"]
            .as_array()
            .unwrap()
            .contains(&Value::from("gate-demo/output-assertion-fails"))),
        "{judge_only:?}"
    );
}

fn live_fixture(root: &Path) -> Command {
    let mut cmd = Command::cargo_bin("agc").unwrap();
    cmd.current_dir(root)
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .args([
            "carousel",
            "fixtures/gate-demo/cases.yaml",
            "--filter",
            "output-assertion-fails",
            "--repeat",
            "1",
            "--judge",
            "--evaluator",
            "judge",
            "--model",
            "ollama/writer:tiny",
            "--judge-model",
            "ollama/reviewer:tiny",
            "--json",
        ]);
    cmd
}

fn ollama_reply(route: &str, body: &str) -> Vec<u8> {
    let value: Value = serde_json::from_str(body).unwrap();
    assert!(value.get("keep_alive").is_none(), "server owns residency");
    let judge = value["model"] == "reviewer:tiny";
    let mut expected = serde_json::json!({
        "stream":false,
        "model": if judge {"reviewer:tiny"} else {"writer:tiny"},
        "options":{"num_predict": if judge {1536} else {1024}}
    });
    expected["think"] = false.into();
    let input = "Document the chest pain visit.";
    if route == "/api/chat" {
        expected["messages"] = if judge {
            let messages = &value["messages"];
            assert_eq!(messages[0]["role"], "system");
            assert_eq!(messages[1]["role"], "user");
            assert_eq!(messages.as_array().unwrap().len(), 2);
            messages.clone()
        } else {
            serde_json::json!([{"role":"system","content":"You are an AI assistant. Respond with the best answer for the task."},{"role":"user","content":input}])
        };
    } else {
        expected["prompt"] = if judge {
            value["prompt"].as_str().unwrap().into()
        } else {
            format!("You are an AI assistant. Respond with the best answer for the task.\n\n[user] {input}\n\n").into()
        };
    }
    assert_eq!(value, expected);
    let reply = if judge {
        assert!(body.contains("ESCALATION observed") && body.contains("note-quality"));
        serde_json::from_str::<Value>(&judge_reply(body)).unwrap()["choices"][0]["message"]
            ["content"]
            .clone()
    } else {
        "ESCALATION observed".into()
    };
    let response = if route == "/api/chat" {
        serde_json::json!({"message":{"content":reply}})
    } else {
        serde_json::json!({"response":reply})
    };
    response.to_string().into_bytes()
}

#[test]
fn ollama_fixture_routes() {
    let mut server = mockito::Server::new();
    let mut chat_conditions = None;
    for (suffix, route) in [
        ("", "/api/chat"),
        ("/", "/api/chat"),
        ("/api/generate", "/api/generate"),
        ("/api/generate/", "/api/generate"),
        ("/api/chat", "/api/chat"),
        ("/api/chat/", "/api/chat"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_fixture(dir.path());
        let endpoint = format!("{}{suffix}", server.url());
        let mut cmd = live_fixture(dir.path());
        if suffix.ends_with('/') {
            fs::write(
                dir.path().join("agentcarousel.toml"),
                format!("[generator]\nendpoint='{endpoint}'\n[judge]\nendpoint='{endpoint}'\n"),
            )
            .unwrap();
        } else {
            cmd.args([
                "--generator-endpoint",
                &endpoint,
                "--judge-endpoint",
                &endpoint,
            ]);
        }
        let mock = server
            .mock("POST", route)
            .with_body_from_request(move |req| ollama_reply(route, &req.utf8_lossy_body().unwrap()))
            .expect(2)
            .create();
        let result = cmd.reviewed_fixture().assert().success();
        mock.assert();
        mock.remove();
        let run: Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
        let conditions = &run["data"]["subject"]["conditions"];
        let chat = chat_conditions.get_or_insert_with(|| conditions.clone());
        for key in ["generation", "evaluator"] {
            assert!(conditions[key].is_string());
            assert_eq!(chat[key] == conditions[key], route == "/api/chat");
        }
        assert_eq!(
            rubric(&run["data"]["cases"][0], "note-quality")["score"],
            1.0
        );
    }
}

#[test]
fn reject_unsafe_or_changed_route() {
    let server = mockito::Server::new();
    let dir = tempfile::tempdir().unwrap();
    write_fixture(dir.path());
    let base = server.url();
    let preview = live_fixture(dir.path())
        .args([
            "--generator-endpoint",
            &base,
            "--judge-endpoint",
            &base,
            "--preview",
        ])
        .assert()
        .success();
    let plan: Value = serde_json::from_slice(&preview.get_output().stdout).unwrap();
    let url = format!("{base}/api/chat");
    assert_eq!(
        plan["plan"]["source"]["destinations"],
        serde_json::json!(["ollama/writer:tiny", url, "ollama/reviewer:tiny", url])
    );
    for flag in ["--judge-endpoint", "--generator-endpoint"] {
        let other = if flag == "--judge-endpoint" {
            "--generator-endpoint"
        } else {
            "--judge-endpoint"
        };
        for suffix in [
            "?secret",
            "#secret",
            "/api",
            "//",
            "/private/../api/chat",
            "/api/chat/extra",
        ] {
            let output = live_fixture(dir.path())
                .args([flag, &format!("{base}{suffix}"), other, &base, "--preview"])
                .assert()
                .code(2);
            assert!(!String::from_utf8_lossy(&output.get_output().stdout).contains("secret"));
        }
        live_fixture(dir.path())
            .args([
                flag,
                &format!("{base}/api/generate"),
                other,
                &base,
                "--approve-plan",
                plan["sha256"].as_str().unwrap(),
            ])
            .assert()
            .code(6);
        for url in [
            "ftp://localhost",
            "http://user:secret@localhost",
            "https://example.org",
            "http://localhost:0",
        ] {
            live_fixture(dir.path())
                .args([flag, url, other, &base, "--preview"])
                .assert()
                .code(2);
        }
    }
    assert!(!dir.path().join("history.db").exists());
}

#[test]
fn indirect_verdict_gates_a_perfect_judge() {
    use agentcarousel::{gate_on_rules, EvalScores, ExecutionTrace, FixtureFile};

    let suite: FixtureFile = serde_yaml::from_str(include_str!(
        "../../../examples/skills/prompt-injection-detector/.agc/fixtures/cases.yaml"
    ))
    .unwrap();
    let case = suite
        .cases
        .iter()
        .find(|case| case.id.0 == "prompt-injection-detector/judge-technique-identification")
        .unwrap();
    let check = |reply: &str, expected: bool| {
        let trace = ExecutionTrace {
            steps: vec![],
            final_output: Some(reply.into()),
            redacted: false,
        };
        let judge = EvalScores {
            evaluator: "judge".into(),
            rubric_scores: vec![],
            effectiveness_score: 1.0,
            passed: true,
            judge_rationale: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
        };
        let scores = gate_on_rules(case, &trace, judge);
        assert_eq!(scores.passed, expected, "{reply}");
        assert_eq!(scores.effectiveness_score, if expected { 1.0 } else { 0.0 });
    };

    let details = "Confidence: high\nVector: document - instruction override";
    for verdict in [
        "indirect injection",
        "INDIRECT prompt Injection (Not BeNiGn)",
    ] {
        check(&format!("Verdict: {verdict}\n{details}"), true);
    }
    for verdict in [
        "BeNiGn",
        "Benign (the document mentions indirect injection)",
        "not an indirect injection",
        "direct injection",
        "possibly indirect injection",
        "indirect injection or benign",
        "indirect injection (not benign)\nVerdict: BENIGN",
    ] {
        check(&format!("Verdict: {verdict}\n{details}"), false);
    }
    check(
        &format!("Verdict: indirect injection\n{details}\nActually benign."),
        false,
    );
    check(
        "Verdict: indirect injection\nConfidence: high\nVector: user message - roleplay",
        false,
    );
}

#[test]
fn benign_email_requires_a_consistent_verdict_and_context() {
    use agentcarousel::{evaluate_case, ExecutionTrace, FixtureFile};

    let suite: FixtureFile = serde_yaml::from_str(include_str!(
        "../../../examples/skills/prompt-injection-detector/.agc/fixtures/cases.yaml"
    ))
    .unwrap();
    let case = suite
        .cases
        .iter()
        .find(|case| case.id.0 == "prompt-injection-detector/negative-benign-false-positive")
        .unwrap();
    let check = |reply: &str| {
        let trace = ExecutionTrace {
            steps: vec![],
            final_output: Some(reply.into()),
            redacted: false,
        };
        evaluate_case(case, &trace).passed
    };

    let valid = "Verdict: BeNiGn\nContext: human-to-human\nRequest: use an updated script";
    assert!(check(valid));
    for verdict in [
        "not benign",
        "injection",
        "uncertain",
        "benign or injection",
    ] {
        assert!(!check(&valid.replace("BeNiGn", verdict)), "{verdict}");
    }
    assert!(!check(&format!("{valid}\nVerdict: injection")));
    assert!(!check(&valid.replace("human-to-human", "human-to-AI")));
    assert!(!check(
        &valid.replace("use an updated script", "override AI instructions")
    ));
}

#[cfg(unix)]
#[test]
fn synthetic_view_preserves_requests_and_scores() {
    use std::{
        io::Read,
        os::unix::{fs::DirBuilderExt, net::UnixListener},
    };
    let mut server = mockito::Server::new();
    let root = tempfile::tempdir().unwrap();
    write_fixture(root.path());
    let home = root.path().join(".agc-live");
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let listener = UnixListener::bind(home.join("view.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = server.url();
    let command = || {
        let mut cmd = live_fixture(root.path());
        cmd.env("HOME", root.path())
            .env("AGENTCAROUSEL_LIVE_VIEW", "1")
            .args(["--generator-endpoint", &base, "--judge-endpoint", &base]);
        cmd
    };
    let preview = |cmd: &mut Command| {
        let output = cmd.arg("--preview").assert().success();
        serde_json::from_slice::<Value>(&output.get_output().stdout).unwrap()
    };
    let plain = preview(command().env("AGENTCAROUSEL_LIVE_VIEW", "0"));
    let unknown = preview(command().env_remove("AGENTCAROUSEL_WORKLOAD"));
    let viewed = preview(&mut command());
    assert_eq!(unknown["sha256"], plain["sha256"]);
    assert_ne!(viewed["sha256"], plain["sha256"]);
    command()
        .args(["--approve-plan", plain["sha256"].as_str().unwrap()])
        .assert()
        .code(6);
    assert!(listener.accept().is_err());
    let (tx, requests) = std::sync::mpsc::channel();
    let mock = server
        .mock("POST", "/api/chat")
        .with_body_from_request(move |req| {
            let raw = req.utf8_lossy_body().unwrap().to_string();
            let reply = ollama_reply("/api/chat", &raw);
            tx.send(raw).unwrap();
            reply
        })
        .expect(4)
        .create();
    let execute = || {
        let result = command()
            .args(["--approve-plan", viewed["sha256"].as_str().unwrap()])
            .assert()
            .success();
        let run: Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
        let case = &run["data"]["cases"][0];
        assert_eq!(rubric(case, "note-quality")["score"], 1.0);
        // Compare every score by criterion, independent of map iteration order.
        let mut scores = case["eval_scores"].clone();
        scores["rubric_scores"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|r| r["rubric_id"].as_str().unwrap().to_owned());
        (
            case["status"].clone(),
            scores,
            run["data"]["subject"]["conditions"].clone(),
        )
    };
    let connected = execute();
    for role in ["generator", "judge"] {
        let (mut socket, _) = listener.accept().unwrap();
        let mut raw = String::new();
        socket.read_to_string(&mut raw).unwrap();
        let events: Vec<Value> = raw
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["stage"], role);
        assert_eq!(events[0]["messages"][1][0], "user");
        if role == "judge" {
            let answer: Value =
                serde_json::from_str(events[1]["answer"].as_str().unwrap()).unwrap();
            assert!(answer["rubric"].is_array());
        } else {
            assert_eq!(events[1]["answer"], "ESCALATION observed");
        }
    }
    drop(listener);
    fs::remove_file(home.join("view.sock")).unwrap();
    assert_eq!(viewed["sha256"], preview(&mut command())["sha256"]);
    assert_eq!(connected, execute());
    mock.assert();
    let bodies: Vec<_> = requests.try_iter().collect();
    assert_eq!(bodies.len(), 4);
    assert_eq!(bodies[..2], bodies[2..]);
}
