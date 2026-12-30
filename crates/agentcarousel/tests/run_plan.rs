//! Every endpoint here belongs to a deterministic in-process test double.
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
        .mock("POST", "/api/generate")
        .with_body(r#"{"response":"Hello!","done":true}"#)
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
        .mock("POST", "/api/generate")
        .with_body(r#"{"response":"Wrong","done":true}"#)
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
}
