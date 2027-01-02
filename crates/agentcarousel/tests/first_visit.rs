//! Synthetic local checks through the installed command surface.
#[path = "support/grant.rs"]
mod grant;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
thread_local! {static HOME:tempfile::TempDir=tempfile::tempdir().unwrap();}
fn call(root: &Path, args: &[&str], code: i32) -> Value {
    let home = HOME.with(|d| d.path().to_owned());
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("AGENTCAROUSEL_METRICS_DB", root.join("measurements.db"))
        .env("AGENTCAROUSEL_INFERENCE_SOURCE", "mock")
        .env(
            "AGENTCAROUSEL_CALL_GRANT",
            grant::synthetic(&root.join("measurements.db")),
        )
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("CI", "1")
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    assert!(!out.stdout.contains(&27));
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn first_visit() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    for (words, expected) in [
        (vec!["ru"], "run"),
        (vec!["help", "adv"], "advanced"),
        (vec!["review", "--reject-add"], "--reject-additions"),
        (vec!["discover", "--inc"], "--include-tests"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_agc"))
            .current_dir(p)
            .env_clear()
            .env("COMPLETE", "bash")
            .env("_CLAP_COMPLETE_INDEX", words.len().to_string())
            .args(["--", "agc"])
            .args(words)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(expected),
            "{output:?}"
        );
    }
    let help = call(p, &["--help"], 0);
    assert_eq!(help, call(p, &["help"], 0));
    for cmd in [
        "init", "discover", "review", "run", "carousel", "validate", "doctor", "config", "report",
        "compare", "export", "verify", "robots", "history", "show",
    ] {
        let page = call(p, &["help", cmd], 0);
        assert_eq!(page, call(p, &[cmd, "--help"], 0));
        call(p, &["robots", "commands", cmd], 0);
    }
    assert!(call(p, &["help", "advanced"], 0)["help"]
        .as_str()
        .unwrap()
        .contains("robots"));
    call(p, &["help", "missing"], 2);
    call(p, &["run", "--offline", "--example"], 0);
    assert!(!p.join(".agc").exists());
    let original = "---\nname: greetings\ndescription: Say hello.\n---\nSay hello.";
    fs::write(p.join("SKILL.md"), original).unwrap();
    fs::create_dir(p.join("scripts")).unwrap();
    fs::write(p.join("scripts/hello.py"), "raise RuntimeError()").unwrap();
    let draft = call(p, &["init", "--dry-run"], 0);
    assert_eq!(draft["scripts"], 1);
    assert!(!p.join(".agc").exists());
    assert_eq!(call(p, &["init", "--yes"], 0)["next"], "agc discover");
    fs::create_dir(p.join("tests")).unwrap();
    for (file,source) in [("tests/a.yaml","name: Greetings\ntests:\n  - name: Greeting\n    input: Say hello.\n    expect: {response: Hello!}"),("tests/b.json",r#"{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}"#)]{
        fs::write(p.join(file),source).unwrap();
        call(p,&["validate",file],0);
        call(p,&["review","--suite",file],0);
        assert_eq!(fs::read_to_string(p.join(file)).unwrap(),source);
    }
    assert_eq!(call(p, &["init"], 0)["next"], "agc validate tests");
    call(p, &["validate", "tests"], 0);
    assert_eq!(fs::read_to_string(p.join("SKILL.md")).unwrap(), original);
}

#[test]
fn complete_coverage() {
    for count in [0usize, 1, 8, 9, 12] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::write(p.join("SKILL.md"), "Always greet.").unwrap();
        call(p, &["init", "--yes"], 0);
        let file = p.join("tests/greeting.json");
        let suite=json!({"tests":(1..=count).map(|i|json!({"name":format!("Greeting {i}"),"input":format!("Hello {i}"),"expect":{"response":"Private answer"}})).collect::<Vec<_>>()}).to_string();
        if count > 0 {
            fs::create_dir(p.join("tests")).unwrap();
            fs::write(&file, &suite).unwrap();
        }
        let mut server = mockito::Server::new();
        let url = server.url();
        let args = [
            "discover",
            "--model",
            "ollama/demo",
            "--endpoint",
            &url,
            "--include-tests",
        ];
        let preview = call(p, &[&args[..], &["--preview"]].concat(), 0);
        let pages = preview["request"]["pages"].as_array().unwrap();
        assert_eq!(pages.len(), count.div_ceil(8));
        let grant = preview["sha256"].as_str().unwrap();
        let approved = [&args[..], &["--approve-sha256", grant]].concat();
        let designer = server
            .mock("POST", "/api/chat")
            .match_body(mockito::Matcher::Regex("Designer/v1".into()))
            .expect(0)
            .create();
        let reader=server.mock("POST","/api/chat").match_body(mockito::Matcher::Regex("Reader/v1".into())).expect(1)
            .with_body(json!({"response":json!({"purpose":"Say hello","requirements":[],"information":[],"output":[],"restrictions":[],"assumptions":[],"questions":[],"conflicts":[],"limitations":[]}).to_string()}).to_string()).create();
        let mut mocks = vec![];
        for (i, page) in pages.iter().enumerate() {
            let tests: Vec<Value> =
                serde_json::from_str(page["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert!(tests
                .iter()
                .all(|t| t["definition"]["expect"]["response"]["equals"] == "Private answer"));
            let rows = tests
                .iter()
                .map(|t| json!({"revision":t["revision"],"behavior":"Checks greeting"}))
                .collect::<Vec<_>>();
            if count == 9 && i == 1 {
                let bad = server
                    .mock("POST", "/api/chat")
                    .match_body(mockito::Matcher::Json(page.clone()))
                    .with_body(r#"{"response":"{\"coverage\":[]}"}"#)
                    .create();
                let error = call(p, &approved, 4);
                assert!(error.to_string().contains("8/9 [88.9%]"));
                assert!(!error.to_string().contains("Private answer"));
                bad.assert();
                bad.remove();
                designer.assert();
            }
            mocks.push(
                server
                    .mock("POST", "/api/chat")
                    .match_body(mockito::Matcher::Json(page.clone()))
                    .with_body(json!({"response":json!({"coverage":rows}).to_string()}).to_string())
                    .create(),
            );
        }
        call(p, &args, 4);
        let read = call(p, &approved, 0);
        reader.assert();
        assert_eq!(
            read["register"]["reviewed_tests"].as_array().unwrap().len(),
            count
        );
        let resume = ["discover", "--resume", read["discovery"].as_str().unwrap()];
        let design = call(p, &[&resume[..], &["--preview"]].concat(), 0);
        assert!(!design.to_string().contains("Private answer"));
        call(p, &[&resume[..], &["--approve-sha256", grant]].concat(), 4);
        designer.assert();
        if count == 1 {
            use sha2::{Digest, Sha256};
            let file = p.join(".agc/drafts").join(resume[2]).join("register.json");
            let original = fs::read(&file).unwrap();
            let mut edited = read["register"].clone();
            edited["reviewed_tests"][0]["behavior"] = json!("Changed coverage");
            use std::fmt::Write;
            let mut checksum = String::new();
            for byte in Sha256::digest(edited.to_string()) {
                write!(checksum, "{byte:02x}").unwrap();
            }
            edited["checksum"] = json!(checksum);
            fs::write(&file, edited.to_string()).unwrap();
            let error = call(p, &[&resume[..], &["--preview"]].concat(), 4);
            assert!(error.to_string().contains("reader approval"));
            fs::write(file, original).unwrap();
        }
        designer.remove();
        let no_op = server
            .mock("POST", "/api/chat")
            .match_body(mockito::Matcher::Json(design["request"]["body"].clone()))
            .with_body(r#"{"response":"{\"cases\":[]}"}"#)
            .create();
        let send = [
            &resume[..],
            &["--approve-sha256", design["sha256"].as_str().unwrap()],
        ]
        .concat();
        assert_eq!(call(p, &send, 0)["summary"]["proposed"], 0);
        no_op.assert();
        check_stages(p, false, count > 0);
        if count > 0 {
            assert_eq!(fs::read_to_string(file).unwrap(), suite);
        }
        fs::create_dir(p.join(".agc/runtime")).unwrap();
        fs::write(p.join(".agc/runtime/permissions.json"), "{}").unwrap();
        call(p, &send, 4);
        no_op.assert();
    }
}

#[test]
fn additive_review() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let dir = root.join("desk");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        "---\nname: hello-world\ndescription: Say hello.\n---\nSay Hello!",
    )
    .unwrap();
    let mut server = mockito::Server::new();
    let url = server.url();
    let run = |name: &str, extra: &[&str], code| {
        call(
            root,
            &[&[name, "desk", "--endpoint", &url][..], extra].concat(),
            code,
        )
    };
    let _tags = server
        .mock("GET", "/api/tags")
        .with_body(json!({"models":[{"name":"example:7","digest":"a".repeat(64)}]}).to_string())
        .create();
    let _show = server
        .mock("POST", "/api/show")
        .with_body(r#"{"capabilities":["completion","tools"]}"#)
        .create();
    let _chat=server.mock("POST","/api/chat").with_body_from_request(|r|{
        let body:Value=serde_json::from_slice(r.body().unwrap()).unwrap();
        if body["format"].is_null(){
            return json!({"model":"example:7","done":true,"message":{"role":"assistant","content":"Hello!"}}).to_string().into_bytes()
        }
        let data=if body["format"]=="json"{
            let rows:Vec<Value>=serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            json!({"coverage":rows.iter().map(|v|json!({"revision":v["revision"],"behavior":"Checks the greeting"})).collect::<Vec<_>>()})
        }else if body["format"]["properties"]["lines"].is_object(){
            json!({"lines":[{"path":"SKILL.md","line":5}]})
        }else{
            let mut case=json!({"id":"hello","kind":"explicit","links":[1],"skill":"hello-world","direct":true,"prompt":"Greet me.","calls":[],"contains":["Hello!"],"confirmation":null});
            let mut cases=vec![case.clone()];
            if body["messages"].as_array().unwrap().len()>2{
                case["id"]=json!("named");
                case["prompt"]=json!("Greet Sam.");
                cases.push(case);
            }
            json!({"cases":cases})
        };
        json!({"model":"example:7","done":true,"message":{"role":"assistant","content":data.to_string()}}).to_string().into_bytes()
    }).create();
    run(
        "init",
        &["--model", "ollama/example:7", "--mode", "instructions"],
        0,
    );
    let discover = |code| {
        let preview = run("discover", &["--include-tests", "--preview"], 0);
        let reader = run(
            "discover",
            &[
                "--include-tests",
                "--approve-sha256",
                preview["sha256"].as_str().unwrap(),
            ],
            6,
        );
        let id = reader["register"].as_str().unwrap();
        let design = run("discover", &["--resume", id, "--preview"], 0);
        run(
            "discover",
            &[
                "--resume",
                id,
                "--approve-sha256",
                design["sha256"].as_str().unwrap(),
            ],
            code,
        )
    };
    assert_eq!(discover(6)["proposed"], 1);
    let file = dir.join(".agc/runtime/suite.json");
    let original = fs::read(&file).unwrap();
    let report = discover(6);
    assert_eq!(report["duplicates"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&file).unwrap(), original);
    let pending = run("review", &["--preview"], 0);
    let digest = pending["additions"].as_str().unwrap();
    run("review", &["--reject-additions", digest], 0);
    assert_eq!(fs::read(&file).unwrap(), original);
    discover(6);
    run("review", &["--approve-expectations", digest], 6);
    let saved = fs::read(&file).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap()["cases"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(discover(0)["status"], "unchanged");
    assert_eq!(fs::read(&file).unwrap(), saved);
    assert_eq!(run("run", &["--ci"], 6)["started"], 0);

    let review = run("review", &["--preview"], 0);
    let approval = &review["review"];
    run(
        "review",
        &[
            "--approve-requests",
            approval["requests_sha256"].as_str().unwrap(),
            "--approve-expectations",
            approval["expectations_sha256"].as_str().unwrap(),
        ],
        0,
    );
    let result = run("run", &["--ci"], 0);
    let id = result["run"].as_str().unwrap();
    let history = call(root, &["history", "--project", "desk"], 0);
    assert_eq!(history["data"]["runs"][0]["id"], id);
    let show = call(
        root,
        &["show", "--project", "desk", "--run", id, "hello"],
        0,
    );
    assert_eq!(show["data"]["reliability"], result["reliability"]);
    assert_eq!(show["data"]["detail"]["attempts"][0]["reply"], "Hello!");
    assert!(!show.to_string().contains("example:7"));
    check_stages(root, true, true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let decisions = HOME.with(|home| home.path().join(".agc-history-policy"));
        fs::create_dir(&decisions).unwrap();
        fs::set_permissions(&decisions, fs::Permissions::from_mode(0o700)).unwrap();
        let policy = decisions.join("current.json");
        fs::write(&policy,json!({"version":1,"excluded":[{"target":{"kind":"run","id":id},"reason":"revoked"}],"links":[],"recovery":[]}).to_string()).unwrap();
        fs::set_permissions(&policy, fs::Permissions::from_mode(0o600)).unwrap();
        let withheld = call(root, &["show", "--project", "desk", id], 4);
        assert!(!withheld.to_string().contains("reliability"));
        fs::remove_dir_all(decisions).unwrap();
    }
    fs::write(
        dir.join(format!(".agc/runtime/history/{id}.json")),
        b"broken",
    )
    .unwrap();
    assert_eq!(
        call(root, &["show", "--project", "desk", id], 4)["error"]["code"],
        "unreadable"
    );
}

fn check_stages(root: &Path, runtime: bool, inventory: bool) {
    if !cfg!(unix) {
        assert!(!root.join("measurements.db").exists());
        return;
    }
    let db = rusqlite::Connection::open(root.join("measurements.db")).unwrap();
    for stage in ["reader", "designer", "runtime", "inventory"] {
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM inference_calls_v1 WHERE stage=?1
            AND source='mock' AND workload='synthetic' AND (run_id IS NOT NULL)=(stage='runtime')
            AND (model_digest IS NOT NULL)=?2",
                rusqlite::params![stage, runtime],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            n > 0,
            match stage {
                "inventory" => inventory,
                "runtime" => runtime,
                _ => true,
            },
            "{stage}"
        );
    }
    let bytes = fs::read(root.join("measurements.db")).unwrap();
    let data = String::from_utf8_lossy(&bytes);
    for s in [
        "Private answer",
        "Hello!",
        "127.0.0.1",
        "SKILL.md",
        "Greet me.",
    ] {
        assert!(!data.contains(s));
    }
}
