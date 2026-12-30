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
