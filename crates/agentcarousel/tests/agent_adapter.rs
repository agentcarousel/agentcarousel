//! Agent adapter (`agc-agent/1`) end to end. This test binary is also the stub agent: run
//! with `AGC_STUB_AGENT=<scenario>` it speaks the protocol on stdio instead of running tests,
//! so the suite needs no Python or shell and runs on every CI platform. `harness = false`.
use assert_cmd::Command;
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
        (
            "observed_tool_calls_drive_tool_sequence",
            observed_tool_calls_drive_tool_sequence,
        ),
        (
            "adapter_evidence_is_conformant_without_not_observed_limitation",
            adapter_evidence_is_conformant_without_not_observed_limitation,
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

    match scenario {
        "lookup" => {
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
        let mut cmd = Command::cargo_bin("agentcarousel").unwrap();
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
                "eval",
                "fixtures/adapter-demo/cases.yaml",
                "--execution-mode",
                "live",
                "--agent-cmd",
                &agent_cmd(),
                "--json",
            ])
            .args(extra)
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/assurance/0.1");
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
            "eval",
            "fixtures/adapter-demo/cases.yaml",
            "--execution-mode",
            "live",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/looks-up-patient",
            "--json",
        ])
        .output()
        .unwrap();
    let envelope: Value = serde_json::from_slice(&strict.stdout).unwrap();
    let strict_case = case(&envelope["data"], "adapter-demo/looks-up-patient");
    assert_eq!(strict_case["status"], "error", "{strict_case}");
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
    for mode in ["mock", "batch"] {
        ws.agc()
            .args([
                "eval",
                "fixtures/adapter-demo/cases.yaml",
                "--execution-mode",
                mode,
                "--agent-cmd",
                "python agent.py",
            ])
            .assert()
            .failure()
            .code(3);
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
            "eval",
            "fixtures/adapter-demo/cases.yaml",
            "--execution-mode",
            "live",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/should-email",
            "--json",
        ])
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
            "eval",
            "fixtures/adapter-demo/cases.yaml",
            "--execution-mode",
            "live",
            "--agent-cmd",
            &agent_cmd(),
            "--filter",
            "adapter-demo/looks-up-patient",
            "--timeout",
            "2",
            "--json",
        ])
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
