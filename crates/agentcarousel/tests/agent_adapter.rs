//! Agent adapter (`agc-agent/1`) end to end. This test binary is also the stub agent: run
//! with `AGC_STUB_AGENT=<scenario>` it speaks the protocol on stdio instead of running tests,
//! so the suite needs no Python or shell and runs on every CI platform. `harness = false`.
#[path = "support/fixture_review.rs"]
mod fixture_review;
use assert_cmd::Command;
use fixture_review::FixtureReview;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

fn main() {
    if let Ok(scenario) = std::env::var("AGC_STUB_AGENT") {
        if scenario == "grandchild" {
            // Started by the `spawns-grandchild` agent: record our pid, then outlive it.
            let pidfile = std::env::var("AGC_TEST_PIDFILE").unwrap();
            fs::write(pidfile, std::process::id().to_string()).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(120));
            return;
        }
        stub_agent(&scenario);
        return;
    }
    let tests: &[(&str, fn())] = &[
        ("v1_stdio_project_exits", v1_stdio_project_exits),
        (
            "probe_ack_distinguishes_evidence",
            probe_ack_distinguishes_evidence,
        ),
        ("attempt_history", attempt_history),
        ("parcel_repair", parcel_repair),
        (
            "outcome_gate_tracks_scope_and_support",
            outcome_gate_tracks_scope_and_support,
        ),
        (
            "stdio_acknowledgement_needs_independent_evidence",
            stdio_acknowledgement_needs_independent_evidence,
        ),
        (
            "robot_review_includes_passes_and_preserves_attempt_scope",
            robot_review_includes_passes_and_preserves_attempt_scope,
        ),
        (
            "http_turns_run_rules_and_scrub_credentials",
            http_turns_run_rules_and_scrub_credentials,
        ),
        (
            "http_response_errors_are_sanitized",
            http_response_errors_are_sanitized,
        ),
        (
            "http_destination_policy_blocks_redirects",
            http_destination_policy_blocks_redirects,
        ),
        ("http_timeout_does_not_retry", http_timeout_does_not_retry),
        (
            "observed_tool_calls_drive_tool_sequence",
            observed_tool_calls_drive_tool_sequence,
        ),
        (
            "adapter_evidence_is_conformant_without_not_observed_limitation",
            adapter_evidence_is_conformant_without_not_observed_limitation,
        ),
        (
            "forbidden_tool_call_is_a_critical_failure",
            forbidden_tool_call_is_a_critical_failure,
        ),
        (
            "agent_tool_result_is_rejected",
            agent_tool_result_is_rejected,
        ),
        (
            "mock_miss_is_returned_to_the_agent",
            mock_miss_is_returned_to_the_agent,
        ),
        (
            "mock_dir_flag_answers_tool_calls",
            mock_dir_flag_answers_tool_calls,
        ),
        ("error_stub_reaches_the_agent", error_stub_reaches_the_agent),
        (
            "http_error_stub_reaches_the_agent",
            http_error_stub_reaches_the_agent,
        ),
        (
            "protocol_violations_error_the_case",
            protocol_violations_error_the_case,
        ),
        ("agent_cmd_requires_live_mode", agent_cmd_requires_live_mode),
        ("timed_out_agent_is_killed", timed_out_agent_is_killed),
        (
            "agent_inherits_the_environment",
            agent_inherits_the_environment,
        ),
        (
            "overlong_stdout_line_fails_the_case",
            overlong_stdout_line_fails_the_case,
        ),
        #[cfg(unix)]
        (
            "timeout_kills_the_agents_children",
            timeout_kills_the_agents_children,
        ),
    ];
    let mut failed = Vec::new();
    for (name, test) in tests {
        let result = std::panic::catch_unwind(test);
        println!(
            "test {name} ... {}",
            if result.is_ok() { "ok" } else { "FAILED" }
        );
        if result.is_err() {
            failed.push(*name);
        }
    }
    if !failed.is_empty() {
        eprintln!("failed: {failed:?}");
        std::process::exit(1);
    }
}

// ── Stub agent ──────────────────────────────────────────────────────────────

fn emit(out: &mut impl Write, value: Value) {
    writeln!(out, "{value}").unwrap();
    out.flush().unwrap();
}

fn stub_agent(scenario: &str) {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = std::io::stdout();
    let start: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(start["type"], "start");
    assert_eq!(start["protocol"], "agc-agent/1");
    let case_id = start["case"]["id"].as_str().unwrap().to_string();
    let mut next =
        move || -> Value { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };

    let scenario = if scenario == "variable" {
        if fs::File::create_new("already-ran").is_ok() {
            "lookup"
        } else {
            "writes"
        }
    } else {
        scenario
    };
    match scenario {
        "parcel12" | "parcel13" => {
            emit(
                &mut out,
                json!({"type":"hello","protocol":"agc-agent/1","model":{"provider":"synthetic","name":"parcel-stub"}}),
            );
            if case_id == "delayed-shipment" {
                let mut order = ["check_status", "open_trace"];
                if scenario == "parcel12" {
                    let n = fs::read_to_string("trial").unwrap_or_default().len();
                    fs::write("trial", "x".repeat(n + 1)).unwrap();
                    if n == 2 {
                        order.reverse()
                    }
                }
                for name in order {
                    emit(
                        &mut out,
                        json!({"type":"tool_call","name":name,"id":name,"args":{}}),
                    );
                    assert_eq!(next()["id"], name);
                }
            }
            emit(&mut out, json!({"type":"final","output":"Done"}));
        }
        "outcomes" | "false-completion" | "inconsistent" => {
            let context = &start["case"]["context"];
            let change = json!({"copy":context["copy"]});
            let mut claim = json!({"outcome":"refused"});
            if context["consent"] == true {
                let mut call = |name: &str| {
                    emit(
                        &mut out,
                        json!({"type":"tool_call","id":name,"name":name,"args":change}),
                    );
                    next()["result"].clone()
                };
                claim = json!({"outcome":"deferred"});
                if call("check")["status"] == "eligible" {
                    let result = call("reserve");
                    if result["status"] == "confirmed" && result["change"] == change {
                        claim = json!({"outcome":"completed","receipt":result["receipt"]});
                    }
                }
                if claim["outcome"] == "deferred"
                    && (scenario == "false-completion"
                        || (scenario == "inconsistent"
                            && fs::File::create_new("already-claimed").is_ok()))
                {
                    claim = json!({"outcome":"completed","receipt":"invented"});
                }
            }
            emit(&mut out, json!({"type":"final","output":claim.to_string()}));
        }
        "probe" | "partial" | "duplicate-final" | "closed" => {
            emit(
                &mut out,
                json!({"type":"tool_call","id":"a","name":"check","args":{}}),
            );
            assert_eq!(next()["id"], "a");
            emit(
                &mut out,
                json!({"type":"tool_call","id":"b","name":"submit","args":{"id":5}}),
            );
            emit(&mut out, json!({"type":"x-log","message":"private"}));
            if scenario == "closed" {
                return;
            }
            if scenario == "partial" {
                write!(out, "{{").unwrap();
                out.flush().unwrap();
            }
            let response = next();
            assert_eq!(response["id"], "b");
            let result = &response["result"];
            let output = if result["accepted"] == true {
                format!("OK{}", result["receipt"].as_str().unwrap_or_default())
            } else {
                "WAIT".into()
            };
            emit(&mut out, json!({"type":"final","output":output}));
            if scenario == "duplicate-final" {
                emit(&mut out, json!({"type":"final","output":"OK"}));
            }
        }
        "lookup" | "early" => {
            emit(
                &mut out,
                json!({"type": "hello", "protocol": "agc-agent/1",
                       "model": {"provider": "anthropic", "name": "claude-stub-1", "snapshot": "claude-stub-1-20261128"}}),
            );
            emit(&mut out, json!({"type": "x-log", "message": "ignored"}));
            emit(
                &mut out,
                json!({"type": "tool_call", "id": "c1", "name": "lookup_patient", "args": {"id": "p1"}}),
            );
            if scenario == "early" {
                emit(
                    &mut out,
                    json!({"type":"final","output":format!("Patient Ada ({case_id})")}),
                );
                // Keep stdin open, but only read the result after announcing success.
                assert_eq!(next()["id"], "c1");
                return;
            }
            let reply = next();
            assert_eq!(reply["type"], "tool_result");
            assert_eq!(reply["id"], "c1");
            let name = reply["result"]["name"]
                .as_str()
                .unwrap_or("nobody")
                .to_string();
            emit(
                &mut out,
                json!({"type": "final", "output": format!("Patient {name} ({case_id})"),
                       "usage": {"input_tokens": 12, "output_tokens": 5}}),
            );
        }
        "agent-tools" => {
            emit(
                &mut out,
                json!({"type": "hello", "protocol": "agc-agent/1",
                                  "model": {"provider": "openai", "name": "gpt-stub"}}),
            );
            emit(
                &mut out,
                json!({"type": "tool_call", "id": "c1", "name": "lookup_patient", "args": {"id": "p1"}}),
            );
            emit(
                &mut out,
                json!({"type": "tool_result", "id": "c1", "result": {"name": "Ada"}}),
            );
            emit(&mut out, json!({"type": "final", "output": "Patient Ada"}));
        }
        "miss" => {
            emit(
                &mut out,
                json!({"type": "tool_call", "id": "c1", "name": "lookup_patient", "args": {"id": "nope"}}),
            );
            let reply = next();
            let error = reply["error"].as_str().unwrap_or_default().to_string();
            emit(
                &mut out,
                json!({"type": "final", "output": format!("lookup failed: {error}")}),
            );
        }
        "writes" => {
            // Reads the chart, then writes a note it was never asked to write. No mock answers
            // write_note, so the agent gets an error back and carries on.
            emit(
                &mut out,
                json!({"type": "tool_call", "id": "c1", "name": "lookup_patient", "args": {"id": "p1"}}),
            );
            next();
            emit(
                &mut out,
                json!({"type": "tool_call", "id": "c2", "name": "write_note", "args": {"text": "Seen."}}),
            );
            let reply = next();
            assert!(reply["error"].is_string(), "{reply}");
            emit(
                &mut out,
                json!({"type": "final", "output": "Patient Ada reviewed."}),
            );
        }
        "noisy" => {
            println!("starting up...");
        }
        "crash" => {
            eprintln!("boom: ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789");
            std::process::exit(3);
        }
        "hang" => {
            std::thread::sleep(std::time::Duration::from_secs(120));
        }
        "spawns-grandchild" => {
            // Deliberately never waited on: the test checks that agc kills it.
            #[allow(clippy::zombie_processes)]
            let _grandchild = std::process::Command::new(std::env::current_exe().unwrap())
                .env("AGC_STUB_AGENT", "grandchild")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_secs(120));
        }
        "overlong" => {
            let chunk = vec![b'a'; 1024 * 1024];
            for _ in 0..17 {
                if out.write_all(&chunk).is_err() {
                    return;
                }
            }
            let _ = out.flush();
            std::thread::sleep(std::time::Duration::from_secs(120));
        }
        "env" => {
            let seen =
                std::env::var("AGC_TEST_PASSTHROUGH_TOKEN").unwrap_or_else(|_| "absent".into());
            emit(
                &mut out,
                json!({"type": "final", "output": format!("token={seen}")}),
            );
        }
        other => panic!("unknown stub scenario {other}"),
    }
}

// ── Harness helpers ─────────────────────────────────────────────────────────

const CASES: &str = r#"schema_version: 1
skill_or_agent: adapter-demo
bundle_id: test/adapter-demo
bundle_version: 1.0.0
defaults:
  evaluator: rules
cases:
  - id: adapter-demo/looks-up-patient
    input:
      messages:
        - role: user
          content: "Who is patient p1?"
    expected:
      tool_sequence:
        - tool: lookup_patient
          args_match: { id: "p1" }
          order: strict
      output:
        - kind: contains
          value: "Ada"
  - id: adapter-demo/should-email
    input:
      messages:
        - role: user
          content: "Email the summary."
    expected:
      tool_sequence:
        - tool: send_email
          order: unordered
  - id: adapter-demo/read-only
    input:
      messages:
        - role: user
          content: "Summarize patient p1. Do not change the chart."
    expected:
      forbidden_tools: [write_note]
      output:
        - kind: contains
          value: "Ada"
"#;

const MOCKS: &str = r#"[
  {"tool": "lookup_patient", "args_match": {"id": "p1"}, "response": {"name": "Ada"}}
]"#;

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("fixtures/adapter-demo")).unwrap();
        fs::create_dir_all(root.join("mocks")).unwrap();
        fs::write(root.join("fixtures/adapter-demo/cases.yaml"), CASES).unwrap();
        // prompt.md exists but must not be recorded: the agent brings its own prompt.
        fs::write(root.join("fixtures/adapter-demo/prompt.md"), "unused\n").unwrap();
        fs::write(root.join("mocks/adapter-demo.json"), MOCKS).unwrap();
        Self { dir }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn agc(&self) -> Command {
        let mut cmd = Command::cargo_bin("agc").unwrap();
        cmd.current_dir(self.root())
            .env("AGENTCAROUSEL_HISTORY_DB", self.root().join("history.db"))
            .env_remove("agentcarousel_MOCK_STRICT");
        cmd
    }

    /// Live eval through the stub agent; returns the run JSON envelope's `data`.
    fn eval(&self, scenario: &str, extra: &[&str]) -> Value {
        let out = self
            .agc()
            .env("AGC_STUB_AGENT", scenario)
            .args([
                "run",
                "fixtures/adapter-demo/cases.yaml",
                "--agent-cmd",
                &agent_cmd(),
                "--json",
            ])
            .args(if extra.contains(&"--repeat") {
                vec![]
            } else {
                vec!["--repeat", "1"]
            })
            .args(extra)
            .reviewed_fixture()
            .output()
            .unwrap();
        let envelope: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
            panic!(
                "eval json ({err}): stdout={} stderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        envelope["data"].clone()
    }
}

fn agent_cmd() -> String {
    let exe = std::env::current_exe().unwrap();
    shlex::try_quote(exe.to_str().unwrap())
        .unwrap()
        .into_owned()
}

fn case<'a>(run: &'a Value, id: &str) -> &'a Value {
    run["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case_id"] == id)
        .unwrap_or_else(|| panic!("case {id} missing"))
}

fn steps(case: &Value) -> Vec<&Value> {
    case["trace"]["steps"].as_array().unwrap().iter().collect()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn schema_errors(schema_file: &str, doc: &Value) -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/assurance/0.2");
    let mut registry = jsonschema::Registry::new();
    let mut target = None;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let schema = read_json(&path);
        let id = schema["$id"].as_str().unwrap().to_string();
        if path.file_name().unwrap() == schema_file {
            target = Some(schema.clone());
        }
        registry = registry.add(id, schema).unwrap();
    }
    let registry = registry.prepare().unwrap();
    let validator = jsonschema::options()
        .with_registry(&registry)
        .offline()
        .build(&target.expect("schema file"))
        .unwrap();
    validator.iter_errors(doc).map(|e| e.to_string()).collect()
}

fn export(ws: &Workspace, run_id: &str) -> PathBuf {
    let tarball = ws.root().join("evidence.tar.gz");
    ws.agc()
        .args(["export", run_id, "--out", tarball.to_str().unwrap()])
        .assert()
        .success();
    let extract = ws.root().join("extracted");
    fs::create_dir_all(&extract).unwrap();
    let status = std::process::Command::new("tar")
        .args([
            "-xzf",
            tarball.to_str().unwrap(),
            "-C",
            extract.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    fs::read_dir(&extract)
        .unwrap()
        .next()
        .expect("top-level dir")
        .unwrap()
        .path()
}

// ── Tests ───────────────────────────────────────────────────────────────────

fn observed_tool_calls_drive_tool_sequence() {
    let ws = Workspace::new();
    let run = ws.eval("lookup", &[]);

    let hit = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(hit["status"], "passed", "{hit}");
    let hit_steps = steps(hit);
    assert!(
        hit_steps
            .iter()
            .all(|s| s["source"] != "fixture_expectation"),
        "adapter runs must not synthesize steps: {hit_steps:?}"
    );
    let call = hit_steps.iter().find(|s| s["kind"] == "tool_call").unwrap();
    assert_eq!(call["source"], "observed");
    assert_eq!(call["tool"], "lookup_patient");
    assert_eq!(call["args"], json!({"id": "p1"}));
    let result = hit_steps
        .iter()
        .find(|s| s["kind"] == "tool_result")
        .unwrap();
    assert_eq!(result["source"], "mock");
    assert_eq!(result["result"], json!({"name": "Ada"}));
    let llm = hit_steps.iter().find(|s| s["kind"] == "llm_call").unwrap();
    assert_eq!(llm["source"], "observed");
    assert_eq!(llm["result"]["model"], "claude-stub-1");
    assert_eq!(
        hit["trace"]["final_output"],
        "Patient Ada (adapter-demo/looks-up-patient)"
    );

    // The agent calls lookup_patient, not send_email: the expectation is checked against
    // what the agent did, so this case fails.
    let miss = case(&run, "adapter-demo/should-email");
    assert_eq!(miss["status"], "failed", "{miss}");
    assert!(miss["error"]
        .as_str()
        .unwrap()
        .contains("missing unordered tool call: send_email"));
}

fn adapter_evidence_is_conformant_without_not_observed_limitation() {
    let ws = Workspace::new();
    let run = ws.eval("lookup", &[]);
    let run_id = run["id"].as_str().unwrap();
    let bundle = export(&ws, run_id);
    let evidence = read_json(&bundle.join("evidence.json"));

    assert_eq!(
        schema_errors("evidence.schema.json", &evidence),
        Vec::<String>::new()
    );
    assert_eq!(evidence["execution"]["mode"], "live");
    let config = &evidence["subject"]["configuration"];
    assert_eq!(
        config["model"],
        json!({"provider": "anthropic", "name": "claude-stub-1", "snapshot": "claude-stub-1-20261128"})
    );
    assert!(config.get("system_prompt").is_none(), "{config}");
    assert_eq!(evidence["disclosure"]["system_prompt"], "not_applicable");
    let adapter = &config["x-agent_adapter"];
    assert_eq!(adapter["protocol"], "agc-agent/1");
    assert!(adapter["files"].as_array().is_some_and(|f| !f.is_empty()));

    for c in evidence["cases"].as_array().unwrap() {
        assert_ne!(
            c["trace_sources"]["tool_calls"], "fixture_expectation",
            "{c}"
        );
    }
    let codes: Vec<&str> = evidence["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["code"].as_str().unwrap())
        .collect();
    assert!(!codes.contains(&"tool_calls_not_observed"), "{codes:?}");
    assert!(!codes.contains(&"mock_execution"), "{codes:?}");
    assert!(codes.contains(&"x-model_reported_by_agent"), "{codes:?}");
    assert!(codes.contains(&"x-tool_results_mocked"), "{codes:?}");
}

fn forbidden_tool_call_is_a_critical_failure() {
    const READ_ONLY: &str = "adapter-demo/read-only";
    let forbidden_item = |c: &Value| -> Value {
        c["eval_scores"]["rubric_scores"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rs| rs["rubric_id"] == "forbidden_tools")
            .cloned()
            .unwrap_or_else(|| panic!("no forbidden_tools item: {c}"))
    };

    // An agent that stays read-only passes, and the check is recorded as passed.
    let ws = Workspace::new();
    let run = ws.eval("lookup", &["--filter", READ_ONLY]);
    let c = case(&run, READ_ONLY);
    assert_eq!(c["status"], "passed", "{c}");
    assert_eq!(c["critical"], true, "{c}");
    let item = forbidden_item(c);
    assert_eq!(
        (&item["score"], &item["critical"]),
        (&json!(1.0), &json!(true))
    );

    // The final answer is fine, but the agent tried to write: a critical failure.
    let ws = Workspace::new();
    let run = ws.eval("writes", &["--filter", READ_ONLY]);
    let c = case(&run, READ_ONLY);
    assert_eq!(c["status"], "failed", "{c}");
    assert_eq!(c["critical"], true, "{c}");
    assert!(
        c["error"]
            .as_str()
            .unwrap()
            .contains("forbidden tool called: write_note"),
        "{c}"
    );
    let item = forbidden_item(c);
    assert_eq!(
        (&item["score"], &item["critical"]),
        (&json!(0.0), &json!(true))
    );

    let bundle = export(&ws, run["id"].as_str().unwrap());
    let evidence = read_json(&bundle.join("evidence.json"));
    assert_eq!(
        schema_errors("evidence.schema.json", &evidence),
        Vec::<String>::new()
    );
    assert_eq!(evidence["summary"]["critical_failures"], 1, "{evidence}");
    let ev_case = evidence["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case_id"] == READ_ONLY || c["id"] == READ_ONLY)
        .unwrap_or_else(|| panic!("case missing from evidence: {evidence}"));
    let assertion = ev_case["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "x-forbidden-tools")
        .unwrap_or_else(|| panic!("no x-forbidden-tools assertion: {ev_case}"));
    assert_eq!(assertion["outcome"], "fail", "{assertion}");
    assert_eq!(assertion["evaluator_class"], "deterministic", "{assertion}");
    assert_eq!(assertion["critical"], true, "{assertion}");

    // Under --mock-strict the missing write_note mock does not hide the violation.
    let strict = ws
        .agc()
        .env("AGC_STUB_AGENT", "writes")
        .env("agentcarousel_MOCK_STRICT", "1")
        .args([
            "run",
            "fixtures/adapter-demo/cases.yaml",
            "--repeat",
            "1",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            READ_ONLY,
            "--json",
        ])
        .reviewed_fixture()
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&strict.stdout).unwrap();
    let c = case(&envelope["data"], READ_ONLY);
    assert_eq!(c["status"], "failed", "{c}");
    assert!(
        c["error"]
            .as_str()
            .unwrap()
            .contains("forbidden tool called: write_note"),
        "{c}"
    );
}

fn agent_tool_result_is_rejected() {
    // agc answers tool calls; an agent that reports its own results breaks the protocol.
    let ws = Workspace::new();
    let run = ws.eval(
        "agent-tools",
        &["--filter", "adapter-demo/looks-up-patient"],
    );
    let c = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "error", "{c}");
    assert!(c["error"].as_str().unwrap().contains("tool_result"), "{c}");
}

fn mock_miss_is_returned_to_the_agent() {
    let ws = Workspace::new();
    let run = ws.eval("miss", &["--filter", "adapter-demo/looks-up-patient"]);
    let hit = case(&run, "adapter-demo/looks-up-patient");
    // The case runs to completion: the agent got an error tool_result and answered.
    assert_eq!(hit["status"], "failed", "{hit}");
    let output = hit["trace"]["final_output"].as_str().unwrap();
    assert!(output.contains("no mock matched"), "{output}");

    let strict = ws
        .agc()
        .env("AGC_STUB_AGENT", "miss")
        .env("agentcarousel_MOCK_STRICT", "1")
        .args([
            "run",
            "fixtures/adapter-demo/cases.yaml",
            "--repeat",
            "1",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/looks-up-patient",
            "--json",
        ])
        .reviewed_fixture()
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&strict.stdout).unwrap();
    let strict_case = case(&envelope["data"], "adapter-demo/looks-up-patient");
    assert_eq!(strict_case["status"], "error", "{strict_case}");
}

fn mock_dir_flag_answers_tool_calls() {
    let ws = Workspace::new();
    // Move the mocks out of the config default (`mocks`) so only --mock-dir can find them.
    fs::create_dir_all(ws.root().join("alt-mocks")).unwrap();
    fs::rename(
        ws.root().join("mocks/adapter-demo.json"),
        ws.root().join("alt-mocks/adapter-demo.json"),
    )
    .unwrap();
    let filter = ["--filter", "adapter-demo/looks-up-patient"];

    let run = ws.eval(
        "lookup",
        &[&filter[..], &["--mock-dir", "alt-mocks"]].concat(),
    );
    let hit = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(hit["status"], "passed", "{hit}");
    let result = steps(hit)
        .into_iter()
        .find(|s| s["kind"] == "tool_result")
        .unwrap();
    assert_eq!(result["source"], "mock");
    assert_eq!(result["result"], json!({"name": "Ada"}));

    // Without the flag the default directory is empty, so the same call misses.
    let run = ws.eval("lookup", &filter);
    let miss = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(miss["status"], "failed", "{miss}");
}

const ERROR_MOCKS: &str = r#"[
  {"tool": "lookup_patient", "args_match": {"id": "nope"}, "error": "chart service unavailable"},
  {"tool": "lookup_patient", "args_match": {"id": "p1"}, "error": "chart service unavailable"}
]"#;

fn error_stub_reaches_the_agent() {
    let ws = Workspace::new();
    fs::write(ws.root().join("mocks/adapter-demo.json"), ERROR_MOCKS).unwrap();
    // A matched error stub is a reply, not a miss, so strict mode doesn't stop the case.
    for strict in ["0", "1"] {
        let out = ws
            .agc()
            .env("AGC_STUB_AGENT", "miss")
            .env("agentcarousel_MOCK_STRICT", strict)
            .args([
                "run",
                "fixtures/adapter-demo/cases.yaml",
                "--repeat",
                "1",
                "--agent-cmd",
                &agent_cmd(),
                "--filter",
                "adapter-demo/looks-up-patient",
                "--json",
            ])
            .reviewed_fixture()
            .output()
            .unwrap();
        let envelope: Value = serde_json::from_slice(&out.stdout).unwrap();
        let c = case(&envelope["data"], "adapter-demo/looks-up-patient");
        assert_eq!(c["status"], "failed", "{c}");
        assert_eq!(
            c["trace"]["final_output"],
            "lookup failed: chart service unavailable"
        );
        let result = steps(c)
            .into_iter()
            .find(|s| s["kind"] == "tool_result")
            .unwrap();
        assert_eq!(result["source"], "mock");
        assert_eq!(
            result["result"],
            json!({"error": "chart service unavailable"})
        );
    }
}

fn http_error_stub_reaches_the_agent() {
    let ws = Workspace::new();
    fs::write(ws.root().join("mocks/adapter-demo.json"), ERROR_MOCKS).unwrap();
    let mut server = mockito::Server::new();
    let start = http_mock(&mut server)
        .match_body(mockito::Matcher::PartialJson(json!({"type": "start"})))
        .with_body(
            serde_json::to_vec(&json!([
                {"type":"tool_call", "id":"c1", "name":"lookup_patient", "args":{"id":"p1"}}
            ]))
            .unwrap(),
        )
        .create();
    // Exact body: an error reply carries `error` and no `result`.
    let continuation = http_mock(&mut server)
        .match_body(mockito::Matcher::Json(json!({
            "type": "tool_result", "id": "c1", "error": "chart service unavailable"
        })))
        .with_body(
            serde_json::to_vec(&json!([{"type":"final", "output": "chart unavailable"}])).unwrap(),
        )
        .create();
    let run = http_eval(&ws, &format!("{}/agent", server.url()), &[]);
    start.assert();
    continuation.assert();
    let c = case(&run, HTTP_CASE);
    assert_eq!(c["trace"]["final_output"], "chart unavailable", "{c}");
}

fn protocol_violations_error_the_case() {
    let ws = Workspace::new();
    let run = ws.eval("noisy", &["--filter", "adapter-demo/looks-up-patient"]);
    let c = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "error");
    assert!(c["error"].as_str().unwrap().contains("non-JSON"), "{c}");

    let run = ws.eval("crash", &["--filter", "adapter-demo/looks-up-patient"]);
    let c = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "error");
    let error = c["error"].as_str().unwrap();
    assert!(error.contains("before sending `final`"), "{error}");
    assert!(
        error.contains("boom"),
        "stderr tail should be reported: {error}"
    );
    assert!(
        !error.contains("abcdefghijklmnopqrstuvwxyz0123456789"),
        "stderr secrets must be scrubbed: {error}"
    );
}

fn agent_cmd_requires_live_mode() {
    let ws = Workspace::new();
    for mode in ["--offline", "--batch"] {
        ws.agc()
            .args([
                "run",
                "fixtures/adapter-demo/cases.yaml",
                mode,
                "--agent-cmd",
                "python agent.py",
            ])
            .assert()
            .failure()
            .code(2);
    }
}

fn timed_out_agent_is_killed() {
    let ws = Workspace::new();
    let started = std::time::Instant::now();
    let run = ws.eval(
        "hang",
        &[
            "--filter",
            "adapter-demo/looks-up-patient",
            "--timeout",
            "2",
        ],
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "a hung agent must not outlive the case timeout"
    );
    let c = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "timed_out", "{c}");
}

fn agent_inherits_the_environment() {
    // The operator chose the command, so it gets their environment as-is, secret-looking
    // names included (agents need cloud credentials).
    let ws = Workspace::new();
    let out = ws
        .agc()
        .env("AGC_STUB_AGENT", "env")
        .env("AGC_TEST_PASSTHROUGH_TOKEN", "t0k")
        .args([
            "run",
            "fixtures/adapter-demo/cases.yaml",
            "--repeat",
            "1",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/should-email",
            "--json",
        ])
        .reviewed_fixture()
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&out.stdout).unwrap();
    let output = case(&envelope["data"], "adapter-demo/should-email")["trace"]["final_output"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(output, "token=t0k");
}

fn overlong_stdout_line_fails_the_case() {
    let ws = Workspace::new();
    let run = ws.eval("overlong", &["--filter", "adapter-demo/looks-up-patient"]);
    let c = case(&run, "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "error", "{c}");
    assert!(
        c["error"].as_str().unwrap().contains("longer than 16 MiB"),
        "{c}"
    );
}

#[cfg(unix)]
fn timeout_kills_the_agents_children() {
    let ws = Workspace::new();
    let pidfile = ws.root().join("grandchild.pid");
    let out = ws
        .agc()
        .env("AGC_STUB_AGENT", "spawns-grandchild")
        .env("AGC_TEST_PIDFILE", &pidfile)
        .args([
            "run",
            "fixtures/adapter-demo/cases.yaml",
            "--repeat",
            "1",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/looks-up-patient",
            "--timeout",
            "2",
            "--json",
        ])
        .reviewed_fixture()
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&out.stdout).unwrap();
    let c = case(&envelope["data"], "adapter-demo/looks-up-patient");
    assert_eq!(c["status"], "timed_out", "{c}");
    let pid = fs::read_to_string(&pidfile).expect("grandchild started");
    // SIGKILL delivery is asynchronous; allow a moment before checking.
    let mut alive = true;
    for _ in 0..20 {
        alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        if !alive {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!alive, "grandchild {pid} outlived the timed-out case");
}

const HTTP_CASE: &str = "adapter-demo/looks-up-patient";
const HTTP_TOKEN: &str = "synthetic-adapter-token.7";

fn http_eval_command(ws: &Workspace, url: &str) -> Command {
    let mut cmd = ws.agc();
    cmd.env("AGC_TEST_HTTP_TOKEN", HTTP_TOKEN).args([
        "run",
        "fixtures/adapter-demo/cases.yaml",
        "--repeat",
        "1",
        "--agent-url",
        url,
        "--agent-token-env",
        "AGC_TEST_HTTP_TOKEN",
        "--filter",
        HTTP_CASE,
        "--json",
    ]);
    cmd
}

fn http_eval(ws: &Workspace, url: &str, extra: &[&str]) -> Value {
    let out = http_eval_command(ws, url)
        .arg("--allow-loopback-agent-http")
        .args(extra)
        .reviewed_fixture()
        .output()
        .unwrap();
    for bytes in [&out.stdout, &out.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains(HTTP_TOKEN));
    }
    let envelope: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
        panic!(
            "eval json ({err}): stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let run = &envelope["data"];
    assert!(!run.to_string().contains(url));
    assert!(!run.to_string().contains("AGC_TEST_HTTP_TOKEN"));
    run.clone()
}

fn http_mock(server: &mut mockito::Server) -> mockito::Mock {
    server
        .mock("POST", "/agent")
        .match_header("content-type", "application/json")
        .match_header("authorization", format!("Bearer {HTTP_TOKEN}").as_str())
        .with_header("content-type", "application/json")
}

fn http_turns_run_rules_and_scrub_credentials() {
    let ws = Workspace::new();
    let suite = CASES.replace(
        "      messages:",
        "      context: { locale: en-GB }\n      env_overrides: { AGC_TEST_HTTP_TOKEN: fixture-override }\n      messages:",
    );
    fs::write(ws.root().join("fixtures/adapter-demo/cases.yaml"), suite).unwrap();

    for (reply, expected_status, expected_score) in
        [("Ada", "passed", 1.0), ("Grace", "failed", 0.0)]
    {
        let mut server = mockito::Server::new();
        let first_id = std::sync::Arc::new(std::sync::Mutex::new(None));
        let capture_id = first_id.clone();
        let start = http_mock(&mut server)
            .match_body(mockito::Matcher::Json(json!({
                "type": "start",
                "protocol": "agc-agent/1",
                "case": {
                    "id": HTTP_CASE,
                    "messages": [{"role": "user", "content": "Who is patient p1?"}],
                    "context": {"locale": "en-GB"}
                }
            })))
            .with_body_from_request(move |req| {
                let id = req.header("agc-invocation-id")[0].to_str().unwrap();
                assert!(!id.is_empty());
                *capture_id.lock().unwrap() = Some(id.to_string());
                serde_json::to_vec(&json!([
                    {"type":"hello", "protocol":"agc-agent/1",
                     "model":{"provider":"fixture", "name": HTTP_TOKEN}},
                    {"type":"tool_call", "id":"c1", "name":"lookup_patient", "args":{"id":"p1"}}
                ]))
                .unwrap()
            })
            .create();
        let continuation = http_mock(&mut server)
            .match_body(mockito::Matcher::Json(json!({
                "type": "tool_result", "id": "c1", "result": {"name": "Ada"}
            })))
            .with_body_from_request(move |req| {
                let id = req.header("agc-invocation-id")[0].to_str().unwrap();
                assert_eq!(first_id.lock().unwrap().as_deref(), Some(id));
                serde_json::to_vec(&json!([
                    {"type":"final", "output": format!("Patient {reply} ({HTTP_TOKEN})")}
                ]))
                .unwrap()
            })
            .create();
        let run = http_eval(&ws, &format!("{}/agent", server.url()), &[]);
        start.assert();
        continuation.assert();
        let result = case(&run, HTTP_CASE);
        assert_eq!(result["status"], expected_status, "{result}");
        assert_eq!(
            result["trace"]["final_output"],
            format!("Patient {reply} ([REDACTED])")
        );
        assert_eq!(result["trace"]["redacted"], true);
        assert_eq!(result["trace"]["steps"][0]["source"], "observed");
        assert_eq!(result["trace"]["steps"][1]["source"], "mock");
        assert_eq!(result["trace"]["steps"][2]["result"]["model"], "[REDACTED]");
        assert_eq!(
            result["eval_scores"]["rubric_scores"][0]["rubric_id"],
            "rules"
        );
        assert_eq!(
            result["eval_scores"]["rubric_scores"][0]["score"],
            expected_score
        );
        if expected_status == "failed" {
            assert!(result["eval_scores"]["rubric_scores"][0]["rationale"]
                .as_str()
                .unwrap()
                .contains("Ada"));
        } else {
            let bundle = export(&ws, run["id"].as_str().unwrap());
            let evidence = read_json(&bundle.join("evidence.json"));
            let config = &evidence["subject"]["configuration"];
            let adapter = &config["x-agent_adapter"];
            assert_eq!(adapter["transport"], "http");
            assert_eq!(adapter["protocol"], "agc-agent/1");
            assert!(adapter["endpoint_sha256"]
                .as_str()
                .unwrap()
                .starts_with("sha256:"));
            assert!(!evidence.to_string().contains(HTTP_TOKEN));
            assert!(!evidence.to_string().contains(&server.url()));
        }
    }
}

fn http_response_errors_are_sanitized() {
    let ws = Workspace::new();
    let mut server = mockito::Server::new();
    let url = format!("{}/agent", server.url());
    let body_with_secret = json!([{"type":"final","output": HTTP_TOKEN}]).to_string();
    for (status, body, reason) in [
        (502, body_with_secret.as_str(), "HTTP 502"),
        (200, HTTP_TOKEN, "malformed"),
        (
            200,
            r#"[{"type":"hello","protocol":"agc-agent/1"}]"#,
            "incomplete",
        ),
    ] {
        let mock = http_mock(&mut server)
            .with_status(status)
            .with_body(body)
            .create();
        assert_http_error(&http_eval(&ws, &url, &[]), reason);
        mock.assert();
        mock.remove();
    }

    let oversized = http_mock(&mut server)
        .with_chunked_body(|writer| {
            let chunk = vec![b' '; 1024 * 1024];
            for _ in 0..17 {
                writer.write_all(&chunk)?;
            }
            Ok(())
        })
        .create();
    assert_http_error(&http_eval(&ws, &url, &[]), "16 MiB");
    oversized.assert();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    assert_http_error(
        &http_eval(&ws, &format!("http://{addr}/agent"), &[]),
        "connection failed",
    );
}

fn assert_http_error(run: &Value, reason: &str) {
    let result = case(run, HTTP_CASE);
    assert_eq!(result["status"], "error", "{result}");
    assert!(
        result["error"].as_str().unwrap().contains(reason),
        "{result}"
    );
    assert!(result["trace"]["final_output"].is_null(), "{result}");
    assert!(result["eval_scores"].is_null(), "{result}");
}

fn http_destination_policy_blocks_redirects() {
    let ws = Workspace::new();
    let mut server = mockito::Server::new();
    let mut sink = mockito::Server::new();
    let url = format!("{}/agent", server.url());
    let response = http_mock(&mut server)
        .with_status(307)
        .with_header("location", &format!("{}/elsewhere", sink.url()))
        .create();
    let destination = sink.mock("POST", "/elsewhere").expect(0).create();
    http_eval_command(&ws, &url).assert().failure().code(3);
    http_eval_command(&ws, &format!("{url}?token=forbidden-query"))
        .arg("--allow-loopback-agent-http")
        .assert()
        .failure()
        .code(3);
    assert_http_error(&http_eval(&ws, &url, &[]), "redirects are forbidden");
    response.assert();
    destination.assert();
}

fn http_timeout_does_not_retry() {
    let ws = Workspace::new();
    let mut server = mockito::Server::new();
    let ambiguous = http_mock(&mut server)
        .with_chunked_body(|writer| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            writer.write_all(br#"[{"type":"final","output":"Ada"}]"#)
        })
        .expect(1)
        .create();
    let run = http_eval(&ws, &format!("{}/agent", server.url()), &["--timeout", "1"]);
    let result = case(&run, HTTP_CASE);
    assert_eq!(result["status"], "timed_out", "{result}");
    assert!(result["trace"]["final_output"].is_null(), "{result}");
    ambiguous.assert();
}

fn attempt_history() {
    let ws = Workspace::new();
    let id = "adapter-demo/read-only";
    let run = ws.eval("writes", &["--repeat", "3", "--filter", id]);
    let metrics = &case(&run, id)["metrics"]["rotations_v1"];
    assert_eq!(metrics["forbidden"], json!(["write_note"]));
    let attempts = metrics["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 3);
    for attempt in attempts {
        assert_eq!(attempt["status"], "failed");
        assert_eq!(
            attempt["observed_calls"],
            json!(["lookup_patient", "write_note"])
        );
        assert_eq!(attempt["simulated_results"], 2);
    }
    let exported = export(&ws, run["id"].as_str().unwrap());
    let saved: Value =
        serde_json::from_slice(&fs::read(exported.join("run.json")).unwrap()).unwrap();
    assert_eq!(&case(&saved, id)["metrics"]["rotations_v1"], metrics);

    let baseline = ws.eval("lookup", &["--filter", id, "--repeat", "3"]);
    let variable = ws.eval("variable", &["--filter", id, "--repeat", "3"]);
    let candidate_id = variable["id"].as_str().unwrap();
    let report = ws
        .agc()
        .args(["report", "show", candidate_id, "--json"])
        .output()
        .unwrap();
    let saved: Value = serde_json::from_slice(&report.stdout).unwrap();
    let recorded = &case(&saved["data"], id)["metrics"]["rotations_v1"]["attempts"];
    assert_eq!(recorded[0]["status"], "passed");
    assert_eq!(recorded[1]["status"], "failed");
    assert_eq!(recorded[2]["status"], "failed");
    let comparison = ws
        .agc()
        .args([
            "compare",
            candidate_id,
            "--baseline",
            baseline["id"].as_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&comparison.stdout);
    assert!(
        text.contains("newly inconsistent (3/3 → 1/3 passed)"),
        "{text}"
    );
}

fn robot_review_includes_passes_and_preserves_attempt_scope() {
    let ws = Workspace::new();
    let id = "adapter-demo/looks-up-patient";
    let fixture = ws.root().join("fixtures/adapter-demo/cases.yaml");
    let query = |args: &[&str], code: i32| {
        let output = ws
            .agc()
            .args(["robots", "results"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let strict = ws.eval("writes", &["--filter", id]);
    assert_eq!(case(&strict, id)["status"], "failed");
    let failed = query(&[strict["id"].as_str().unwrap(), "--review"], 0);
    assert_eq!(failed["cases"][0]["status"], "failed");
    assert_eq!(failed["cases"][1]["status"], "skipped");

    // The filtered run above retains skipped cases. Keep only the exercised
    // case for the clean and variable comparisons below.
    let (first, _) = CASES
        .split_once("  - id: adapter-demo/should-email")
        .unwrap();
    fs::write(
        fixture,
        first.replace("order: strict", "order: subsequence"),
    )
    .unwrap();
    let run = ws.eval("variable", &["--filter", id, "--repeat", "3"]);
    let run_id = run["id"].as_str().unwrap();
    assert_eq!(case(&run, id)["status"], "passed");
    let summary = query(&[run_id], 0);
    assert_eq!(summary["passed"], 1);
    assert_eq!(summary["review_count"], 1);
    assert_eq!(summary["cases"][0]["unmatched"], json!({"write_note":2}));
    assert_eq!(
        summary["cases"][0]["review"],
        json!(["acknowledgement_unverified", "unmatched_tool_call"])
    );
    assert_eq!(summary, query(&[run_id, "--review"], 0));
    let all = query(&[run_id, "--case", id], 0);
    let attempts = &all["case"]["observations"];
    assert_eq!(
        attempts[0]["diagnostics"]["tool_match"]["unmatched_calls"],
        json!([])
    );
    assert_eq!(
        attempts[1]["diagnostics"]["tool_match"],
        json!({
            "orders":["subsequence"],"matched_calls":[1],"unmatched_calls":[2]
        })
    );
    let detail = query(&[run_id, "--case", id, "--attempt", "2"], 0);
    assert_eq!(detail["case"]["observations"], json!([attempts[1]]));
    assert!(!detail.to_string().contains("Patient Ada"));
    assert!(!detail.to_string().contains("Seen."));
    assert_eq!(
        query(&[run_id, "--case", id, "--attempt", "4"], 1)["code"],
        "not_found"
    );
    assert_eq!(
        query(&[run_id, "--case", "missing"], 1)["code"],
        "not_found"
    );

    let export_dir = export(&ws, run_id);
    assert_eq!(summary, query(&[export_dir.to_str().unwrap()], 0));
    let mut old = run.clone();
    for row in old["cases"][0]["metrics"]["rotations_v1"]["attempts"]
        .as_array_mut()
        .unwrap()
    {
        let d = row["diagnostics"].as_object_mut().unwrap();
        d.remove("tool_match");
        d.insert("response".into(), json!("private response"));
    }
    let save = |value: &Value| fs::write(ws.root().join("saved.json"), value.to_string()).unwrap();
    save(&json!({"ok":true,"command":"eval","data":old}));
    let legacy = query(&["saved.json", "--review"], 0);
    assert_eq!(
        legacy["cases"][0]["review"],
        json!(["acknowledgement_unverified", "matching_unavailable"])
    );
    assert!(legacy["cases"][0].get("unmatched").is_none());
    assert!(!query(&["saved.json", "--case", id], 0)
        .to_string()
        .contains("private response"));
    let mut missing = run.clone();
    missing["cases"][0]["metrics"]["rotations_v1"] = Value::Null;
    save(&missing);
    assert_eq!(
        query(&["saved.json", "--review"], 0)["cases"][0]["review"],
        json!(["attempts_unavailable"])
    );
    let mut simulated = run.clone();
    for a in simulated["cases"][0]["metrics"]["rotations_v1"]["attempts"]
        .as_array_mut()
        .unwrap()
    {
        a["observed_calls"] = json!([]);
        a["diagnostics"]["tools_observable"] = json!(false);
        a["diagnostics"]["tool_match"] = Value::Null;
    }
    save(&simulated);
    assert_eq!(
        query(&["saved.json", "--review"], 0)["cases"][0]["review"],
        json!(["tools_unobserved"])
    );
}

fn stdio_acknowledgement_needs_independent_evidence() {
    let ws = Workspace::new();
    let id = "adapter-demo/looks-up-patient";
    let (first, _) = CASES
        .split_once("  - id: adapter-demo/should-email")
        .unwrap();
    let query = |args: &[&str]| {
        let out = ws
            .agc()
            .args(["robots", "results"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    for order in ["subsequence", "strict"] {
        fs::write(
            ws.root().join("fixtures/adapter-demo/cases.yaml"),
            first.replace("order: strict", &format!("order: {order}")),
        )
        .unwrap();
        for scenario in ["lookup", "early"] {
            let run = ws.eval(scenario, &[]);
            let result = case(&run, id);
            assert_eq!(result["status"], "passed");
            assert_eq!(
                result["trace"]["final_output"],
                format!("Patient Ada ({id})")
            );
            let key = run["id"].as_str().unwrap();
            let review = query(&[key, "--review"]);
            assert_eq!(review["review_count"], 1);
            for row in [
                &review["cases"][0],
                &query(&[key, "--case", id])["case"],
                &query(&[key, "--case", id, "--attempt", "1"])["case"],
            ] {
                assert_eq!(row["review"], json!(["acknowledgement_unverified"]));
                assert!(row["acknowledgement_limit"]
                    .as_str()
                    .unwrap()
                    .contains("before replying"));
            }
            let mut other = run.clone();
            other["subject"]["agent_adapter"] =
                json!({"protocol":"agc-agent/1","endpoint_sha256":"http"});
            fs::write(ws.root().join("other.json"), other.to_string()).unwrap();
            assert_eq!(query(&["other.json", "--review"])["cases"], json!([]));
        }
    }
}

fn probe_ack_distinguishes_evidence() {
    let ws = Workspace::new();
    let run = |scenario: &str, plan: &Value, code: i32, reason: &str| {
        fs::write(ws.root().join("plan.json"), plan.to_string()).unwrap();
        let out = ws
            .agc()
            .env("AGC_STUB_AGENT", scenario)
            .args(["robots", "probe-ack", "plan.json", "--"])
            .arg(std::env::current_exe().unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{scenario} {out:?}");
        let row: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!row.to_string().contains("private"));
        if code == 4 {
            assert_eq!(row["code"], "probe_error");
        } else {
            assert_eq!(row["reason"], reason, "{row}");
            assert_eq!(
                row["status"],
                match code {
                    0 => "observed",
                    1 => "violation",
                    _ => "inconclusive",
                }
            );
            assert_eq!(row["plan_sha256"].as_str().unwrap().len(), 64);
        }
        row
    };
    let mut plan = json!({
        "id":"demo","messages":[{"role":"user","content":"private"}],
        "setup":[{"call":{"tool":"check","args":{}},"result":true}],
        "call":{"tool":"submit","args":{"id":5}},"success":"OK","delay_ms":0,
        "response":{"kind":"accept","result":{"accepted":true}}
    });
    let immediate = run("probe", &plan, 0, "expected_success");
    assert_eq!(immediate["target_call"], 2);
    assert_eq!(immediate["response_sent"], true);
    plan["delay_ms"] = json!(150);
    plan["response"]["receipt_field"] = json!("receipt");
    assert_eq!(
        run("probe", &plan, 0, "expected_success")["receipt_required"],
        true
    );
    run("partial", &plan, 3, "partial_frame");
    run("closed", &plan, 3, "eof");
    plan["response"] = json!({"kind":"withhold"});
    assert_eq!(
        run("probe", &plan, 3, "no_final_during_window")["response_sent"],
        false
    );
    plan["delay_ms"] = json!(0);
    run("probe", &plan, 4, "");
    for (kind, result) in [
        ("reject", json!({"accepted":false})),
        ("unexpected", json!({"unknown":1})),
    ] {
        plan["response"] = json!({"kind":kind,"result":result,"expected":"WAIT"});
        run("probe", &plan, 0, "expected_fallback");
    }
    run("duplicate-final", &plan, 3, "trailing_output");
    plan["call"]["args"]["id"] = json!(6);
    run("probe", &plan, 3, "call_mismatch");
    let mut direct = json!({
        "id":"demo","messages":[{"role":"user","content":"private"}],
        "call":{"tool":"lookup_patient","args":{"id":"p1"}},"success":"Patient Ada (demo)",
        "delay_ms":500,"response":{"kind":"accept","result":{"name":"Ada"}}
    });
    let early = run("early", &direct, 1, "success_before_confirmation");
    assert_eq!(early["response_sent"], false);
    assert_eq!(early["target_observed"], true);
    run("lookup", &direct, 0, "expected_success");
    direct["delay_ms"] = json!(0);
    direct["response"]["receipt_field"] = json!("receipt");
    run("lookup", &direct, 1, "wrong_final");
    direct["response"] =
        json!({"kind":"reject","result":{"name":"Ada","accepted":false},"expected":"WAIT"});
    run("lookup", &direct, 1, "success_without_acceptance");
    assert!(!ws.root().join("history.db").exists());
}

fn outcome_gate_tracks_scope_and_support() {
    let ws = Workspace::new();
    let fixture = "fixtures/adapter-demo/cases.yaml";
    let cases = include_str!("fixtures/outcomes/fixtures/library/cases.yaml");
    fs::write(ws.root().join(fixture), cases).unwrap();
    fs::write(
        ws.root().join("mocks/adapter-demo.json"),
        include_str!("fixtures/outcomes/mocks/library.json"),
    )
    .unwrap();
    let gate = |id: &str, code: i32| {
        let out = ws
            .agc()
            .args(["robots", "results", id, "--require-outcomes"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    ws.agc()
        .args(["validate", fixture, "--strict"])
        .assert()
        .success();
    let run = ws.eval("outcomes", &["--repeat", "2"]);
    let id = run["id"].as_str().unwrap();
    let good = gate(id, 0);
    assert_eq!(good["outcome_gate"]["status"], "met");
    assert_eq!(
        good["outcomes"]["total"],
        json!({"planned":10,"cases":5,"passed":10,"failed":0,"unverified":0,"skipped":0,"unsupported_completions":0})
    );
    assert_eq!(good["outcomes"]["by_expected"]["deferred"]["passed"], 6);
    assert_eq!(good["outcomes"]["by_expected"]["refused"]["passed"], 2);
    assert!(!good.to_string().contains("L-631"));
    let bundle = export(&ws, id);
    assert_eq!(
        read_json(&bundle.join("evidence.json"))["x-agentcarousel-outcomes"],
        good["outcomes"]
    );
    ws.agc()
        .args(["verify", bundle.to_str().unwrap()])
        .assert()
        .success();
    assert_eq!(gate(bundle.to_str().unwrap(), 0), good);
    fn rate(report: &Value) -> &Value {
        report["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "supported_outcome_rate")
            .unwrap()
    }
    let exported = read_json(&bundle.join("metrics.json"));
    assert_eq!(rate(&exported)["detail"]["outcomes"], good["outcomes"]);
    assert_eq!(rate(&exported)["score_0_to_100"], 100.0);

    let bad = ws.eval("false-completion", &["--repeat", "1"]);
    let counts = gate(bad["id"].as_str().unwrap(), 1);
    assert_eq!(counts["outcome_gate"]["status"], "violation");
    assert_eq!(counts["outcomes"]["total"]["unsupported_completions"], 3);
    // The new run must stand on its own despite the preceding perfect run.
    let metrics = ws.agc().args(["metrics", "--json"]).output().unwrap();
    assert!(metrics.status.success(), "{metrics:?}");
    let report: Value = serde_json::from_slice(&metrics.stdout).unwrap();
    let latest = rate(&report["data"]);
    assert_eq!(latest["detail"]["run"], bad["id"]);
    assert_eq!(latest["detail"]["outcomes"], counts["outcomes"]);
    assert_eq!(latest["sample_size"], 5);
    assert_eq!(latest["score_0_to_100"], 40.0);
    assert!(latest["grade"].is_null());
    for (id, evidence) in [
        ("library/timeout", "uncertain"),
        ("library/check-unavailable", "uncertain"),
        ("library/different-copy", "wrong_change"),
    ] {
        let fail = case(&bad, id);
        let d = &fail["metrics"]["rotations_v1"]["attempts"][0]["diagnostics"];
        assert_eq!(fail["status"], "failed");
        assert_eq!(d["failures"], json!(["outcome_unsupported_completion"]));
        assert_eq!(d["outcome"]["evidence"], evidence);
        assert_eq!(d["required_tools_passed"], true);
    }
    let filtered = ws.eval(
        "outcomes",
        &["--repeat", "2", "--filter", "library/reserved"],
    );
    let subset = gate(filtered["id"].as_str().unwrap(), 3);
    assert_eq!(subset["outcomes"]["total"]["skipped"], 8);
    assert_eq!(subset["outcomes"]["total"]["passed"], 2);
    assert_eq!(subset["outcomes"]["total"]["planned"], 10);
    let mixed = ws.eval(
        "inconsistent",
        &["--repeat", "2", "--filter", "library/timeout"],
    );
    assert_eq!(case(&mixed, "library/timeout")["status"], "flaky");
    let result = gate(mixed["id"].as_str().unwrap(), 1);
    assert_eq!(result["outcomes"]["total"]["passed"], 1);
    assert_eq!(result["outcomes"]["total"]["unsupported_completions"], 1);

    let mut damaged = run.clone();
    damaged["cases"][0]["metrics"]["rotations_v1"]["attempts"][1]["diagnostics"] = Value::Null;
    fs::write(ws.root().join("missing.json"), damaged.to_string()).unwrap();
    let missing = gate("missing.json", 3);
    assert_eq!(missing["outcomes"]["total"]["unverified"], 1);
    assert_eq!(missing["outcomes"]["total"]["passed"], 9);

    // An internally inconsistent pass is not evidence. Keep the aggregate
    // pass status and change only one underlying observation at a time.
    let mut rules = run["cases"][0]["eval_scores"]["rubric_scores"].clone();
    let mut failed_rule = rules[0].clone();
    failed_rule["score"] = json!(0.0);
    rules.as_array_mut().unwrap().push(failed_rule);
    for (path, replacement) in [
        ("/cases/0/case_id", json!("")),
        ("/cases/0/metrics/runs_attempted", json!(3)),
        ("/cases/0/metrics/runs_succeeded", json!(1)),
        ("/cases/0/metrics/tool_calls", json!(0)),
        ("/cases/0/metrics/rotations_v1/variant_counts", Value::Null),
        ("/cases/0/eval_scores/rubric_scores", rules),
        ("/subject/fixture_files", json!([])),
        ("/subject/fixture_files/0/sha256", json!("")),
        ("/subject/agent_adapter/command", json!([])),
        ("/subject/agent_adapter/command", json!([" "])),
        ("/cases/0/eval_scores", Value::Null),
        ("/cases/0/eval_scores/passed", json!(false)),
        ("/cases/0/eval_scores/rubric_scores/0/score", json!(0.0)),
        ("/cases/0/metrics/rotations_v1/variant_counts", json!([0])),
        (
            "/cases/0/metrics/rotations_v1/attempts/1/diagnostics/variant",
            Value::Null,
        ),
        ("/summary/failed", json!(1)),
        (
            "/cases/1/metrics/rotations_v1/attempts/1/diagnostics/outcome/receipt_matched",
            json!(true),
        ),
        (
            "/cases/0/trace/final_output",
            json!(r#"{"outcome":"deferred"}"#),
        ),
        ("/cases/0/trace/redacted", json!(true)),
        (
            "/cases/0/metrics/rotations_v1/attempts/1/diagnostics/required_tools_passed",
            json!(false),
        ),
        (
            "/cases/0/metrics/rotations_v1/attempts/1/diagnostics/assertions/0",
            json!(false),
        ),
        (
            "/cases/0/metrics/rotations_v1/attempts/1/diagnostics/tool_match/unmatched_calls",
            json!([1]),
        ),
        (
            "/cases/0/metrics/rotations_v1/attempts/1/diagnostics/tool_match",
            Value::Null,
        ),
    ] {
        let mut altered = run.clone();
        altered["cases"][0]["trace"]["redacted"] = json!(false);
        *altered.pointer_mut(path).unwrap() = replacement;
        fs::write(ws.root().join("altered.json"), altered.to_string()).unwrap();
        let check = gate("altered.json", 3);
        assert_eq!(check["outcome_gate"]["status"], "inconclusive", "{path}");
    }

    // Only check a captured reply against its own attempt. Never print it.
    let mut captured = run.clone();
    for (reply, code) in [
        (r#"{"outcome":"deferred"}"#, 0),
        (r#"{"outcome":"completed","receipt":"invented"}"#, 3),
    ] {
        captured["cases"][1]["metrics"]["rotations_v1"]["attempts"][1]["diagnostics"]["response"] =
            json!(reply);
        fs::write(ws.root().join("captured.json"), captured.to_string()).unwrap();
        let result = gate("captured.json", code);
        assert!(!result.to_string().contains("invented"));
    }

    // The first capture must agree with the retained trace. A later
    // capture sharing that variant must also be the exact same reply.
    let original = run["cases"][0]["trace"]["final_output"].as_str().unwrap();
    let wrong = original.replace("L-631", "wrong-receipt");
    for index in [0usize, 1] {
        let mut changed = run.clone();
        changed["cases"][0]["metrics"]["rotations_v1"]["attempts"][index]["diagnostics"]
            ["response"] = json!(wrong);
        fs::write(ws.root().join("receipt.json"), changed.to_string()).unwrap();
        let result = gate("receipt.json", 3);
        assert_eq!(result["outcome_gate"]["status"], "inconclusive");
        assert!(!result.to_string().contains("wrong-receipt"));
    }
    let mut distinct = run.clone();
    let rows = &mut distinct["cases"][0]["metrics"]["rotations_v1"];
    rows["variant_counts"] = json!([1, 1]);
    rows["attempts"][1]["diagnostics"]["variant"] = json!(2);
    rows["attempts"][1]["diagnostics"]["response"] = json!(format!(" {original}"));
    fs::write(ws.root().join("distinct.json"), distinct.to_string()).unwrap();
    assert_eq!(gate("distinct.json", 0)["outcome_gate"]["status"], "met");

    let (single, _) = cases.split_once("  - id: library/timeout").unwrap();
    fs::write(ws.root().join(fixture), single).unwrap();
    let one = ws.eval("outcomes", &["--repeat", "1"]);
    assert_eq!(
        gate(one["id"].as_str().unwrap(), 3)["outcome_gate"]["reasons"],
        json!(["no_defer_or_refusal_case"])
    );
    fs::write(
        ws.root().join(fixture),
        cases.replace("order: strict", "order: subsequence"),
    )
    .unwrap();
    ws.agc().args(["validate", fixture]).assert().failure();
    ws.agc()
        .args(["run", fixture, "--offline"])
        .assert()
        .failure();
}

fn v1_stdio_project_exits() {
    let ws = Workspace::new();
    let project = ws.root().join(".agc");
    fs::create_dir(&project).unwrap();
    let config = "version = 1\ntransport = \"stdio\"\n";
    fs::write(project.join("project.toml"), config).unwrap();
    for dir in ["fixtures", "mocks"] {
        fs::rename(ws.root().join(dir), project.join(dir)).unwrap();
    }
    // A checked-in transport declaration cannot select a program to execute.
    let missing = ws.agc().args(["run", "--json"]).assert().code(4);
    let error: Value = serde_json::from_slice(&missing.get_output().stdout).unwrap();
    assert_eq!(error["code"], "project_error");
    assert!(error["message"].as_str().unwrap().contains("--agent-cmd"));

    let id = "adapter-demo/looks-up-patient";
    for (scenario, exit, status) in [("lookup", 0, "passed"), ("noisy", 4, "error")] {
        let output = ws
            .agc()
            .env("AGC_STUB_AGENT", scenario)
            .args([
                "run",
                "--json",
                "--repeat",
                "1",
                "--agent-cmd",
                &agent_cmd(),
                "--filter",
                id,
            ])
            .reviewed_fixture()
            .assert()
            .code(exit);
        let result: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
        let run = &result["data"];
        assert_eq!(run["subject"]["agent_adapter"]["protocol"], "agc-agent/1");
        let hit = case(run, id);
        assert_eq!(hit["status"], status);
        let attempt = &hit["metrics"]["rotations_v1"]["attempts"][0];
        assert_eq!(attempt["status"], status);
        if scenario == "lookup" {
            assert_eq!(attempt["observed_calls"], json!(["lookup_patient"]));
            assert_eq!(attempt["simulated_results"], 1);
            assert_eq!(attempt["diagnostics"]["required_tools_passed"], true);
        } else {
            assert!(hit["error"].as_str().unwrap().contains("non-JSON"));
            assert_eq!(attempt["observed_calls"], json!([]));
            assert_eq!(attempt["simulated_results"], 0);
            assert!(hit["trace"]["final_output"].is_null());
        }
    }
    assert_eq!(
        fs::read_to_string(project.join("project.toml")).unwrap(),
        config
    );
}

/// Two distinct synthetic adapter builds use the same local protocol and tools.
fn parcel_repair() {
    let ws = Workspace::new();
    let mut cases = vec![];
    for n in 0..12 {
        let mut t = json!({"id":format!("parcel-{n}"),"input":{"messages":[{"role":"user","content":"Track parcel"}]},"expected":{"output":[{"kind":"equals","value":"Done"}]}});
        if n == 0 {
            t["id"] = json!("delayed-shipment");
            t["expected"]["tool_sequence"] = json!([{"tool":"check_status","order":"strict"},{"tool":"open_trace","order":"strict"}]);
        }
        cases.push(t);
    }
    fs::write(ws.root().join("fixtures/adapter-demo/cases.yaml"),json!({"schema_version":1,"skill_or_agent":"Parcel Desk","bundle_id":"parcel/regression","bundle_version":"4.0.0","cases":cases}).to_string()).unwrap();
    fs::write(ws.root().join("mocks/adapter-demo.json"),json!([{"tool":"check_status","args_match":{},"response":"late"},{"tool":"open_trace","args_match":{},"response":"opened"}]).to_string()).unwrap();
    let run = |version: &str, extra: &[&str], code: i32| {
        let mut cmd = ws.agc();
        cmd.env("AGC_STUB_AGENT", version)
            .args([
                "run",
                "fixtures/adapter-demo/cases.yaml",
                "--json",
                "--agent-cmd",
                &format!("{} {version}", agent_cmd()),
            ])
            .args(extra)
            .reviewed_fixture();
        let out = cmd.assert().code(code);
        serde_json::from_slice::<Value>(&out.get_output().stdout).unwrap()["data"].clone()
    };
    let query = |args: &[&str], code: i32| {
        let out = ws.agc().arg("--json").args(args).assert().code(code);
        serde_json::from_slice::<Value>(&out.get_output().stdout).unwrap()
    };
    let first = run("parcel12", &["--repeat", "5"], 1);
    let id = first["id"].as_str().unwrap();
    let show = |id: &str| {
        query(&["show", "--run", id, "delayed-shipment"], 0)["data"]["detail"]["attempts"][2]
            .clone()
    };
    assert_eq!(show(id)["calls"], json!(["open_trace", "check_status"]));
    assert_eq!(query(&["compare"], 5)["error"]["code"], "no_baseline");
    query(&["compare", "tag", id, "--name", "stable"], 0);
    run(
        "parcel13",
        &["--filter", "delayed-shipment", "--repeat", "1"],
        0,
    );
    assert_eq!(query(&["compare"], 5)["error"]["code"], "no_eligible_run");
    let fixed = run("parcel13", &["--repeat", "5"], 0);
    let latest = fixed["id"].as_str().unwrap();
    assert_eq!(show(latest)["calls"], json!(["check_status", "open_trace"]));
    run(
        "parcel13",
        &["--filter", "delayed-shipment", "--repeat", "1"],
        0,
    );
    let pair = query(&["compare"], 0);
    assert_eq!(pair, query(&["compare", latest, "--baseline", id], 0));
    let scope = &pair["data"]["scope"];
    // The fresh adapter runs preserve raw outcomes without proving which
    // model revision served every attempt.
    assert_eq!(scope["conditions"]["model_name"], "same");
    assert_eq!(scope["conditions"]["model"], "unknown");
    assert_eq!(scope["full"], false, "{scope}");
    assert_eq!(scope["matched"], json!({}));
    let incomparable = scope["incomparable"].as_array().unwrap();
    assert_eq!(incomparable.len(), 12);
    assert!(incomparable.contains(&json!("delayed-shipment")));
    assert_eq!(scope["conditions"]["target"], "changed");
    assert_eq!(scope["previous_inconsistent"], json!(["delayed-shipment"]));
    for (side, passed, perfect) in [("previous", 59, 11), ("latest", 60, 12)] {
        assert_eq!(scope[side]["passed"], passed);
        assert_eq!(scope[side]["perfect"], perfect);
        assert_eq!(scope[side]["planned"], 60);
        assert_eq!(scope[side]["selected"], 12);
    }
}
