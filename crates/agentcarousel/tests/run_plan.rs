//! Every endpoint here belongs to a deterministic in-process test double.
#[path = "support/grant.rs"]
mod grant;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn invoke(root: &Path, args: &[&str], exit: i32, trust: Option<&str>) -> Value {
    let v = call(root, args, exit, trust);
    if args[0] == "carousel" && (args.contains(&"--preview") || exit == 6) {
        let mut alias = args.to_vec();
        alias[0] = "run";
        assert_eq!(v, call(root, &alias, exit, trust));
    }
    v
}
fn call(root: &Path, args: &[&str], exit: i32, trust: Option<&str>) -> Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agc"));
    c.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .env(
            "AGENTCAROUSEL_CALL_GRANT",
            grant::synthetic(&root.join("history.db")),
        )
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"));
    if let Some(t) = trust {
        c.env("AGC_TRUSTED_TARGET_SHA256", t);
    }
    let out = c.arg("--json").args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} {out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
fn suite() -> String {
    let test = |id: &str, tag: &str| json!({"id":id,"tags":[tag],"input":{"messages":[{"role":"user","content":"Greet."}]},"expected":{"output":[{"kind":"equals","value":"Hello!"}]}});
    json!({"schema_version":1,"skill_or_agent":"demo","cases":[test("demo/greeting","smoke"),test("demo/greeting-long","slow")]}).to_string()
}
#[test]
fn explicit_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("cases.yaml"), suite()).unwrap();
    let args = [
        "carousel",
        "--model",
        "ollama/example:small",
        "--suite",
        "cases.yaml",
        "--preview",
    ];
    let file = invoke(root, &args, 0, None);
    assert_eq!(file["plan"]["planned"], 10);
    assert_eq!(file["started"], 0);
    assert!(!file.to_string().contains("Hello!"));
    fs::create_dir_all(root.join(".agc/fixtures")).unwrap();
    fs::write(
        root.join(".agc/project.toml"),
        "version = 1\ninstructions = \"SKILL.md\"",
    )
    .unwrap();
    fs::write(root.join("SKILL.md"), "Greet.").unwrap();
    fs::write(root.join(".agc/fixtures/cases.yaml"), suite()).unwrap();
    let project = invoke(
        root,
        &["carousel", "--model", "ollama/example:small", "--preview"],
        0,
        None,
    );
    assert_eq!(file["plan"]["tests"], project["plan"]["tests"]);
    assert_ne!(file["sha256"], project["sha256"]);
    fs::create_dir_all(root.join(".agc/runtime")).unwrap();
    fs::write(root.join(".agc/runtime/config.json"), "{}").unwrap();
    let conflict = invoke(root, &["carousel", "--preview"], 2, None);
    assert!(conflict.to_string().contains("choose"));
    let explicit = invoke(root, &args, 0, None);
    assert_eq!(explicit["plan"]["source"]["target"], "skill");
    assert!(!root.join("history.db").exists());
}

#[test]
fn approved_skill() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join(".agc/fixtures")).unwrap();
    fs::write(
        root.join(".agc/project.toml"),
        "version = 1\ninstructions = \"SKILL.md\"",
    )
    .unwrap();
    fs::write(root.join("SKILL.md"), "Greet.").unwrap();
    fs::write(root.join(".agc/fixtures/cases.yaml"), suite()).unwrap();
    let mut server = mockito::Server::new();
    let request = server
        .mock("POST", "/api/chat")
        .with_body(r#"{"message":{"content":"Hello!"},"done":true,"prompt_eval_count":0,"total_duration":1234,"load_duration":34,"eval_duration":456,"prompt_eval_duration":744}"#)
        .expect(6)
        .create();
    let url = server.url();
    let args = [
        "carousel",
        "--ci",
        "--target",
        "skill",
        "--model",
        "ollama/example:small",
        "--endpoint",
        &url,
        "--filter",
        "greeting",
        "--tag",
        "smoke",
        "--repeat",
        "3",
    ];
    let preview = invoke(root, &[&args[..], &["--preview"]].concat(), 0, None);
    assert_eq!(preview["plan"]["tests"], json!(["demo/greeting"]));
    assert_eq!(preview["plan"]["planned"], 3);
    let token = preview["sha256"].as_str().unwrap();
    let run = [&args[..], &["--approve-plan", token]].concat();
    assert_eq!(invoke(root, &args, 6, None)["started"], 0);
    fs::write(root.join("SKILL.md"), "Changed.").unwrap();
    assert_eq!(invoke(root, &run, 6, None)["started"], 0);
    fs::write(root.join("SKILL.md"), "Greet.").unwrap();
    for (arg, value) in [
        ("--filter", "unknown"),
        ("--repeat", "0"),
        ("--repeat", "4097"),
        ("--tools", "real"),
    ] {
        invoke(
            root,
            &[&args[..8], &[arg, value, "--preview"]].concat(),
            if value == "0" { 2 } else { 4 },
            None,
        );
    }
    assert!(!root.join("history.db").exists());
    let result = invoke(root, &run, 0, None);
    let mut alias = run.clone();
    alias[0] = "run";
    let again = invoke(root, &alias, 0, None);
    assert_ne!(result["run_id"], again["run_id"]);
    assert_ne!(result["archive"], again["archive"]);
    let verify = |v: &Value| {
        let mut check = v["verification"].clone();
        assert_eq!(check["evidence"], v["archive"]);
        assert_eq!(check["run_id"], v["run_id"]);
        assert_eq!(check["reliability"], v["summary"]["reliability"]);
        check.as_object_mut().unwrap().remove("run_id");
        check.as_object_mut().unwrap().remove("evidence");
        check
    };
    assert_eq!(verify(&result), verify(&again));
    for key in ["mode", "cases", "planned", "started", "diagnostics", "ok"] {
        assert_eq!(result[key], again[key], "{key}");
    }
    assert_eq!(result["started"], 3);
    assert_eq!(result["baseline_created"], false);
    #[cfg(unix)]
    let db = rusqlite::Connection::open(root.join("history.db")).unwrap();
    #[cfg(unix)]
    for report in [&result, &again] {
        let id = report["run_id"].as_str().unwrap();
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM inference_calls_v1 c
          JOIN inference_trials_v1 t USING(run_id,position,repetition,mode)
          JOIN history_origins_v1 h ON h.id=c.run_id
          WHERE c.run_id=?1 AND h.workload='synthetic' AND h.operational_eligible=0
          AND c.stage='generator' AND c.source='mock' AND c.workload='synthetic'
          AND c.requested_model='model-1234567890abcdef' AND c.model_digest IS NULL
          AND c.elapsed_ns>=0 AND input_tokens=0 AND output_tokens IS NULL
          AND total_ns=1234 AND load_ns=34 AND prompt_ns=744 AND decode_ns=456
          AND c.attempt=1 AND c.outcome='response'",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 3);
    }
    request.assert();
}

#[test]
fn trusted_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut server = mockito::Server::new();
    let request = server
        .mock("POST", "/agent")
        .with_header("content-type", "application/json")
        .with_body(r#"[{"type":"final","output":"Hello!"}]"#)
        .expect(10)
        .create();
    invoke(
        root,
        &["init", "--framework", "http", "--starter", "--yes"],
        0,
        None,
    );
    let file = root.join(".agc/project.toml");
    let manifest = fs::read_to_string(&file)
        .unwrap()
        .replace("http://127.0.0.1:41793", &server.url());
    fs::write(file, manifest).unwrap();
    fs::write(root.join(".agc/fixtures/calendar.yaml"), suite()).unwrap();
    let trust = invoke(root, &["trust", "--target", "local", "--show"], 0, None);
    let args = [
        "carousel",
        "--target",
        "local",
        "--tag",
        "smoke",
        "--tools",
        "simulated",
    ];
    let preview = invoke(root, &[&args[..], &["--preview"]].concat(), 0, None);
    let run = [
        &args[..],
        &["--approve-plan", preview["sha256"].as_str().unwrap()],
    ]
    .concat();
    assert_eq!(invoke(root, &run, 6, None)["started"], 0);
    let result = invoke(root, &run, 0, trust["integration_sha256"].as_str());
    let mut alias = run.clone();
    alias[0] = "run";
    let again = invoke(root, &alias, 0, trust["integration_sha256"].as_str());
    assert_ne!(result["run_id"], again["run_id"]);
    assert_eq!(result["cases"], again["cases"]);
    assert_eq!(result["started"], 5);
    assert_eq!(result["rotations"], 5);
    assert!(result["run_id"].is_string());
    request.assert();
}

#[test]
fn fixture_stops_early() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("cases.yaml"), suite()).unwrap();
    let mut server = mockito::Server::new();
    let request = server
        .mock("POST", "/api/chat")
        .with_body(r#"{"message":{"content":"Wrong"},"done":true}"#)
        .expect(1)
        .create();
    let url = server.url();
    let args = [
        "carousel",
        "--suite",
        "cases.yaml",
        "--model",
        "ollama/example:small",
        "--endpoint",
        &url,
        "--fail-fast",
    ];
    let preview = invoke(root, &[&args[..], &["--preview"]].concat(), 0, None);
    let result = invoke(
        root,
        &[
            &args[..],
            &["--approve-plan", preview["sha256"].as_str().unwrap()],
        ]
        .concat(),
        1,
        None,
    );
    assert_eq!(result["status"], "fail_fast");
    assert_eq!(result["started"], 1);
    assert_eq!(result["planned"], 10);
    let id = result["run_id"].as_str().unwrap();
    let record: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".agc/evidence/{id}/partial.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(record["planned"], 10);
    assert_eq!(record["reliability"], result["reliability"]);
    let r = &result["reliability"];
    assert_eq!(r["selected"], 2);
    assert_eq!(r["failed"], 1);
    assert_eq!(r["skipped"], 9);
    #[cfg(unix)]
    let db = rusqlite::Connection::open(root.join("history.db")).unwrap();
    #[cfg(unix)]
    let rows: (i64, i64) = db
        .query_row(
            "SELECT count(*),count(call_id) FROM inference_trials_v1
        LEFT JOIN inference_calls_v1 USING(run_id,position,repetition,mode)
        WHERE run_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    #[cfg(unix)]
    assert_eq!(rows, (10, 1));
    assert_eq!(r["perfect"], 0);
    request.assert();
}

#[test]
fn directory_review() {
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let state = root.join("desk/.agc/runtime");
    fs::create_dir_all(&state).unwrap();
    let hash = |s: &str| {
        use std::fmt::Write;
        let mut out = String::from("sha256:");
        for b in Sha256::digest(s.as_bytes()) {
            write!(&mut out, "{b:02x}").unwrap()
        }
        out
    };
    let text = "Greet.";
    fs::write(root.join("desk/server.py"), text).unwrap();
    let digest = hash(text);
    let inventory = hash(&format!(
        r#"{{"skills":{{}},"files":{{"server.py":"{digest}"}},"entries":{{"server.py":"http"}}}}"#
    ));
    let config = json!({"runtime":"http","mode":"all","model":{"id":"example:small","digest":hash("model")},"options":{"num_predict":20},"timeout_seconds":10});
    let suite = json!({"inventory":inventory,"requirements":[{"path":"server.py","line":1,"quote":text,"digest":digest}],"cases":[{"id":"greet","kind":"explicit","prompt":"Greet.","links":[1],"calls":[],"contains":["Hello!"]}]});
    fs::write(state.join("suite.json"), suite.to_string()).unwrap();
    fs::write(state.join("config.json"), config.to_string()).unwrap();
    fs::write(state.join("permissions.json"), r#"{"tools":[]}"#).unwrap();
    let preview = invoke(root, &["carousel", "desk", "--preview"], 0, None);
    assert_eq!(preview["plan"]["planned"], 15);
    assert_eq!(
        preview["plan"]["source"]["modes"],
        json!(["instructions", "simulated", "real"])
    );
    let review = invoke(
        root,
        &[
            "review",
            "desk",
            "--preview",
            "--repeat",
            "3",
            "--tools",
            "none",
        ],
        0,
        None,
    );
    let r = &review["review"];
    invoke(
        root,
        &[
            "review",
            "desk",
            "--repeat",
            "3",
            "--tools",
            "none",
            "--approve-requests",
            r["requests_sha256"].as_str().unwrap(),
            "--approve-expectations",
            r["expectations_sha256"].as_str().unwrap(),
        ],
        0,
        None,
    );
    let blocked = invoke(
        root,
        &["carousel", "desk", "--ci", "--tools", "none"],
        6,
        None,
    );
    assert_eq!(blocked["reason"], "plan_changed");
    assert_eq!(blocked["planned"], 5);
    assert_eq!(blocked["started"], 0);
    let blocked = invoke(
        root,
        &[
            "carousel", "desk", "--ci", "--tools", "real", "--repeat", "3",
        ],
        6,
        None,
    );
    assert_eq!(blocked["started"], 0);
    let mut changed = suite;
    changed["cases"][0]["contains"] = json!(["Welcome!"]);
    fs::write(state.join("suite.json"), changed.to_string()).unwrap();
    let refusal = invoke(
        root,
        &[
            "carousel", "desk", "--ci", "--tools", "none", "--repeat", "3",
        ],
        6,
        None,
    );
    assert_eq!(refusal["reason"], "suite_changed");
    assert_eq!(refusal["started"], 0);
    assert_eq!(refusal["planned"], 3);
    assert_eq!(refusal["next"], "agc review");
}

#[cfg(unix)]
#[test]
fn cancelled_history() {
    use std::{
        net::TcpListener,
        process::Stdio,
        time::{Duration, Instant},
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("cases.yaml"), suite()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let args = [
        "carousel",
        "--suite",
        "cases.yaml",
        "--model",
        "ollama/example:small",
        "--endpoint",
        &url,
    ];
    let preview = invoke(root, &[&args[..], &["--preview"]].concat(), 0, None);
    let mut child = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .env(
            "AGENTCAROUSEL_CALL_GRANT",
            grant::synthetic(&root.join("history.db")),
        )
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .arg("--json")
        .args(args)
        .args(["--approve-plan", preview["sha256"].as_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Wait for actual dispatch and hold the synthetic connection open.
    let start = Instant::now();
    let _socket = loop {
        if let Ok((s, _)) = listener.accept() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("No dispatch")
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // SAFETY: signal only the unreaped child created by this test.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    let partial: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(partial["status"], "cancelled");
    let row = call(
        root,
        &["show", partial["run_id"].as_str().unwrap()],
        0,
        None,
    );
    assert_eq!(row["data"]["provisional"], true);
    assert_eq!(row["data"]["reliability"], partial["reliability"]);
    assert_eq!(partial["reliability"]["planned"], 10);
    assert_eq!(partial["reliability"]["completed"], 0);
    assert_eq!(partial["reliability"]["passed"], 0);
    #[cfg(unix)]
    let db = rusqlite::Connection::open(root.join("history.db")).unwrap();
    #[cfg(unix)]
    assert_eq!(
        db.query_row(
            "SELECT outcome FROM inference_calls_v1 WHERE run_id=?1",
            [partial["run_id"].as_str().unwrap()],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "cancelled"
    );
}

#[test]
fn storage_failure_preserves_verdict() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("cases.yaml"), suite()).unwrap();
    let mut server = mockito::Server::new();
    let request = server
        .mock("POST", "/api/chat")
        .with_body(r#"{"message":{"content":"Hello!"},"done":true}"#)
        .expect(1)
        .create();
    let url = server.url();
    let args = [
        "carousel",
        "--model",
        "ollama/example:small",
        "--endpoint",
        &url,
        "--suite",
        "cases.yaml",
        "--tag",
        "smoke",
        "--repeat",
        "1",
    ];
    let preview = call(root, &[&args[..], &["--preview"]].concat(), 0, None);
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .env("AGENTCAROUSEL_METRICS_DB", root)
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .env(
            "AGENTCAROUSEL_CALL_GRANT",
            grant::synthetic(&root.join("history.db")),
        )
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .arg("--json")
        .args(args)
        .args(["--approve-plan", preview["sha256"].as_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("inference measurements unavailable"));
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["summary"]["reliability"]["passed"], 1);
    request.assert();
}

#[test]
fn replay_excluded() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/greeting");
    fs::create_dir(root.join("before")).unwrap();
    for file in ["suite.yaml", "before/answers.json"] {
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .env("AGENTCAROUSEL_METRICS_DB", root.join("measurements.db"))
        .env("AGENTCAROUSEL_WORKLOAD", "operational")
        .args([
            "--json",
            "carousel",
            "suite.yaml",
            "--offline",
            "--mock-dir",
            "before",
            "--repeat",
            "5",
            "--ci",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!root.join("measurements.db").exists());
    let db = rusqlite::Connection::open(root.join("history.db")).unwrap();
    let sql="SELECT count(*) FROM history_origins_v1 WHERE operational_eligible=0 AND execution='fixture' AND workload='unknown'";
    assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[cfg(unix)]
#[test]
fn scoped_measurements() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("cases.yaml"), suite()).unwrap();
    let mut server = mockito::Server::new();
    let request=server.mock("POST","/api/chat")
        .match_body(mockito::Matcher::PartialJson(json!({"model":"example:small"})))
        .with_body(r#"{"message":{"content":"Hello!"},"done":true,"eval_count":776,"prompt_eval_count":123,"total_duration":42}"#)
        .expect(10).create();
    let url = server.url();
    let args = [
        "carousel",
        "--model",
        "ollama/example:small",
        "--endpoint",
        &url,
        "--suite",
        "cases.yaml",
        "--tag",
        "smoke",
        "--repeat",
        "1",
    ];
    let preview = call(root, &[&args[..], &["--preview"]].concat(), 0, None);
    assert!(!root.join("history.db").exists());
    let original = root.join("original");
    fs::write(&original, b"unchanged").unwrap();
    fs::set_permissions(&original, fs::Permissions::from_mode(0o600)).unwrap();
    for case in [
        "missing",
        "expired",
        "purpose",
        "destination",
        "link",
        "hard",
        "sidecar",
        "public",
        "corrupt",
        "timing",
    ] {
        let db = root.join(format!("RESTRICTED-{case}.db"));
        let mut grant = json!({"purpose":"local-diagnostics","destination":db,"fields":["timing"],"expires_unix":chrono::Utc::now().timestamp()+300});
        match case {
            "expired" => grant["expires_unix"] = json!(1),
            "purpose" => grant["purpose"] = json!("unapproved"),
            "destination" => grant["destination"] = json!(original),
            "link" => symlink(&original, &db).unwrap(),
            "hard" => fs::hard_link(&original, &db).unwrap(),
            "sidecar" => symlink(&original, db.with_extension("db-wal")).unwrap(),
            "corrupt" => {
                fs::write(&db, b"unchanged").unwrap();
                fs::set_permissions(&db, fs::Permissions::from_mode(0o600)).unwrap()
            }
            "public" => {
                fs::write(&db, b"unchanged").unwrap();
                fs::set_permissions(&db, fs::Permissions::from_mode(0o644)).unwrap()
            }
            _ => (),
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_agc"));
        cmd.current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("CI", "1")
            .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
            .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
            .env("AGENTCAROUSEL_PRIVATE_ROOT", root)
            .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
            .env("AGENTCAROUSEL_METRICS_DB", &db);
        if case != "missing" {
            cmd.env("AGENTCAROUSEL_CALL_GRANT", grant.to_string());
        }
        let out = cmd
            .arg("--json")
            .args(args)
            .args(["--approve-plan", preview["sha256"].as_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{case} {out:?}");
        if case == "corrupt" {
            assert!(String::from_utf8_lossy(&out.stderr).contains("measurements unavailable"));
        }
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["summary"]["reliability"]["passed"], 1);
        let archive = root.join(value["archive"].as_str().unwrap());
        let mut unpacked = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(fs::File::open(archive).unwrap()),
            &mut unpacked,
        )
        .unwrap();
        for bytes in [
            &unpacked,
            &out.stdout,
            &out.stderr,
            &fs::read(root.join("history.db")).unwrap(),
        ] {
            assert!(!String::from_utf8_lossy(bytes).contains("RESTRICTED-"));
        }
        assert_eq!(fs::read(&original).unwrap(), b"unchanged");
        match case {
            "timing" => {
                let conn = rusqlite::Connection::open(&db).unwrap();
                let sql="SELECT count(*) FROM inference_calls_v1 WHERE elapsed_ns>=0 AND total_ns=42 AND outcome='response'
                    AND input_tokens IS NULL AND output_tokens IS NULL AND requested_model IS NULL AND model_digest IS NULL
                    AND temperature IS NULL AND seed IS NULL AND max_tokens IS NULL AND context_tokens IS NULL AND run_id IS NULL AND job_id IS NULL";
                assert_eq!(conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
                assert!(!conn.table_exists(None, "spin_reservations_v1").unwrap());
                assert!(!String::from_utf8_lossy(&fs::read(db).unwrap()).contains("example:small"));
            }
            "link" | "hard" | "public" | "corrupt" => {
                assert_eq!(fs::read(db).unwrap(), b"unchanged")
            }
            _ => assert!(!db.exists()),
        }
    }
    request.assert();
}

#[test]
fn private_history_rejects_project_override() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let other = root.join("RESTRICTED.db");
    fs::write(
        root.join("project.toml"),
        format!("[report]\nhistory_db = '{}'", other.display()),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_PRIVATE_ROOT", root)
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .args(["--json", "history", "--config", "project.toml"])
        .output()
        .unwrap();
    assert!(!out.status.success() && !other.exists());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("private storage"),
        "{out:?}"
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains("RESTRICTED"));
}

#[cfg(unix)]
#[test]
fn local_ollama_direct_run_and_viewer_without_helper() {
    use std::{
        io::Read,
        os::unix::{fs::DirBuilderExt, net::UnixListener},
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join(".agc/fixtures")).unwrap();
    fs::write(
        root.join(".agc/project.toml"),
        "version = 1\ninstructions = \"SKILL.md\"",
    )
    .unwrap();
    fs::write(root.join("SKILL.md"), "Say hello.").unwrap();
    fs::write(root.join(".agc/fixtures/cases.yaml"), suite()).unwrap();
    let mut server = mockito::Server::new();
    let post = server
        .mock("POST", "/api/chat")
        .with_body(r#"{"message":{"content":"Hello!"},"done":true}"#)
        .expect(6)
        .create();
    let dir = root.join(".agc-live");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let display = UnixListener::bind(dir.join("view.sock")).unwrap();
    display.set_nonblocking(true).unwrap();
    let run = |alias: &str, model: &str, options: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_agc"))
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
            .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
            .args([
                alias,
                "--model",
                model,
                "--endpoint",
                &server.url(),
                "--repeat",
                "1",
                "--json",
            ])
            .args(options)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        (
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (dry, _) = run("run", "ollama/first", &["--dry-run"]);
    assert_eq!(dry["started"], 0);
    assert!(display.accept().is_err());
    assert!(!root.join("history.db").exists());
    let (first, log) = run("carousel", "ollama/first", &["--verbose"]);
    assert!(
        log.contains("Prompt (user)")
            && log.contains("Greet.")
            && log.contains("Response")
            && log.contains("Hello!"),
        "{log}"
    );
    assert_eq!(first["baseline_created"], true);
    let (second, log) = run("run", "ollama/second", &[]);
    assert!(!log.contains("Hello!"));
    assert_eq!(second["comparison_skipped"], first["run_id"]);
    assert!(second["comparison"].is_null());
    assert_eq!(second["baseline_created"], false);
    assert!(root.join(second["archive"].as_str().unwrap()).is_file());
    let direct = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .args([
            "run",
            ".agc/fixtures/cases.yaml",
            "--generator-endpoint",
            &server.url(),
            "--model",
            "ollama/first",
            "--repeat",
            "1",
            "-v",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(direct.status.success(), "{direct:?}");
    assert!(String::from_utf8_lossy(&direct.stderr).contains("Hello!"));
    for _ in 0..6 {
        let (mut client, _) = display.accept().unwrap();
        let mut events = String::new();
        client.read_to_string(&mut events).unwrap();
        assert!(events.contains("Greet.") && events.contains("Hello!"));
    }
    post.assert();
}
