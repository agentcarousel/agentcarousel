//! Synthetic replay through the distributed CLI. No model or target needed.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn example() -> Value {
    serde_json::from_str(include_str!("../examples/offline/offline.json")).unwrap()
}
fn hash(text: &str) -> String {
    use std::fmt::Write;
    let mut hex = String::new();
    for byte in Sha256::digest(text.as_bytes()) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}
fn save(root: &Path, doc: &Value) {
    let mut d = doc.clone();
    d["suite_sha256"] = json!(hash(&doc["suite"].to_string()));
    let data = d.to_string();
    fs::write(root.join("offline.json"), &data).unwrap();
    fs::write(root.join("offline.sha256"), hash(&data)).unwrap();
}

fn both(root: &Path, args: &[&str], code: i32) -> Value {
    let mut first = None;
    for name in ["carousel", "run"] {
        let bin = env!("CARGO_BIN_EXE_agc");
        let mut cmd = Command::new(bin);
        #[cfg(target_os = "macos")]
        if std::env::var_os("AGC_TEST_DENY_NETWORK").is_some() {
            cmd = Command::new("/usr/bin/sandbox-exec");
            cmd.args([
                "-p",
                "(version 1)(allow default)(deny network*)(deny process-fork)",
                bin,
            ]);
        }
        let output = cmd
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", root)
            .env("OPENAI_API_KEY", "secret-spy")
            .env("AGC_MODEL", "ollama/example:small")
            .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
            .args(["--json", name, "--offline"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("secret-spy"));
        assert_eq!(
            first.get_or_insert_with(|| output.stdout.clone()),
            &output.stdout
        );
        assert!(!root.join("history.db").exists() && !root.join("spawned").exists());
    }
    serde_json::from_slice(&first.unwrap()).unwrap()
}

#[test]
fn clean_home() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let out = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .args(["run", "--offline", "--example"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let doc = both(root, &["--example"], 0);
    assert_eq!(serde_json::from_slice::<Value>(&out.stdout).unwrap(), doc);
    assert_eq!(doc["replay"], true);
    assert_eq!(doc["total"], 1);
    assert_eq!(doc["passed"], 1);
    for k in [
        "model_calls",
        "tool_executions",
        "agent_executions",
        "fresh_executions",
    ] {
        assert_eq!(doc[k], 0)
    }
    assert_eq!(both(root, &[], 5)["error"]["code"], "missing-source");
    assert_eq!(
        both(root, &["--example", "--repeat", "5"], 2)["error"]["code"],
        "insufficient-records"
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn ordered_originals() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut d = example();
    let mut second = d["records"][0].clone();
    second["repetition"] = json!(2);
    d["records"].as_array_mut().unwrap().push(second);
    save(root, &d);
    assert_eq!(both(root, &[], 2)["error"]["code"], "insufficient-records");
    d["records"][1]["original"] = json!("capture-2");
    save(root, &d);
    assert_eq!(both(root, &[], 0)["passed"], 2);
    d["records"][1]["response"] = json!("secret-spy");
    save(root, &d);
    let before = fs::read(root.join("offline.json")).unwrap();
    let report = both(root, &[], 1);
    assert_eq!(report["rescores"][1]["outcome"], "failed");
    assert_eq!(report["passed"], 1);
    assert_eq!(fs::read(root.join("offline.json")).unwrap(), before);
    let mut test = d["suite"]["tests"][0].clone();
    test["id"] = json!("second");
    test["name"] = json!("Another test");
    d["suite"]["tests"].as_array_mut().unwrap().push(test);
    save(root, &d);
    both(root, &[], 5);
    both(root, &["--filter", "greeting"], 1);
    let mut extra = d["records"][0].clone();
    extra["original"] = json!("capture-3");
    extra["test"] = json!("second");
    d["records"].as_array_mut().unwrap().push(extra);
    save(root, &d);
    both(root, &[], 2);
    let report = both(root, &["--repeat", "1"], 0);
    assert_eq!(report["unused"], 1);
    assert_eq!(report["total"], 2);
    d["records"][1]["repetition"] = json!(3);
    save(root, &d);
    both(root, &["--repeat", "1"], 2);
    d["records"][1]["repetition"] = json!(2);
    d["records"][0]["messages"][0]["content"] = json!("Different input");
    save(root, &d);
    both(root, &[], 2);
}

#[test]
fn observed_or_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut d = example();
    d["suite"]["tests"][0]["expect"]["tools"] = json!(["lookup"]);
    d["suite"]["tests"][0]["forbid"] = json!({"tools":["delete"]});
    for source in ["synthetic", "mock", "recorded"] {
        d["source"] = json!(source);
        save(root, &d);
        let report = both(root, &[], 6);
        assert_eq!(report["source"], source);
        assert_eq!(report["rescores"][0]["missing_tools"], true);
        assert_eq!(report["rescores"][0]["outcome"], "inconclusive");
    }
    let row = &mut d["records"][0];
    row["complete_tools"] = json!(true);
    row["trace"] = json!({"final_output":"Hello!","steps":[
        {"index":0,"kind":"tool_call","source":"observed","tool":"lookup","args":{},"latency_ms":0},
        {"index":1,"kind":"llm_call","source":"observed","result":{"adapter":"agc-agent/1"},"latency_ms":0}
    ]});
    save(root, &d);
    assert_eq!(both(root, &[], 0)["rescores"][0]["tool_origin"], "recorded");
    let mut mixed = d.clone();
    for n in 2..=12 {
        let mut next = if n == 3 {
            example()["records"][0].clone()
        } else {
            d["records"][0].clone()
        };
        next["original"] = json!(format!("capture-{n}"));
        next["repetition"] = json!(n);
        mixed["records"].as_array_mut().unwrap().push(next);
    }
    save(root, &mixed);
    let report = both(root, &[], 6);
    assert_eq!(report["passed"], 11);
    assert_eq!(report["rescores"][2]["missing_tools"], true);
    mixed["records"][2]["trace"] = d["records"][0]["trace"].clone();
    mixed["records"][2]["complete_tools"] = json!(true);
    save(root, &mixed);
    assert_eq!(both(root, &[], 0)["passed"], 12);
    save(root, &d);
    d["records"][0]["trace"]["steps"][0]["tool"] = json!("delete");
    fs::write(root.join("offline.json"), d.to_string()).unwrap();
    both(root, &[], 4);
    save(root, &d);
    both(root, &[], 1);
    d["records"][0]["trace"]["steps"][0]["source"] = json!("mock");
    save(root, &d);
    both(root, &[], 4);
    d["source"] = json!("mock");
    d["records"][0]["trace"]["steps"][0]["source"] = json!("observed");
    save(root, &d);
    both(root, &[], 4);
    d = example();
    d["source"] = json!("mock");
    d["records"][0].as_object_mut().unwrap().remove("response");
    save(root, &d);
    both(root, &[], 5);
    d["records"] = json!([]);
    save(root, &d);
    both(root, &[], 5);
}

#[test]
fn refuse_before_setup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for args in [
        &["--tools", "real"][..],
        &["--tools", "simulated", "--tools", "none"],
        &["--judge", "external"],
        &["--model", "secret-spy"],
        &["--endpoint", "http://127.0.0.1:1"],
        &["--repeat", "0"],
        &["--replay"],
    ] {
        both(root, args, 2);
    }
    let mut d = example();
    d["suite"]["tests"][0]["input"] = json!("Changed");
    let data = d.to_string();
    fs::write(root.join("offline.json"), &data).unwrap();
    fs::write(root.join("offline.sha256"), hash(&data)).unwrap();
    both(root, &[], 4);
    d = example();
    d["suite"]["tests"][0]["expect"]["response"] =
        json!({"satisfies":"Use a stable sort to preserve ties."});
    save(root, &d);
    assert_eq!(both(root, &[], 2)["error"]["code"], "offline-conflict");
}

#[cfg(unix)]
#[test]
fn configured_spies() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in [
        "ollama", "python3", "agent", "judge", "curl", "lookup", "git", "sh",
    ] {
        let path = root.join(name);
        fs::write(&path, "#!/bin/sh\necho invoked > spawned\nexit 1\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    fs::write(root.join("agentcarousel.toml"),format!("[generator]\nmodel='ollama/example:small'\nendpoint='{endpoint}'\n[judge]\nmodel='custom/external'\nendpoint='{endpoint}'\n")).unwrap();
    fs::create_dir_all(root.join(".agc/runtime")).unwrap();
    fs::write(root.join(".agc/runtime/config.json"), "{}").unwrap();
    fs::write(
        root.join(".agc/project.toml"),
        "version=1\ninstructions='SKILL.md'",
    )
    .unwrap();
    save(root, &example());
    both(root, &["--tools", "none", "--ci"], 0);
    both(root, &["--endpoint", &endpoint], 2);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn missing_observation_keeps_both_denominators() {
    let dir = tempfile::tempdir().unwrap();
    let mut bundle = example();
    let mut tests = vec![];
    let mut records = vec![];
    for i in 1..=16 {
        let id = format!("greeting-{i}");
        tests.push(json!({"id":id,"name":format!("Greeting {i}"),"input":"Say hello.","expect":{"response":"Hello!","tools":["lookup"]}}));
        for n in 1..=5 {
            let mut row = example()["records"][0].clone();
            row["test"] = json!(id);
            row["original"] = json!(format!("capture-{i}-{n}"));
            row["repetition"] = json!(n);
            if (i, n) != (4, 3) {
                row["complete_tools"] = json!(true);
                row["trace"] = json!({"final_output":"Hello!","steps":[
                    {"index":0,"kind":"tool_call","source":"observed","tool":"lookup","args":{},"latency_ms":0},
                    {"index":1,"kind":"llm_call","source":"observed","result":{"adapter":"agc-agent/1"},"latency_ms":0}
                ]});
            }
            records.push(row);
        }
    }
    bundle["suite"]["tests"] = json!(tests);
    bundle["records"] = json!(records);
    save(dir.path(), &bundle);
    let run = both(dir.path(), &[], 6);
    let r = &run["reliability"];
    for (key, n) in [
        ("planned", 80),
        ("completed", 80),
        ("passed", 79),
        ("selected", 16),
        ("perfect", 15),
        ("inconsistent", 0),
        ("missing", 1),
    ] {
        assert_eq!(r[key], n, "{key}");
    }
    assert_eq!(r["source"], "recorded");
    assert_eq!(r["executions"][17]["reason"], "unobserved");
    assert!(r["executions"][17]["actual"].is_null());
}
