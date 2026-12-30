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
    let text = String::from_utf8(out.stdout).unwrap();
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
    let mut outputs = vec![html];
    #[cfg(unix)]
    for (color, width) in [(false, 44), (false, 100), (true, 100)] {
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
