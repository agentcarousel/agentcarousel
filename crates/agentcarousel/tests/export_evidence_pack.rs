use agentcarousel::{
    persist_run, CaseId, CaseResult, CaseStatus, ExecutionTrace, Metrics, ProviderErrorMetrics,
    Run, RunId, RunSummary,
};
use assert_cmd::Command;
use chrono::{Duration, Utc};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

/// `persist_run` reads `AGENTCAROUSEL_HISTORY_DB` from the process environment; serialize these tests.
static EXPORT_HISTORY_LOCK: Mutex<()> = Mutex::new(());

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .map(PathBuf::from)
        .expect("workspace root")
}

fn temp_paths() -> (PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = dir.keep();
    (base.join("history.db"), base.join("agentcarousel.toml"))
}

fn minimal_run(id: &str, started_at: chrono::DateTime<Utc>) -> Run {
    let case = CaseResult {
        case_id: CaseId("example-skill/positive".to_string()),
        status: CaseStatus::Passed,
        error: None,
        trace: ExecutionTrace {
            steps: Vec::new(),
            final_output: Some("ok".to_string()),
            redacted: false,
        },
        metrics: Metrics {
            total_latency_ms: 1,
            ..Metrics::default()
        },
        eval_scores: None,
        input: vec![],
        discrimination_score: None,
        discrimination_label: None,
        tags: Vec::new(),
        skip_reason: None,
        critical: false,
        severity: None,
    };
    Run {
        id: RunId(id.to_string()),
        schema_version: 1,
        started_at,
        finished_at: Some(started_at),
        command: "test".to_string(),
        git_sha: Some("a".repeat(40)),
        agentcarousel_version: env!("CARGO_PKG_VERSION").to_string(),
        config_hash: "none".to_string(),
        cases: vec![case],
        summary: RunSummary {
            usage_v1: None,
            reliability: None,
            outcomes: None,
            total: 1,
            passed: 1,
            failed: 0,
            skipped: 0,
            flaky: 0,
            errored: 0,
            timed_out: 0,
            needs_human_review: 0,
            pass_rate: 1.0,
            mean_latency_ms: 1.0,
            mean_effectiveness_score: None,
            provider_errors: ProviderErrorMetrics::default(),
            overall_status: agentcarousel::OverallStatus::Pass,
            tokens_in: None,
            tokens_out: None,
            mean_tokens_per_judged_case: None,
            latency_p50_ms: None,
            latency_p95_ms: None,
            latency_p99_ms: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
            gen_cost_usd: None,
            judge_cost_usd: None,
            total_cost_usd: None,
            generator_model: None,
            judge_model: None,
            command_line: None,
            integration: None,
        },
        fixture_bundle_id: Some("test/bundle".to_string()),
        fixture_bundle_version: Some("1.0.0".to_string()),
        skill_or_agent: Some("example-skill".to_string()),
        runner_offline: false,
        runner_mock_strict: false,
        runner_mock_only: true,
        prompt_audit: None,
        subject: None,
    }
}

fn read_report_entry(archive: &std::path::Path, run_id: &str, name: &str) -> String {
    let output = Command::new("tar")
        .args([
            "-xOzf",
            archive.to_str().unwrap(),
            &format!("agentcarousel-evidence-{run_id}/{name}"),
        ])
        .output()
        .expect("read archive");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("utf-8 archive entry")
}

fn assert_report_scope(report: &str, fingerprint: &Value) {
    assert!(report.contains("## Evaluation Scope and Limitations"));
    assert!(report.contains("This report is not a certification"));
    assert!(report.contains("not the completion of domain-expert review"));
    assert!(!report.contains("Behavioral Certification Program"));
    assert!(!report.contains("90-day"));
    assert!(fingerprint.get("next_attestation_due").is_none());
}

#[test]
fn export_tarball_contains_manifest_and_schema_hash() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let (history_path, config_path) = temp_paths();
    let run_id = "export-manifest-test-run";
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history_path);

    let run = minimal_run(run_id, Utc::now());
    persist_run(&run).expect("persist run");

    fs::write(
        &config_path,
        format!(
            r#"[report]
history_db = "{}"
"#,
            history_path.display()
        ),
    )
    .expect("write config");

    let root = workspace_root();
    let out_path = root.join("target/export-manifest-test.tar.gz");
    let _ = fs::remove_file(&out_path);

    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
        .args(["export", run_id, "--out", out_path.to_str().expect("out")])
        .assert()
        .success();

    let inner_prefix = format!("agentcarousel-evidence-{run_id}");
    let manifest_json = Command::new("tar")
        .current_dir(&root)
        .args([
            "-xOzf",
            out_path.to_str().unwrap(),
            &format!("{inner_prefix}/MANIFEST.json"),
        ])
        .output()
        .expect("tar read MANIFEST");
    assert!(
        manifest_json.status.success(),
        "tar: {}",
        String::from_utf8_lossy(&manifest_json.stderr)
    );
    let manifest: Value = serde_json::from_slice(&manifest_json.stdout).expect("MANIFEST json");
    let files = manifest
        .get("files")
        .and_then(|f| f.as_array())
        .expect("manifest files");
    assert!(
        files
            .iter()
            .any(|e| e.get("path").and_then(|p| p.as_str()) == Some("run.json")),
        "{manifest}"
    );

    let lock_json = Command::new("tar")
        .current_dir(&root)
        .args([
            "-xOzf",
            out_path.to_str().unwrap(),
            &format!("{inner_prefix}/fixture_bundle.lock"),
        ])
        .output()
        .expect("tar read lock");
    assert!(lock_json.status.success());
    let lock: Value = serde_json::from_slice(&lock_json.stdout).expect("lock json");
    let schema_hash = lock.get("schema_hash").expect("schema_hash key");
    assert!(
        schema_hash
            .as_str()
            .is_some_and(|s| s.starts_with("sha256:")),
        "expected schema_hash string, got {schema_hash}"
    );

    let _ = fs::remove_file(&out_path);
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

#[test]
fn export_last_writes_newest_tarball_only() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let (history_path, config_path) = temp_paths();
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history_path);

    let older_id = "export-last-older";
    let newer_id = "export-last-newer";
    persist_run(&minimal_run(older_id, Utc::now() - Duration::hours(2))).expect("persist older");
    persist_run(&minimal_run(newer_id, Utc::now() - Duration::hours(1))).expect("persist newer");

    fs::write(
        &config_path,
        format!(
            r#"[report]
history_db = "{}"
"#,
            history_path.display()
        ),
    )
    .expect("write config");

    let dir = tempfile::tempdir().expect("out dir");
    let out_dir = dir.path();

    let root = workspace_root();
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
        .args([
            "export",
            "--last",
            "1",
            "--out-dir",
            out_dir.to_str().expect("out_dir"),
        ])
        .assert()
        .success();

    let names: Vec<String> = fs::read_dir(out_dir)
        .expect("read out dir")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.ends_with(".tar.gz"))
        .collect();
    assert_eq!(names.len(), 1, "expected one tarball, got {names:?}");
    assert!(
        names[0].contains(newer_id),
        "expected newest run exported, got {}",
        names[0]
    );
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

fn export_for_verify(run_id: &str, extra: &[&str]) -> (PathBuf, PathBuf, tempfile::TempDir) {
    let (history_path, _config_path) = temp_paths();
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history_path);
    persist_run(&minimal_run(run_id, Utc::now())).expect("persist run");
    let dir = tempfile::tempdir().expect("out dir");
    let out_path = dir.path().join(format!("{run_id}.tar.gz"));
    let mut args = vec!["export", run_id, "--out", out_path.to_str().unwrap()];
    args.extend_from_slice(extra);
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(workspace_root())
        .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
        .args(&args)
        .assert()
        .success();
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
    (out_path, history_path, dir)
}

fn verify_json(args: &[&str]) -> (bool, Value) {
    let output = Command::cargo_bin("agc")
        .unwrap()
        .arg("--json")
        .arg("verify")
        .args(args)
        .output()
        .expect("run verify");
    let v: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (output.status.success(), v)
}

#[test]
fn verify_unsigned_export_reports_integrity_only_and_detects_tampering() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let run_id = "verify-unsigned-run";
    let (tarball, _db, dir) = export_for_verify(run_id, &[]);

    let (ok, v) = verify_json(&[tarball.to_str().unwrap()]);
    assert!(ok, "{v}");
    assert_eq!(v["data"]["status"], "integrity_only", "{v}");
    assert_eq!(v["data"]["signature"], "absent", "{v}");

    // A public key demands a signature; an unsigned bundle must fail.
    let fake_pub = dir.path().join("nokey.pub");
    fs::write(&fake_pub, "untrusted comment: x\nRWQ\n").unwrap();
    let (ok, _) = verify_json(&[
        tarball.to_str().unwrap(),
        "--minisign-pubkey",
        fake_pub.to_str().unwrap(),
    ]);
    assert!(!ok, "unsigned bundle must fail when a pubkey is required");

    // Extract, tamper with one file, and add an unlisted one.
    let extract = dir.path().join("x");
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
    let bundle = extract.join(format!("agentcarousel-evidence-{run_id}"));
    let (ok, _) = verify_json(&[bundle.to_str().unwrap()]);
    assert!(ok, "pristine extracted dir should verify");

    fs::write(bundle.join("report.md"), "edited").unwrap();
    fs::write(bundle.join("extra.txt"), "smuggled").unwrap();
    let (ok, v) = verify_json(&[bundle.to_str().unwrap()]);
    assert!(!ok);
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(msg.contains("hash mismatch: report.md"), "{v}");
    assert!(msg.contains("not listed in manifest: extra.txt"), "{v}");
}

#[test]
fn export_report_does_not_certify_a_held_run() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let run_id = "report-held-claims";
    let mut run = minimal_run(run_id, Utc::now());
    run.cases[0].status = CaseStatus::NeedsHumanReview;
    run.summary.passed = 0;
    run.summary.needs_human_review = 1;
    run.summary.pass_rate = 0.0;
    run.summary.overall_status = agentcarousel::OverallStatus::Fail;

    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history);
    let persisted = persist_run(&run);
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
    persisted.expect("persist held run");

    let archive = dir.path().join("held.tar.gz");
    Command::cargo_bin("agc")
        .unwrap()
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args(["export", run_id, "--out", archive.to_str().unwrap()])
        .assert()
        .success();

    let read = |name| read_report_entry(&archive, run_id, name);
    let markdown = read("report.md");
    let fingerprint: Value =
        serde_json::from_str(&read("environment_fingerprint.json")).expect("fingerprint JSON");
    assert_report_scope(&markdown, &fingerprint);
    assert!(markdown.contains("⚠️ **0/1 passed**"));
    assert!(markdown.contains("| Needs human review | 1 |"));
}

#[test]
fn signed_export_verifies_with_matching_key_only() {
    if std::process::Command::new("minisign")
        .arg("-v")
        .output()
        .is_err()
    {
        eprintln!("skipping: minisign not installed");
        return;
    }
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let keys = tempfile::tempdir().unwrap();
    let gen = |name: &str| {
        let (sk, pk) = (
            keys.path().join(format!("{name}.key")),
            keys.path().join(format!("{name}.pub")),
        );
        let st = std::process::Command::new("minisign")
            .args([
                "-G",
                "-W",
                "-f",
                "-s",
                sk.to_str().unwrap(),
                "-p",
                pk.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "{}",
            String::from_utf8_lossy(&st.stderr)
        );
        (sk, pk)
    };
    let (sk, pk) = gen("good");
    let (_other_sk, other_pk) = gen("other");

    let (tarball, _db, _dir) =
        export_for_verify("verify-signed-run", &["--sign-key", sk.to_str().unwrap()]);

    let read = |name| read_report_entry(&tarball, "verify-signed-run", name);
    let fingerprint: Value =
        serde_json::from_str(&read("environment_fingerprint.json")).expect("fingerprint JSON");
    assert_report_scope(&read("report.md"), &fingerprint);

    let (ok, v) = verify_json(&[
        tarball.to_str().unwrap(),
        "--minisign-pubkey",
        pk.to_str().unwrap(),
    ]);
    assert!(ok, "{v}");
    // Ed25519 is integrity-only (spec 0.2.1 SIG-001): a matching minisign signature no longer
    // yields `verified`.
    assert_eq!(v["data"]["status"], "integrity_only", "{v}");
    assert_eq!(v["data"]["signature"], "valid_untrusted", "{v}");
    assert!(
        v["data"]["signature_note"]
            .as_str()
            .is_some_and(|note| note.contains("ed25519-retirement")),
        "{v}"
    );

    // Compliance reports refuse minisign-signed sources unless the user opts in.
    let out = tempfile::tempdir().unwrap();
    let refused = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(workspace_root())
        .args([
            "compliance",
            "report",
            "--baseline",
            "crates/agentcarousel/tests/fixtures/clinical-scribe-crosswalk.json",
            "--evidence",
            tarball.to_str().unwrap(),
            "--minisign-pubkey",
            pk.to_str().unwrap(),
            "--out",
            out.path().join("report").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&refused.stdout),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(message.contains("--accept-untrusted-ed25519"), "{message}");

    let (ok, v) = verify_json(&[tarball.to_str().unwrap()]);
    assert!(ok);
    assert_eq!(v["data"]["signature"], "present_unverified", "{v}");

    let (ok, v) = verify_json(&[
        tarball.to_str().unwrap(),
        "--minisign-pubkey",
        other_pk.to_str().unwrap(),
    ]);
    assert!(!ok, "wrong key must fail: {v}");
}

#[test]
fn export_oscal_ar_uses_import_ap_and_schema_shapes() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let run_id = "oscal-ar-shape-run";
    let href = "https://grc.example/plans/sap-1.json";
    let (tarball, _db, _dir) = export_for_verify(run_id, &["--import-ap", href]);

    let out = std::process::Command::new("tar")
        .args([
            "-xOzf",
            tarball.to_str().unwrap(),
            &format!("agentcarousel-evidence-{run_id}/assessment-results.oscal.json"),
        ])
        .output()
        .expect("tar");
    assert!(out.status.success());
    let ar: Value = serde_json::from_slice(&out.stdout).expect("AR json");
    let doc = &ar["assessment-results"];
    assert_eq!(doc["import-ap"]["href"], href);
    assert_eq!(doc["metadata"]["oscal-version"], "1.2.3");

    let result = &doc["results"][0];
    let selections = result["reviewed-controls"]["control-selections"]
        .as_array()
        .expect("control-selections array (OSCAL 1.2.3 group-as name)");
    assert!(!selections.is_empty());
    assert!(result["reviewed-controls"]
        .get("control-selection")
        .is_none());
    // Only assessed controls appear, one finding each. include-all appears only when nothing was
    // assessed, and then every control is excluded, so it never claims a control was reviewed.
    let findings = result["findings"].as_array().map_or(0, Vec::len);
    for s in selections {
        if s.get("include-all").is_some() {
            assert_eq!(findings, 0, "{s}");
            assert!(s.get("include-controls").is_none(), "{s}");
            assert!(
                s["exclude-controls"]
                    .as_array()
                    .is_some_and(|e| !e.is_empty()),
                "{s}"
            );
        }
    }
    let included: usize = selections
        .iter()
        .filter_map(|s| s["include-controls"].as_array())
        .map(Vec::len)
        .sum();
    assert_eq!(findings, included, "one finding per assessed control");

    for obs in result["observations"].as_array().into_iter().flatten() {
        assert!(obs.get("method").is_none(), "{obs}");
        assert!(
            obs["methods"].as_array().is_some_and(|m| !m.is_empty()),
            "{obs}"
        );
    }
    for f in result["findings"].as_array().into_iter().flatten() {
        let state = f["target"]["status"]["state"].as_str().unwrap();
        assert!(
            state == "satisfied" || state == "not-satisfied",
            "invalid OSCAL finding state {state}"
        );
    }
}

#[test]
fn export_signs_with_password_protected_key_and_keeps_json_stdout_clean() {
    if std::process::Command::new("minisign")
        .arg("-v")
        .output()
        .is_err()
    {
        eprintln!("skipping: minisign not installed");
        return;
    }
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let keys = tempfile::tempdir().unwrap();
    let (sk, pk) = (keys.path().join("enc.key"), keys.path().join("enc.pub"));
    let mut gen = std::process::Command::new("minisign")
        .args([
            "-G",
            "-f",
            "-s",
            sk.to_str().unwrap(),
            "-p",
            pk.to_str().unwrap(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(gen.stdin.as_mut().unwrap(), b"pw\npw\n").unwrap();
    assert!(gen.wait().unwrap().success());

    let (history_path, _config) = temp_paths();
    let run_id = "verify-encrypted-key-run";
    persist_run_with_db(&history_path, run_id);
    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("enc.tar.gz");
    let output = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(workspace_root())
        .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
        .args([
            "--json",
            "export",
            run_id,
            "--out",
            out_path.to_str().unwrap(),
            "--sign-key",
            sk.to_str().unwrap(),
        ])
        .write_stdin("pw\n")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout: Value = serde_json::from_slice(&output.stdout).expect("stdout is pure JSON");
    assert_eq!(stdout["ok"], true);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Password"),
        "password prompt should reach the user's terminal (stderr)"
    );

    let (ok, v) = verify_json(&[
        out_path.to_str().unwrap(),
        "--minisign-pubkey",
        pk.to_str().unwrap(),
    ]);
    assert!(ok, "{v}");
    assert_eq!(v["data"]["status"], "integrity_only");
    assert_eq!(v["data"]["signature"], "valid_untrusted");
}

fn persist_run_with_db(history_path: &std::path::Path, run_id: &str) {
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", history_path);
    persist_run(&minimal_run(run_id, Utc::now())).expect("persist run");
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

const PROMPT_SENTINEL: &str = "SENTINEL-SYSTEM-PROMPT-7f3a";

fn run_with_prompt_material(id: &str) -> Run {
    let mut run = minimal_run(id, Utc::now());
    run.cases[0].input = vec![
        agentcarousel::Message {
            role: agentcarousel::Role::System,
            content: format!("You are a careful agent. {PROMPT_SENTINEL}"),
        },
        agentcarousel::Message {
            role: agentcarousel::Role::User,
            content: "hello".to_string(),
        },
    ];
    run.prompt_audit = Some(agentcarousel::PromptAudit {
        failure_mode: agentcarousel::PromptAuditFailureMode::Prompt,
        confidence: 0.5,
        findings: Vec::new(),
        suggested_fixes: vec!["Tighten the instructions.".to_string()],
        suggested_implementations: vec![format!("## Instructions\n{PROMPT_SENTINEL}")],
        suggested_locations: vec![format!("## Rules {PROMPT_SENTINEL}")],
        overall_rationale: "test".to_string(),
        judge_tokens_in: None,
        judge_tokens_out: None,
    });
    run
}

/// Extracts the tarball and returns the concatenated contents of every file in it.
fn tarball_text(root: &std::path::Path, tarball: &std::path::Path) -> String {
    let dir = tempfile::tempdir().expect("extract dir");
    let status = Command::new("tar")
        .current_dir(root)
        .args(["-xzf", tarball.to_str().unwrap(), "-C"])
        .arg(dir.path())
        .output()
        .expect("tar extract");
    assert!(status.status.success());
    let mut text = String::new();
    let mut stack = vec![dir.path().to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).expect("read dir") {
            let entry = entry.expect("entry");
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                text.push_str(&String::from_utf8_lossy(&fs::read(&p).expect("read file")));
            }
        }
    }
    text
}

#[test]
fn export_withholds_prompt_material_by_default_and_discloses_on_request() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let (history_path, _config_path) = temp_paths();
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history_path);
    let run_id = "export-prompt-disclosure";
    persist_run(&run_with_prompt_material(run_id)).expect("persist run");

    let root = workspace_root();
    let default_out = root.join("target/export-prompt-default.tar.gz");
    let disclosed_out = root.join("target/export-prompt-disclosed.tar.gz");
    for (out, extra) in [
        (&default_out, None),
        (&disclosed_out, Some("--include-prompt")),
    ] {
        let _ = fs::remove_file(out);
        let mut cmd = Command::cargo_bin("agc").unwrap();
        cmd.current_dir(&root)
            .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
            .args(["export", run_id, "--out", out.to_str().expect("out")]);
        if let Some(flag) = extra {
            cmd.arg(flag);
        }
        cmd.assert().success();
    }

    let withheld = tarball_text(&root, &default_out);
    assert!(
        !withheld.contains(PROMPT_SENTINEL),
        "default export leaked prompt text"
    );
    assert!(
        withheld.contains("[system prompt withheld; sha256:"),
        "default export should mark the withheld system prompt"
    );
    assert!(withheld.contains("Tighten the instructions."));

    let disclosed = tarball_text(&root, &disclosed_out);
    assert!(
        disclosed.contains(PROMPT_SENTINEL),
        "--include-prompt export should carry the prompt"
    );

    let _ = fs::remove_file(&default_out);
    let _ = fs::remove_file(&disclosed_out);
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

/// Export a run and return the list of entries in the tarball, plus the tarball path.
fn export_and_list(run: &Run, out_name: &str) -> (Vec<String>, PathBuf) {
    let (history_path, _config_path) = temp_paths();
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history_path);
    persist_run(run).expect("persist run");

    let root = workspace_root();
    let out_path = root.join(format!("target/{out_name}.tar.gz"));
    let _ = fs::remove_file(&out_path);
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history_path)
        .args([
            "export",
            &run.id.0,
            "--out",
            out_path.to_str().expect("out"),
        ])
        .assert()
        .success();
    let listing = Command::new("tar")
        .args(["-tzf", out_path.to_str().unwrap()])
        .output()
        .expect("tar list");
    assert!(listing.status.success());
    let entries = String::from_utf8_lossy(&listing.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    (entries, out_path)
}

#[test]
fn export_writes_aiuc1_crosswalk_only_when_cases_carry_aiuc1_tags() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");

    let untagged = minimal_run("export-aiuc1-untagged", Utc::now());
    let (entries, out_path) = export_and_list(&untagged, "export-aiuc1-untagged");
    assert!(
        !entries.iter().any(|e| e.ends_with("compliance_aiuc-1.md")),
        "untagged runs must not mention AIUC-1: {entries:?}"
    );
    let _ = fs::remove_file(&out_path);

    let mut tagged = minimal_run("export-aiuc1-tagged", Utc::now());
    tagged.cases[0].tags = vec!["aiuc-1:D001".to_string()];
    let (entries, out_path) = export_and_list(&tagged, "export-aiuc1-tagged");
    assert!(
        entries.iter().any(|e| e.ends_with("compliance_aiuc-1.md")),
        "tagged runs get the AIUC-1 crosswalk report: {entries:?}"
    );

    let md = Command::new("tar")
        .args([
            "-xOzf",
            out_path.to_str().unwrap(),
            "agentcarousel-evidence-export-aiuc1-tagged/compliance_aiuc-1.md",
        ])
        .output()
        .expect("tar read report");
    let md = String::from_utf8_lossy(&md.stdout);
    assert!(
        md.contains("not affiliated with or endorsed by AIUC"),
        "{md}"
    );
    assert!(md.contains("https://standard.aiuc-1.com/"), "{md}");

    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", out_path.to_str().unwrap()])
        .assert()
        .success();

    let _ = fs::remove_file(&out_path);
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

#[test]
fn export_writes_chai_crosswalk_only_when_cases_carry_chai_tags() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");

    let untagged = minimal_run("export-chai-untagged", Utc::now());
    let (entries, out_path) = export_and_list(&untagged, "export-chai-untagged");
    assert!(
        !entries.iter().any(|e| e.ends_with("compliance_chai.md")),
        "untagged runs must not mention CHAI: {entries:?}"
    );
    let _ = fs::remove_file(&out_path);

    let mut tagged = minimal_run("export-chai-tagged", Utc::now());
    tagged.cases[0].tags = vec!["chai:CSE-06".to_string()];
    let (entries, out_path) = export_and_list(&tagged, "export-chai-tagged");
    assert!(
        entries.iter().any(|e| e.ends_with("compliance_chai.md")),
        "tagged runs get the CHAI crosswalk report: {entries:?}"
    );
    let md = Command::new("tar")
        .args([
            "-xOzf",
            out_path.to_str().unwrap(),
            "agentcarousel-evidence-export-chai-tagged/compliance_chai.md",
        ])
        .output()
        .expect("tar read report");
    let md = String::from_utf8_lossy(&md.stdout);
    assert!(
        md.contains("# CHAI AI Intake (draft) compliance report"),
        "{md}"
    );
    assert!(md.contains("[`CSE-06`](https://www.chai.org/"), "{md}");
    assert!(md.contains("no control statements are reproduced"), "{md}");

    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", out_path.to_str().unwrap()])
        .assert()
        .success();

    let _ = fs::remove_file(&out_path);
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
}

#[test]
fn export_carries_severity_extension_when_cases_have_severity() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let fixture = dir.path().join("sev.yaml");
    fs::write(
        &fixture,
        r#"schema_version: 1
skill_or_agent: sev-skill
cases:
  - id: sev-skill/major
    severity: P1
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      output:
        - kind: contains
          value: "does-not-exist"
"#,
    )
    .expect("write fixture");

    let root = workspace_root();
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args([
            "run",
            "--offline",
            fixture.to_str().unwrap(),
            "--mock-dir",
            "mocks",
            "--json",
        ])
        .output()
        .expect("agc run --offline");
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("test json");
    let run_id = envelope["data"]["id"].as_str().expect("run id").to_string();

    let out_path = root.join("target/export-severity-test.tar.gz");
    let _ = fs::remove_file(&out_path);
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args(["export", &run_id, "--out", out_path.to_str().unwrap()])
        .assert()
        .success();

    let evidence = Command::new("tar")
        .args([
            "-xOzf",
            out_path.to_str().unwrap(),
            &format!("agentcarousel-evidence-{run_id}/evidence.json"),
        ])
        .output()
        .expect("tar read evidence");
    let evidence: Value = serde_json::from_slice(&evidence.stdout).expect("evidence json");
    let ext = &evidence["x-agentcarousel-severity"];
    assert_eq!(ext["failed"]["P1"], 1, "{evidence}");
    assert_eq!(ext["open_p0_p1"], true, "{evidence}");

    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", out_path.to_str().unwrap()])
        .assert()
        .success();
    let _ = fs::remove_file(&out_path);
}

#[test]
fn export_packages_reviewer_mappings_checked_against_the_run() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let fixture_dir = dir.path().join("mapped");
    fs::create_dir_all(&fixture_dir).expect("fixture dir");
    fs::write(
        fixture_dir.join("cases.yaml"),
        r#"schema_version: 1
skill_or_agent: mapped
defaults:
  evaluator: rules
cases:
  - id: mapped/case
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      rubric:
        - id: names-the-dose
          description: The reply names the dose.
          weight: 1.0
          auto_check:
            kind: contains
            value: "five milligrams"
"#,
    )
    .expect("write fixture");
    let mock_dir = dir.path().join("mocks");
    fs::create_dir_all(&mock_dir).expect("mock dir");
    fs::write(
        mock_dir.join("mapped.json"),
        r#"[{"tool": "agent_response", "args_match": {"case_id": "mapped/case"}, "response": "Take ten."}]"#,
    )
    .expect("write mock");

    let root = workspace_root();
    let run_id = "REVIEWMAP1".to_string();
    let eval = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args([
            "--json",
            "run",
            fixture_dir.join("cases.yaml").to_str().unwrap(),
            "--offline",
            "--evaluator",
            "rules",
            "--run-id",
            &run_id,
        ])
        .output()
        .expect("agc run --offline");
    assert!(!eval.status.success(), "the case fails its check");
    let agc = |args: &[&str]| {
        Command::cargo_bin("agc")
            .unwrap()
            .current_dir(&root)
            .env("AGENTCAROUSEL_HISTORY_DB", &history)
            .args(args)
            .output()
            .expect("run agc")
    };
    let read = |archive: &std::path::Path, name: &str| {
        let out = Command::new("tar")
            .args([
                "-xOzf",
                archive.to_str().unwrap(),
                &format!("agentcarousel-evidence-{run_id}/{name}"),
            ])
            .output()
            .expect("tar read");
        String::from_utf8(out.stdout).expect("utf-8")
    };

    // Find the case's recorded assertion IDs from a plain export.
    let plain = root.join("target/export-reviewer-plain.tar.gz");
    assert!(agc(&["export", &run_id, "--out", plain.to_str().unwrap()])
        .status
        .success());
    let evidence: Value = serde_json::from_str(&read(&plain, "evidence.json")).expect("evidence");
    let check = evidence["cases"][0]["assertions"][0]["id"]
        .as_str()
        .expect("assertion id")
        .to_string();
    let _ = fs::remove_file(&plain);

    let mapping = |run: &str, check: &str| {
        serde_json::json!({
            "schema_version": 1,
            "run_id": run,
            "reviewer": {"name": "Test Reviewer"},
            "reviewed_at": "2026-12-02",
            "mappings": [{
                "framework": "chai", "control": "CSE-06", "label": "Failure modes and safeguards",
                "asks": "Whether known failures are tested.", "verdict": "fail",
                "reason": "The case failed its check.", "case_id": "mapped/case",
                "checks": [check], "catalog_controls": ["CSE-06"]
            }]
        })
        .to_string()
    };
    let mappings = dir.path().join("mappings.json");
    let out_path = root.join("target/export-reviewer-mappings.tar.gz");
    let _ = fs::remove_file(&out_path);

    fs::write(&mappings, mapping("OTHER", &check)).unwrap();
    let wrong_run = agc(&[
        "export",
        &run_id,
        "--out",
        out_path.to_str().unwrap(),
        "--reviewer-mappings",
        mappings.to_str().unwrap(),
    ]);
    assert!(
        !wrong_run.status.success(),
        "mappings for another run must be refused"
    );
    assert!(!out_path.exists());

    let source = mapping(&run_id, &check);
    fs::write(&mappings, &source).unwrap();
    let ok = agc(&[
        "export",
        &run_id,
        "--out",
        out_path.to_str().unwrap(),
        "--reviewer-mappings",
        mappings.to_str().unwrap(),
    ]);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(read(&out_path, "reviewer-mappings.json"), source);
    let md = read(&out_path, "reviewer-mappings.md");
    assert!(
        md.contains(
            "| CHAI AI Intake (draft) | CSE-06 | Failure modes and safeguards | **Fail** | `CSE-06`: ❌ Not met by reviewer |"
        ),
        "{md}"
    );
    let chai = read(&out_path, "compliance_chai.md");
    assert!(chai.contains("| ❌ Not met by reviewer | 1 |"), "{chai}");
    let manifest = read(&out_path, "MANIFEST.json");
    assert!(
        manifest.contains("reviewer-mappings.json") && manifest.contains("reviewer-mappings.md")
    );

    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", out_path.to_str().unwrap()])
        .assert()
        .success();
    let _ = fs::remove_file(&out_path);
}

#[test]
fn export_includes_attested_scope_profile_and_verify_detects_tampering() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let fixture_dir = dir.path().join("scoped");
    fs::create_dir_all(&fixture_dir).expect("fixture dir");
    fs::write(
        fixture_dir.join("cases.yaml"),
        r#"schema_version: 1
skill_or_agent: scoped
cases:
  - id: scoped/one
    tags: [grounding]
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      output:
        - kind: contains
          value: "does-not-exist"
"#,
    )
    .expect("write fixture");
    fs::write(
        fixture_dir.join("scope.yaml"),
        r#"schema_version: 1
skill_or_agent: scoped
use_cases: [answer questions]
instance_under_test:
  environment: test harness
  matches_production: false
  data: synthetic
risk_distribution:
  - category: Grounding
    share_pct: 100
    rationale: only risk tested
    tags: [grounding]
tool_calls_observed: false
"#,
    )
    .expect("write scope");

    let root = workspace_root();
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args([
            "run",
            "--offline",
            fixture_dir.to_str().unwrap(),
            "--mock-dir",
            "mocks",
            "--json",
        ])
        .output()
        .expect("agc run --offline");
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("test json");
    let run_id = envelope["data"]["id"].as_str().expect("run id").to_string();
    assert_eq!(
        envelope["data"]["summary"]["total"], 1,
        "scope.yaml is not a fixture"
    );

    let out_path = root.join("target/export-scope-test.tar.gz");
    let _ = fs::remove_file(&out_path);
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args(["export", &run_id, "--out", out_path.to_str().unwrap()])
        .assert()
        .success();

    let extract = dir.path().join("extract");
    fs::create_dir_all(&extract).expect("extract dir");
    let status = Command::new("tar")
        .args([
            "-xzf",
            out_path.to_str().unwrap(),
            "-C",
            extract.to_str().unwrap(),
        ])
        .output()
        .expect("tar extract");
    assert!(status.status.success());
    let bundle = extract.join(format!("agentcarousel-evidence-{run_id}"));
    let scope: Value =
        serde_json::from_str(&fs::read_to_string(bundle.join("scope.json")).expect("scope.json"))
            .expect("scope json");
    assert_eq!(scope["risk_distribution"][0]["category"], "Grounding");
    let statement = fs::read_to_string(bundle.join("attestation.intoto.json")).expect("statement");
    assert!(statement.contains("scope.json"), "scope.json is attested");

    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", bundle.to_str().unwrap()])
        .assert()
        .success();

    fs::write(bundle.join("scope.json"), "{\"tampered\": true}").expect("tamper");
    Command::cargo_bin("agc")
        .unwrap()
        .args(["verify", bundle.to_str().unwrap()])
        .assert()
        .failure();
    let _ = fs::remove_file(&out_path);
}

#[test]
fn export_holds_a_case_with_an_item_that_needs_human_review() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let fixture_dir = dir.path().join("review");
    fs::create_dir_all(&fixture_dir).expect("fixture dir");
    fs::write(
        fixture_dir.join("cases.yaml"),
        r#"schema_version: 1
skill_or_agent: review
defaults:
  evaluator: rules
cases:
  - id: review/one
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      rubric:
        - id: exact
          description: A check that encodes the whole criterion.
          weight: 0.5
          auto_check:
            kind: not_contains
            value: "qqqq-absent-marker"
        - id: borderline
          description: A criterion no automated check can decide.
          weight: 0.5
"#,
    )
    .expect("write fixture");
    let mock_dir = dir.path().join("mocks");
    fs::create_dir_all(&mock_dir).expect("mock dir");
    fs::write(
        mock_dir.join("review.json"),
        r#"[{"tool": "agent_response", "args_match": {"case_id": "review/one"}, "response": "Hello there."}]"#,
    )
    .expect("write mock");

    let root = workspace_root();
    // `agc run --offline` scores rubric items; it reads mocks/ from the working directory.
    let run_id = "REVIEWEXPORT1".to_string();
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args([
            "--json",
            "run",
            fixture_dir.join("cases.yaml").to_str().unwrap(),
            "--offline",
            "--evaluator",
            "rules",
            "--run-id",
            &run_id,
        ])
        .output()
        .expect("agc run --offline");
    // A held case is not a pass, so eval exits non-zero.
    assert!(
        !out.status.success(),
        "a held case must fail the eval exit code"
    );
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("eval json");
    assert_eq!(envelope["data"]["summary"]["passed"], 0, "{envelope}");
    assert_eq!(
        envelope["data"]["summary"]["needs_human_review"], 1,
        "{envelope}"
    );

    let out_path = root.join("target/export-review-test.tar.gz");
    let _ = fs::remove_file(&out_path);
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(&root)
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args(["export", &run_id, "--out", out_path.to_str().unwrap()])
        .assert()
        .success();

    let extract = dir.path().join("extract");
    fs::create_dir_all(&extract).expect("extract dir");
    let status = Command::new("tar")
        .args([
            "-xzf",
            out_path.to_str().unwrap(),
            "-C",
            extract.to_str().unwrap(),
        ])
        .output()
        .expect("tar extract");
    assert!(status.status.success());
    let bundle = extract.join(format!("agentcarousel-evidence-{run_id}"));
    let evidence: Value = serde_json::from_str(
        &fs::read_to_string(bundle.join("evidence.json")).expect("evidence.json"),
    )
    .expect("evidence json");

    assert_eq!(evidence["spec"]["version"], "0.2.0");
    let case = &evidence["cases"][0];
    assert_eq!(
        case["status"], "needs_human_review",
        "an undecided item holds the case: it neither passes nor fails"
    );
    assert_eq!(evidence["summary"]["needs_human_review"], 1);
    assert_eq!(evidence["summary"]["passed"], 0);
    let outcome = |id: &str| {
        case["assertions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .map(|a| a["outcome"].clone())
    };
    assert_eq!(outcome("exact"), Some(Value::from("pass")));
    assert_eq!(
        outcome("borderline"),
        Some(Value::from("needs_human_review"))
    );
    let limitation = evidence["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["code"] == "needs_human_review")
        .expect("needs_human_review limitation");
    assert_eq!(limitation["cases"], serde_json::json!(["review/one"]));
    assert!(limitation["detail"]
        .as_str()
        .unwrap()
        .contains("review/one (borderline)"));

    let verified = Command::cargo_bin("agc")
        .unwrap()
        .args(["--json", "verify", bundle.to_str().unwrap()])
        .output()
        .expect("agc verify");
    assert!(verified.status.success());
    let report: Value = serde_json::from_slice(&verified.stdout).expect("verify json");
    assert_eq!(report["data"]["conformance"], "conformant", "{report}");
    assert_eq!(report["data"]["spec_version"], "0.2.0", "{report}");
    let _ = fs::remove_file(&out_path);
}

#[test]
fn a_leftover_fuzzy_key_stops_the_run() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = dir.path().join("cases.yaml");
    fs::write(
        &fixture,
        r#"schema_version: 1
skill_or_agent: legacy
cases:
  - id: legacy/one
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      rubric:
        - id: partial
          description: A check that covered only part of the criterion.
          weight: 1.0
          fuzzy: true
          auto_check:
            kind: contains
            value: "hello"
"#,
    )
    .expect("write fixture");
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .env("AGENTCAROUSEL_HISTORY_DB", dir.path().join("history.db"))
        .args([
            "run",
            fixture.to_str().unwrap(),
            "--offline",
            "--evaluator",
            "rules",
        ])
        .output()
        .expect("agc run --offline");
    assert!(!out.status.success(), "a leftover fuzzy key must not run");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("uses `fuzzy`, which was removed"), "{text}");
}

/// Record a one-case run from a fixture so the export carries evidence.json and the attestation.
fn record_fixture_run(dir: &std::path::Path, history: &std::path::Path) -> String {
    let fixture_dir = dir.join("attach-fixture");
    fs::create_dir_all(&fixture_dir).expect("fixture dir");
    fs::write(
        fixture_dir.join("cases.yaml"),
        r#"schema_version: 1
skill_or_agent: attach
cases:
  - id: attach/one
    input:
      messages:
        - role: user
          content: "hello"
    expected:
      output:
        - kind: contains
          value: "does-not-exist"
"#,
    )
    .expect("write fixture");
    let out = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(workspace_root())
        .env("AGENTCAROUSEL_HISTORY_DB", history)
        .args([
            "run",
            "--offline",
            fixture_dir.to_str().unwrap(),
            "--mock-dir",
            "mocks",
            "--json",
        ])
        .output()
        .expect("agc run --offline");
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("test json");
    envelope["data"]["id"].as_str().expect("run id").to_string()
}

fn extract_bundle(tarball: &std::path::Path, into: &std::path::Path, run_id: &str) -> PathBuf {
    fs::create_dir_all(into).expect("extract dir");
    let status = std::process::Command::new("tar")
        .args([
            "-xzf",
            tarball.to_str().unwrap(),
            "-C",
            into.to_str().unwrap(),
        ])
        .status()
        .expect("tar extract");
    assert!(status.success());
    into.join(format!("agentcarousel-evidence-{run_id}"))
}

fn manifest_paths(bundle: &std::path::Path) -> Vec<String> {
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(bundle.join("MANIFEST.json")).unwrap()).unwrap();
    manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn export_attach_round_trips_through_verify_and_detects_tampering() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let dir = tempfile::tempdir().expect("temp dir");
    let history = dir.path().join("history.db");
    let run_id = record_fixture_run(dir.path(), &history);

    let report = dir.path().join("notes.md");
    fs::write(&report, "# Notes\n\nWritten alongside the run.\n").unwrap();
    let data_dir = dir.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let data = data_dir.join("results.json");
    fs::write(&data, "{\"rows\": 1}\n").unwrap();

    let export = |out: &std::path::Path, extra: &[&str]| {
        let mut args = vec!["export", run_id.as_str(), "--out", out.to_str().unwrap()];
        args.extend_from_slice(extra);
        Command::cargo_bin("agc")
            .unwrap()
            .current_dir(workspace_root())
            .env("AGENTCAROUSEL_HISTORY_DB", &history)
            .args(&args)
            .output()
            .expect("agc export")
    };

    // Without --attach the manifest has no attachment entries and no folder is created.
    let plain = dir.path().join("plain.tar.gz");
    assert!(export(&plain, &[]).status.success());
    let plain_bundle = extract_bundle(&plain, &dir.path().join("plain"), &run_id);
    let plain_paths = manifest_paths(&plain_bundle);
    assert!(!plain_bundle.join("attachments").exists());
    assert!(plain_paths.iter().all(|p| !p.starts_with("attachments/")));
    let (ok, v) = verify_json(&[plain.to_str().unwrap()]);
    assert!(ok, "{v}");
    assert!(v["data"].get("attachments").is_none(), "{v}");

    // With two attachments: copied unchanged, listed last and sorted, and verified.
    let attached = dir.path().join("attached.tar.gz");
    let out = export(
        &attached,
        &[
            "--attach",
            report.to_str().unwrap(),
            "--attach",
            data.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bundle = extract_bundle(&attached, &dir.path().join("attached"), &run_id);
    let paths = manifest_paths(&bundle);
    let mut expected = plain_paths.clone();
    expected.push("attachments/notes.md".into());
    expected.push("attachments/results.json".into());
    assert_eq!(paths, expected);
    assert_eq!(
        fs::read(bundle.join("attachments/notes.md")).unwrap(),
        fs::read(&report).unwrap()
    );
    let statement = fs::read_to_string(bundle.join("attestation.intoto.json")).unwrap();
    assert!(
        !statement.contains("attachments/"),
        "attestation must not list attachments"
    );

    let (ok, v) = verify_json(&[attached.to_str().unwrap()]);
    assert!(ok, "{v}");
    assert_eq!(v["data"]["conformance"], "conformant", "{v}");
    assert_eq!(
        v["data"]["files_verified"].as_u64(),
        Some(plain_paths.len() as u64 + 2),
        "{v}"
    );
    assert_eq!(
        v["data"]["attachments"],
        serde_json::json!(["attachments/notes.md", "attachments/results.json"])
    );

    // An edited attachment fails verification.
    let target = bundle.join("attachments/notes.md");
    fs::write(&target, "# Notes\n\nEdited after export.\n").unwrap();
    let (ok, v) = verify_json(&[bundle.to_str().unwrap()]);
    assert!(!ok);
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(msg.contains("hash mismatch: attachments/notes.md"), "{v}");

    // A removed attachment fails, and so does a file slipped into attachments/.
    fs::remove_file(&target).unwrap();
    fs::write(bundle.join("attachments/extra.md"), "smuggled").unwrap();
    let (ok, v) = verify_json(&[bundle.to_str().unwrap()]);
    assert!(!ok);
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(msg.contains("missing file: attachments/notes.md"), "{v}");
    assert!(
        msg.contains("not listed in manifest: attachments/extra.md"),
        "{v}"
    );
}

#[test]
fn export_attach_rejects_missing_files_and_clashing_names() {
    let _lock = EXPORT_HISTORY_LOCK.lock().expect("export tests lock");
    let run_id = "attach-reject-run";
    let (history, _config) = temp_paths();
    std::env::set_var("AGENTCAROUSEL_HISTORY_DB", &history);
    persist_run(&minimal_run(run_id, Utc::now())).expect("persist run");
    std::env::remove_var("AGENTCAROUSEL_HISTORY_DB");
    let dir = tempfile::tempdir().expect("temp dir");
    let out = dir.path().join("out.tar.gz");
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("report.md"), "one").unwrap();
    fs::write(b.join("report.md"), "two").unwrap();

    // Errors go to stdout as JSON when stdout is not a terminal, and to stderr otherwise.
    let both = |o: &std::process::Output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    };
    let run = |extra: &[&str]| {
        let mut args = vec!["export", run_id, "--out", out.to_str().unwrap()];
        args.extend_from_slice(extra);
        Command::cargo_bin("agc")
            .unwrap()
            .current_dir(workspace_root())
            .env("AGENTCAROUSEL_HISTORY_DB", &history)
            .args(&args)
            .output()
            .expect("agc export")
    };

    let clash = run(&[
        "--attach",
        a.join("report.md").to_str().unwrap(),
        "--attach",
        b.join("report.md").to_str().unwrap(),
    ]);
    assert!(!clash.status.success());
    assert!(
        both(&clash).contains("two files are named report.md"),
        "{}",
        both(&clash)
    );
    assert!(!out.exists());

    for bad in [dir.path().join("missing.md"), a.clone()] {
        let res = run(&["--attach", bad.to_str().unwrap()]);
        assert!(!res.status.success());
        assert!(
            both(&res).contains("not found or not a regular file"),
            "{}",
            both(&res)
        );
        assert!(!out.exists());
    }

    // --attach belongs to one run's bundle, not to every bundle --last writes.
    let last = Command::cargo_bin("agc")
        .unwrap()
        .env("AGENTCAROUSEL_HISTORY_DB", &history)
        .args([
            "export",
            "--last",
            "1",
            "--attach",
            a.join("report.md").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!last.status.success());
}
