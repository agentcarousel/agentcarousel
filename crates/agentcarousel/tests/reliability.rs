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
        let id = format!("parcel/test-{i}");
        cases.push(json!({"id":id,"tags":[if i<=12{"selected"}else{"excluded"}],"input":{"messages":[{"role":"user","content":"Greet"}]},"expected":{"output":[{"kind":"equals","value":"Hello"}]}}));
        for n in 1..=5 {
            mocks.push(json!({"tool":"agent_response","args_match":{"case_id":id,"repetition":n},"response":if (i,n)==(5,3){"Wrong"}else{"Hello"}}));
        }
    }
    fs::create_dir(root.join("mocks")).unwrap();
    fs::write(root.join("mocks/answers.json"), json!(mocks).to_string()).unwrap();
    fs::write(
        root.join("suite.yaml"),
        json!({"schema_version":1,"skill_or_agent":"parcel","cases":cases}).to_string(),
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
    for color in [false, true] {
        let text = terminal(root, &args, color);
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
}

#[cfg(unix)]
fn terminal(root: &Path, args: &[&str], color: bool) -> String {
    use std::{fs::File, io::Read, os::fd::FromRawFd};
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 30,
        ws_col: 100,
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
    assert_eq!(child.wait().unwrap().code(), Some(1));
    String::from_utf8(bytes).unwrap()
}
