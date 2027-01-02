//! Local, distinct synthetic observations through the real CLI.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn cli(root: &Path, args: &[&str], exit: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("runs.db"))
        .args(args)
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains("SyntheticOnly"));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("SyntheticOnly"));
    assert_eq!(
        out.status.code(),
        Some(exit),
        "{args:?} {} {}",
        String::from_utf8_lossy(&out.stderr),
        text.chars().take(300).collect::<String>()
    );
    assert!(!text.contains('\x1b'));
    text
}
fn json_cli(root: &Path, args: &[&str], exit: i32) -> Value {
    serde_json::from_str(&cli(root, &[&["--json"], args].concat(), exit)).unwrap()
}

#[test]
fn saved_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cases = vec![];
    let mut mocks = vec![];
    for i in 1..=13 {
        let id = if i == 5 {
            "delayed-shipment".to_string()
        } else {
            format!("parcel/test-{i}")
        };
        cases.push(json!({"id":id,"tags":[if i<=12{"selected"}else{"excluded"}],"input":{"messages":[{"role":"user","content":"My shipment is late."}]},"expected":{"output":[{"kind":"equals","value":"Hello"}]}}));
        for n in 1..=5 {
            mocks.push(json!({"tool":"agent_response","args_match":{"case_id":id,"repetition":n},"response":if (i,n)==(5,3){"Wrong"}else{"Hello"}}));
        }
    }
    fs::create_dir(root.join("mocks")).unwrap();
    fs::write(root.join("mocks/answers.json"), json!(mocks).to_string()).unwrap();
    fs::write(
        root.join("suite.yaml"),
        json!({"schema_version":1,"skill_or_agent":"Parcel Desk","cases":cases}).to_string(),
    )
    .unwrap();
    let args = [
        "run",
        "--ci",
        "--offline",
        "suite.yaml",
        "--tag",
        "selected",
        "--repeat",
        "5",
    ];
    let run = json_cli(
        root,
        &[
            &args[..],
            &["--html", "report.html", "--evidence", "run.tar.gz"],
        ]
        .concat(),
        1,
    );
    let r = &run["data"]["summary"]["reliability"];
    for (key, n) in [
        ("selected", 12),
        ("filtered", 1),
        ("perfect", 11),
        ("planned", 60),
        ("passed", 59),
        ("failed", 1),
        ("inconsistent", 1),
        ("missing", 0),
    ] {
        assert_eq!(r[key], n, "{key}");
    }
    assert_eq!(r["source"], "fixture");
    assert_eq!(r["executions"][22]["reason"], "mismatch");
    assert_eq!(r["executions"][22]["repetition"], 3);
    let id = run["data"]["id"].as_str().unwrap();
    let saved = json_cli(root, &["report", "show", id], 0);
    assert_eq!(saved["data"]["summary"]["reliability"], *r);

    fs::write(
        root.join("empty.toml"),
        "[report]\nhistory_db = 'empty.db'\n",
    )
    .unwrap();
    assert_eq!(
        json_cli(root, &["history", "--config", "empty.toml"], 0)["data"]["runs"],
        json!([])
    );
    assert!(!root.join("empty.db").exists());
    let history = json_cli(root, &["history"], 0);
    assert_eq!(history["data"]["runs"][0]["id"], id);
    assert_eq!(history["data"]["runs"][0]["reliability"], *r);
    let selected = json_cli(root, &["show", "delayed-shipment"], 0);
    assert_eq!(
        selected,
        json_cli(root, &["show", "--run", id, "delayed-shipment"], 0)
    );
    assert_eq!(selected["data"]["reliability"], *r);
    assert_eq!(
        selected["data"]["detail"]["attempts"][2]["response_passed"],
        false
    );
    assert!(selected["data"]["detail"]["attempts"][2]["reply"].is_null());
    assert_eq!(
        json_cli(root, &["show", "--run", id, "parcel/test-13"], 5)["error"]["code"],
        "not_found"
    );
    assert_eq!(
        json_cli(root, &["show", "--run", "absent", "delayed-shipment"], 5)["error"]["code"],
        "not_found"
    );
    #[cfg(unix)]
    for (width, snapshot) in [
        (44, "  Passed\n    4/5 [80%]"),
        (100, "  Passed                4/5 [80%]"),
    ] {
        let text = terminal(root, &["show", "delayed-shipment"], false, width, 0).replace("\r", "");
        assert!(
            text.contains(snapshot)
                && text.contains("Failed repetition 3")
                && text.contains("Unavailable")
                && text.contains("Parcel Desk"),
            "{text}"
        );
        assert!(!text.contains("Wrong"));
        let listing = terminal(root, &["history"], false, width, 0).replace("\r", "");
        assert!(listing.contains("59/60 [98.3%]") && listing.contains("11/12 [91.7%]"));
    }
    let mut alias = args;
    alias[0] = "carousel";
    let second = json_cli(root, &alias, 1);
    assert_eq!(second["data"]["summary"]["reliability"], *r);
    assert_ne!(second["data"]["id"], id);
    let mut changed = saved["data"].clone();
    changed["summary"]["reliability"]["passed"] = json!(60);
    fs::write(root.join("changed.json"), changed.to_string()).unwrap();
    assert_eq!(
        json_cli(root, &["report", "show", "changed.json"], 4)["ok"],
        false
    );
    changed["summary"]
        .as_object_mut()
        .unwrap()
        .remove("reliability");
    for case in changed["cases"].as_array_mut().unwrap() {
        case["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("rotations_v1");
    }
    fs::write(root.join("aggregate.json"), changed.to_string()).unwrap();
    assert!(
        json_cli(root, &["report", "show", "aggregate.json"], 0)["data"]["summary"]
            .get("reliability")
            .is_none()
    );
    let html = fs::read_to_string(root.join("report.html")).unwrap();
    let exported = json_cli(
        root,
        &["export", "--last", "1", "--out", "evidence.tar.gz"],
        0,
    );
    assert_eq!(exported["data"]["run_id"], second["data"]["id"]);
    let clean = tempfile::tempdir().unwrap();
    let archive = clean.path().join("evidence.tar.gz");
    fs::copy(root.join("evidence.tar.gz"), &archive).unwrap();
    let verified = json_cli(clean.path(), &["verify", "evidence.tar.gz"], 0);
    assert_eq!(verified["data"]["run_id"], second["data"]["id"]);
    assert_eq!(verified["data"]["reliability"], *r);
    assert_eq!(
        verified["data"]["evaluation"],
        run["data"]["summary"]["overall_status"]
    );
    assert!(!clean.path().join("runs.db").exists());
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(
        fs::File::open(archive).unwrap(),
    ));
    tar.unpack(clean.path()).unwrap();
    let bundle = clean.path().join(format!(
        "agentcarousel-evidence-{}",
        second["data"]["id"].as_str().unwrap()
    ));
    let original: Value =
        serde_json::from_slice(&fs::read(bundle.join("run.json")).unwrap()).unwrap();
    assert_eq!(original["summary"]["reliability"], *r);
    let md = fs::read_to_string(bundle.join("report.md")).unwrap();
    fs::write(bundle.join("report.md"), "altered").unwrap();
    assert_eq!(
        json_cli(clean.path(), &["verify", bundle.to_str().unwrap()], 1)["error"]["code"],
        "verification_failed"
    );
    assert!(html.contains("default-src 'none'"));
    assert_eq!(exported["data"]["paths"], json!(["evidence.tar.gz"]));
    let mut outputs = vec![html, md];
    #[cfg(unix)]
    {
        let text = terminal(clean.path(), &["verify", "evidence.tar.gz"], true, 100, 0);
        assert!(
            text.contains("Original record verified")
                && text.contains("One execution failed.")
                && text.contains("\x1b[")
        );
        outputs.push(text);
        let export = terminal(
            root,
            &["export", "--last", "1", "--out", "new.tar.gz"],
            false,
            100,
            0,
        );
        assert!(export.contains("Exported run") && export.contains("agc verify new.tar.gz"));
    }
    #[cfg(unix)]
    for (color, width) in [44, 80, 100, 120, 160]
        .into_iter()
        .flat_map(|w| [(false, w), (true, w)])
    {
        let text = terminal(root, &args, color, width, 1).replace("\r", "");
        if !color {
            let expected = if width == 44 {
                "  Executions passed\n    59/60 [98.3%]\n  Tests passing every repetition\n    11/12 [91.7%]"
            } else {
                "  Executions passed                 59/60 [98.3%]\n  Tests passing every repetition    11/12 [91.7%]"
            };
            assert!(text.contains(expected), "{text}");
            let joined = text.replace("\\\n", " ");
            let next = joined
                .lines()
                .find(|line| line.starts_with("agc show --run="))
                .unwrap();
            let command = next.split_whitespace().skip(1).collect::<Vec<_>>();
            let inspected = json_cli(root, &command, 0);
            assert_eq!(
                inspected["data"]["id"],
                json_cli(root, &["history", "--limit", "1"], 0)["data"]["runs"][0]["id"]
            );
            assert_eq!(inspected["data"]["detail"]["id"], "delayed-shipment");
        }
        assert_eq!(text.contains("\x1b["), color);
        outputs.push(text);
    }
    for text in outputs {
        for label in [
            "Executions passed",
            "Tests passing every repetition",
            "59/60 [98.3%]",
            "11/12 [91.7%]",
            "Inconsistent",
        ] {
            assert!(
                text.contains(label),
                "{label} {}",
                text.chars().take(850).collect::<String>()
            );
        }
    }
    let checked = json_cli(root, &["verify", "run.tar.gz"], 0);
    assert_eq!(checked["data"]["status"], "integrity_only");
    assert_eq!(checked["data"]["run_id"], id);
    assert_eq!(checked["data"]["reliability"], *r);
    json_cli(root, &["export", id, "--out", "run.tar.gz"], 4);
    assert_eq!(json_cli(root, &["verify", "run.tar.gz"], 0), checked);
    fs::write(root.join("run.tar.gz"), b"damaged").unwrap();
    let corrupt = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .args(["--json", "verify", "run.tar.gz"])
        .output()
        .unwrap();
    assert!(!corrupt.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&corrupt.stdout).unwrap()["ok"],
        false
    );
    let db = rusqlite::Connection::open(root.join("runs.db")).unwrap();
    for key in ["stable-next", "stable-other"] {
        let mut data = saved["data"].clone();
        data["id"] = json!(key);
        data["cases"][4]["input"][0]["content"] = json!("Bearer SyntheticOnly");
        db.execute(
            "INSERT INTO runs(id,started_at,run_json) VALUES(?1,?2,?3)",
            rusqlite::params![key, data["started_at"].as_str().unwrap(), data.to_string()],
        )
        .unwrap();
    }
    assert_eq!(
        json_cli(root, &["show", "STABLE-"], 5)["error"]["code"],
        "ambiguous"
    );
    assert_eq!(
        json_cli(root, &["show", "stable-n"], 0)["data"]["id"],
        "stable-next"
    );
    let detail = json_cli(
        root,
        &["show", "--run", "stable-next", "delayed-shipment"],
        0,
    );
    assert!(!detail.to_string().contains("SyntheticOnly"));
    assert!(detail.to_string().contains("[REDACTED]"));
    json_cli(root, &["export", "stable-", "--out", "ambiguous.tar.gz"], 4);
    assert!(!root.join("ambiguous.tar.gz").exists());
    let diagnostic = json_cli(
        root,
        &["export", "Bearer SyntheticOnly", "--out", "none.tar.gz"],
        4,
    );
    assert_eq!(diagnostic["error"]["code"], "runtime_error");
    let exact = json_cli(root, &["export", "STABLE-N", "--out", "selected.tar.gz"], 0);
    assert_eq!(exact["data"]["run_id"], "stable-next");
    assert_eq!(
        json_cli(root, &["verify", "selected.tar.gz"], 0)["data"]["run_id"],
        "stable-next"
    );
    db.execute("UPDATE runs SET run_json=(SELECT run_json FROM runs WHERE id='stable-other') WHERE id='stable-next'",[]).unwrap();
    json_cli(root, &["export", "stable-next", "--out", "wrong.tar.gz"], 4);
    assert!(!root.join("wrong.tar.gz").exists());
    db.execute(
        "UPDATE runs SET run_json='invalid' WHERE id='stable-next'",
        [],
    )
    .unwrap();
    assert_eq!(
        json_cli(root, &["show", "stable-next"], 4)["error"]["code"],
        "unreadable"
    );
    assert_eq!(
        json_cli(root, &["history", "--project", "absent"], 4)["error"]["code"],
        "inaccessible"
    );
}

#[cfg(unix)]
fn terminal(root: &Path, args: &[&str], color: bool, width: u16, exit: i32) -> String {
    use std::{fs::File, io::Read, os::fd::FromRawFd};
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 30,
        ws_col: width,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty writes two distinct descriptors to live integers. Each
    // descriptor transfers exactly once to File after a successful return.
    let (mut reader, writer) = unsafe {
        assert_eq!(
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::addr_of_mut!(size)
            ),
            0
        );
        (File::from_raw_fd(master), File::from_raw_fd(slave))
    };
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agc"));
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .env("TERM", "xterm-256color")
        .env("CLICOLOR_FORCE", "1")
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("runs.db"));
    if !color {
        cmd.env("NO_COLOR", "1");
    }
    let mut child = cmd.args(args).stdout(writer).spawn().unwrap();
    drop(cmd);
    let mut bytes = Vec::new();
    if let Err(e) = reader.read_to_end(&mut bytes) {
        assert_eq!(e.raw_os_error(), Some(libc::EIO));
    }
    assert_eq!(child.wait().unwrap().code(), Some(exit));
    String::from_utf8(bytes).unwrap()
}

#[test]
fn comparison_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("mocks")).unwrap();
    let run = |range: std::ops::Range<usize>, loss: &[usize], repeat: usize| {
        let mut cases = vec![];
        let mut mocks = vec![];
        for n in range {
            let id = format!("test-{n}");
            cases.push(json!({"id":id,"severity":if n==0{"P0"}else{"P2"},"input":{"messages":[{"role":"user","content":"Say hello"}]},"expected":{"output":[{"kind":"equals","value":"Hello"}]}}));
            for i in 1..=repeat {
                mocks.push(json!({"tool":"agent_response","args_match":{"case_id":id,"repetition":i},"response":if i==3 && loss.contains(&n){"Other"}else{"Hello"}}));
            }
        }
        fs::write(root.join("mocks/answers.json"), json!(mocks).to_string()).unwrap();
        fs::write(
            root.join("suite.yaml"),
            json!({"schema_version":1,"skill_or_agent":"Parcel Desk","cases":cases}).to_string(),
        )
        .unwrap();
        json_cli(
            root,
            &[
                "run",
                "--offline",
                "suite.yaml",
                "--repeat",
                &repeat.to_string(),
            ],
            i32::from(!loss.is_empty()),
        )["data"]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let base = run(0..16, &[1, 2], 5);
    let compare = |id: &str, code: i32| json_cli(root, &["compare", id, "--baseline", &base], code);
    let gain = run(0..16, &[0], 5);
    let result = compare(&gain, 1);
    let s = &result["data"]["scope"];
    assert_eq!(s["latest"]["critical"], 1);
    assert!(s["execution_delta_pp"].as_f64().unwrap() > 0.);
    assert_eq!(result["data"]["cases"][0]["regression"], true);
    assert_eq!(s["latest_inconsistent"], json!(["test-0"]));
    assert_eq!(
        json_cli(
            root,
            &["compare", &gain, "--baseline", &base, "--threshold", "1"],
            1
        )["data"]["regression"],
        true
    );
    let clean = run(0..16, &[], 5);
    let args = ["compare", &clean, "--baseline", &base];
    assert_eq!(json_cli(root, &args, 0)["data"]["scope"]["full"], true);
    #[cfg(unix)]
    let text = terminal(root, &args, false, 100, 0);
    #[cfg(unix)]
    assert!(
        text.contains("4/5 [80%]") && text.contains("5/5 [100%]"),
        "{text}"
    );
    #[cfg(unix)]
    for (width, color) in [(44, false), (110, true)] {
        let text = terminal(root, &args, color, width, 0);
        assert_eq!(text.contains("\x1b["), color);
        assert!(text.contains("Improved"));
    }
    let more = run(0..19, &[], 5);
    let data = compare(&more, 0);
    let s = &data["data"]["scope"];
    assert_eq!(s["matched"].as_object().unwrap().len(), 16);
    assert_eq!(s["previous"]["planned"], 80);
    assert_eq!(s["additional_executions"], 15);
    assert_eq!(s["full"], false);
    let none = compare(&run(20..22, &[], 5), 2);
    assert_eq!(none["error"]["code"], "no_comparable_cases");
    assert_eq!(
        none["data"]["scope"]["removed"].as_array().unwrap().len(),
        16
    );
    let fewer = compare(&run(0..16, &[], 2), 0);
    assert_eq!(
        fewer["data"]["scope"]["conditions"]["repetitions"],
        "changed"
    );
    assert_eq!(fewer["data"]["scope"]["full"], false);

    let db = rusqlite::Connection::open(root.join("runs.db")).unwrap();
    let saved: String = db
        .query_row("SELECT run_json FROM runs WHERE id=?1", [&clean], |r| {
            r.get(0)
        })
        .unwrap();
    let original: Value = serde_json::from_str(&saved).unwrap();
    let save = |mut v: Value, id: &str| {
        v["id"] = json!(id);
        db.execute(
            "INSERT INTO runs(id,started_at,run_json) VALUES(?1,?2,?3)",
            rusqlite::params![id, v["started_at"].as_str().unwrap(), v.to_string()],
        )
        .unwrap();
    };
    for (key, path) in [
        ("judge", "/summary/judge_model"),
        ("mode", "/subject/generation_mode"),
    ] {
        let mut v = original.clone();
        if key == "judge" {
            v["summary"]["judge_model"] = json!("other")
        } else {
            *v.pointer_mut(path).unwrap() = json!("live")
        }
        save(v, key);
        let out = compare(key, 2);
        assert_eq!(out["data"]["scope"]["conditions"][key], "changed");
        assert_eq!(out["data"]["scope"]["full"], false);
    }
    let mut permissions = original.clone();
    permissions["subject"]["conditions"]["grant"] = json!("b".repeat(64));
    save(permissions, "permissions");
    let denied = compare("permissions", 2);
    let scope = &denied["data"]["scope"];
    assert_eq!(scope["conditions"]["grant"], "changed");
    assert_eq!(scope["matched"], json!({}));
    assert_eq!(scope["full"], false);
    // Check source separation even when the IDs and all verdicts agree.
    let mut fresh = original.clone();
    fresh["runner_mock_only"] = json!(false);
    fresh["summary"]["reliability"]["source"] = json!("fresh");
    for execution in fresh["summary"]["reliability"]["executions"]
        .as_array_mut()
        .unwrap()
    {
        execution["origin"] = json!("observed");
    }
    fresh["summary"]["generator_model"] = json!("example:7");
    save(fresh.clone(), "fresh-a");
    save(fresh.clone(), "fresh-b");
    let args = ["compare", "fresh-b", "--baseline", "fresh-a"];
    let raw = json_cli(root, &args, 0);
    let scoped = &raw["data"]["scope"];
    assert_eq!(scoped["conditions"]["model_name"], "same");
    assert_eq!(scoped["conditions"]["model"], "unknown");
    assert_eq!(scoped["full"], false);
    assert_eq!(scoped["matched"], json!({}));
    for key in ["previous", "latest"] {
        assert_eq!(scoped[key]["passed"], 80);
        assert_eq!(scoped[key]["planned"], 80);
    }
    assert!(cli(root, &args, 0).contains("Serving revision unknown"));
    fresh["subject"]["conditions"]["evaluator"] = json!("e".repeat(64));
    save(fresh.clone(), "changed-evaluator");
    let changed = json_cli(
        root,
        &["compare", "changed-evaluator", "--baseline", "fresh-a"],
        2,
    );
    assert_eq!(
        changed["data"]["scope"]["conditions"]["evaluator"],
        "changed"
    );
    save(fresh, "different-source");
    let mixed = compare("different-source", 2);
    assert_eq!(mixed["data"]["scope"]["conditions"]["origin"], "changed");
    assert_eq!(mixed["data"]["scope"]["matched"], json!({}));
    let mut revised = original.clone();
    for i in 0..3 {
        revised["subject"]["conditions"]["tests"][format!("test-{i}")][i] = json!("a".repeat(64));
    }
    save(revised, "revised");
    let revised = compare("revised", 0);
    let scope = &revised["data"]["scope"];
    assert_eq!(scope["changed"], json!(["test-0", "test-1", "test-2"]));
    for key in ["inputs", "rubric", "seeds"] {
        assert_eq!(scope["conditions"][key], "changed");
    }
    assert_eq!(scope["matched"].as_object().unwrap().len(), 13);
    assert_eq!(scope["full"], false);
    let mut unknown = original.clone();
    unknown["subject"]
        .as_object_mut()
        .unwrap()
        .remove("conditions");
    save(unknown, "unknown");
    let limited = compare("unknown", 0);
    assert_eq!(limited["data"]["scope"]["conditions"]["grant"], "unknown");
    assert_eq!(limited["data"]["scope"]["full"], false);
    let mut v = original.clone();
    v["cases"][0]["metrics"]["rotations_v1"]["attempts"][0]["diagnostics"] = Value::Null;
    let r = &mut v["summary"]["reliability"];
    let row = &mut r["executions"][0];
    row["method"] = json!("test assertions");
    row["expected"] = json!("All required assertions pass");
    row["actual"] = Value::Null;
    row["reason"] = json!("missing");
    row["message"] = json!("No output was captured.");
    row["origin"] = json!("unavailable");
    r["tests"][0]["passed"] = json!(4);
    let mode = r["modes"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    for path in ["".to_owned(), format!("/modes/{mode}")] {
        let counts = r.pointer_mut(&path).unwrap();
        counts["passed"] = json!(79);
        counts["perfect"] = json!(15);
        counts["missing"] = json!(1);
        counts["inconclusive"] = json!(1);
    }
    save(v, "absent");
    let limited = compare("absent", 0);
    assert_eq!(limited["data"]["scope"]["incomparable"], json!(["test-0"]));
    assert_eq!(limited["data"]["scope"]["full"], false);
    json_cli(root, &["compare", "tag", &base, "--name", "stable"], 0);
    db.execute("DELETE FROM runs WHERE id=?1", [&base]).unwrap();
    let stale = json_cli(root, &["compare"], 5);
    assert!(!stale["ok"].as_bool().unwrap());
}
