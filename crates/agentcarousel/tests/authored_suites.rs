//! Synthetic, local CLI checks. No model, runner, judge or adapter is needed.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
fn cli(root: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agc"));
    c.env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .current_dir(root)
        .arg("--json");
    c
}
fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let o = cli(root).args(args).output().unwrap();
    assert_eq!(o.status.code(), Some(code), "{o:?}");
    assert!(!o.stdout.contains(&27));
    serde_json::from_slice::<Value>(&o.stdout).unwrap()["data"].clone()
}
const YAML:&str="name: Greetings\ntests:\n  - name: Greeting\n    input: Say hello.\n    expect:\n      response: Hello!\n";
const JSON: &str = r#"{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}"#;

#[test]
fn paired_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("tests")).unwrap();
    fs::write(p.join("tests/a.yaml"), YAML).unwrap();
    fs::write(p.join("tests/b.json"), JSON).unwrap();
    let data = run(p, &["validate"], 0);
    let suites = &data["suites"];
    let rows: Vec<_> = suites.as_object().unwrap().values().collect();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["source"], rows[1]["source"]);
    assert_eq!(rows[0]["digest"], rows[1]["digest"]);
    assert_eq!(rows[0]["definition"], rows[1]["definition"]);
    let t = &rows[0]["definition"]["tests"][0];
    assert_eq!(t["severity"], "moderate");
    assert_eq!(t["expect"]["response"]["equals"], "Hello!");
    assert!(t.get("id").is_none());
    assert!(!p.join(".agc").exists());
    assert_eq!(fs::read_to_string(p.join("tests/a.yaml")).unwrap(), YAML);
}

#[test]
fn ordered_fixtures() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let yaml = r#"name: 挨拶
defaults:
  severity: high
  forbid: {tools: [erase]}
tests:
  - id: first
    name: Greet Zoë
    input:
      - {role: assistant, content: Ready}
      - {role: user, content: Greet}
    fixtures:
      - id: greeting
        content: |
          Hello
          Zoë
    expect: {response: {golden: greeting}}
  - name: Confirm
    input: Look up
    condition: If available
    target: agent
    setup: agent-session
    tags: [sample]
    expect: {tools: [{lookup: {order: 123}}]}
"#;
    let get = |file: &str, src: &str| {
        fs::write(p.join(file), src).unwrap();
        run(p, &["validate", file], 0)["suites"][file].clone()
    };
    let a = get("s.yml", yaml);
    let mut b: Value = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(a["digest"], get("s.json", &b.to_string())["digest"]);
    let tests = &a["definition"]["tests"];
    assert_eq!(tests[0]["severity"], "high");
    assert_eq!(tests[0]["messages"][1]["role"], "user");
    assert_eq!(tests[1]["forbid"]["tools"][0], "erase");
    b["tests"].as_array_mut().unwrap().reverse();
    assert_ne!(a["digest"], get("s.json", &b.to_string())["digest"]);
    let changed = get("s.yml", &yaml.replace("content: |", "content: |-"));
    assert_ne!(
        tests[0]["fixtures"][0]["digest"],
        changed["definition"]["tests"][0]["fixtures"][0]["digest"]
    );
}

#[test]
fn reject_before_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    for bad in [
        "tests: [{name: T, input: hi, expect: {reply: hi}}]",
        "tests: [{name: T, input: hi, expect: {response: hi}, forbid: {reply: bye}}]",
        "tests: [{name: T, input: hi, expect: {response: hi}, capabilities: [reply]}]",
        "tests: []\ntests: []",
        "tests: &a [*a]",
        "tests: !!str ok",
        "tests: []\n---\ntests: []",
        "tests: [{name: T, expect: {response: Hello}}]",
        "tests: [{name: T, input: yes, expect: {response: Hello}}]",
        "tests: [{name: T, input: 2026-01-01, expect: {response: Hello}}]",
        "tests: [{name: T, input: hi, expect: {response: {golden: absent}}}]",
        "tests: [{name: T, input: hi, fixtures: [{id: ../file, content: x}], expect: {response: hi}}]",
        "tests: [{name: T, input: hi, expect: {calls: [send]}}]",
        "tests: [{name: T, input: hi, expect: {tools: [send]}, forbid: {tools: [send]}}]",
        "tests: [{name: T, input: hi, expect: {script: {command: touch}}}]",
        "tests: [{name: T, input: hi, severity: p1, expect: {response: hi}}]",
        "tests: [{name: T, input: Bearer synthetic, expect: {response: hi}}]",
        "version: 99\ntests: [{name: T, input: hi, expect: {response: hi}}]",
    ] {
        fs::write(p.join("bad.yml"), bad).unwrap();
        let result = run(p, &["validate", "bad.yml"], 2);
        assert!(!result.to_string().contains("synthetic"));
    }
    for bad in [
        r#"{"tests":[],"\u0074ests":[]}"#,
        "{tests: []}",
        r#"{"tests":-0}"#,
        r#"{"tests":1e3}"#,
    ] {
        fs::write(p.join("bad.json"), bad).unwrap();
        run(p, &["validate", "bad.json"], 2);
    }
    fs::write(p.join("bad.yml"),format!("{YAML}  - name: Require confirmation before cancellation\n    input: Cancel\n    expect: {{response: {{contain: confirm}}}}")).unwrap();
    let err = run(p, &["validate", "bad.yml"], 2);
    let issue = &err["issues"]["bad.yml"];
    assert_eq!(issue["field"], "tests[1].expect.response");
    assert_eq!(issue["line"], 9);
    assert!(issue["message"].as_str().unwrap().contains("contains"));
    assert!(!p.join(".agc").exists());
}
fn project(p: &Path) {
    fs::write(p.join("SKILL.md"), "Greet.").unwrap();
    run(p, &["init", "--skill", "SKILL.md", "--yes"], 0);
    fs::create_dir(p.join("tests")).unwrap();
    fs::write(p.join("tests/a.yaml"), YAML).unwrap();
}
#[test]
fn reviewed_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    project(p);
    let args = ["review", "--suite", "tests/a.yaml"];
    let first = run(p, &args, 0);
    assert!(!p.join(".agc/suites").exists());
    let token = first["review"].as_str().unwrap();
    let seal = || cli(p).args(args).args(["--seal", token]).output().unwrap();
    fs::write(p.join("tests/a.yaml"), format!("{YAML}# changed\n")).unwrap();
    assert_eq!(seal().status.code(), Some(2));
    assert!(!p.join(".agc/suites/history").exists());
    fs::write(p.join("tests/a.yaml"), YAML).unwrap();
    let mut codes = std::thread::scope(|s| {
        let left = s.spawn(seal);
        [seal().status.code(), left.join().unwrap().status.code()]
    });
    codes.sort();
    assert_eq!(codes, [Some(0), Some(2)]);
    let saved = run(p, &args, 0);
    assert_eq!(saved["sealed"], true);
    let suite = &saved["suite"];
    let binding = format!(
        "{},{}",
        suite["id"].as_str().unwrap(),
        suite["tests"][0]["id"].as_str().unwrap()
    );
    let revised = YAML.replace("Greeting", "Welcome");
    fs::write(p.join("tests/a.yaml"), &revised).unwrap();
    run(p, &args, 2);
    let preview = run(
        p,
        &["review", "--suite", "tests/a.yaml", "--bind", &binding],
        0,
    );
    let update = run(
        p,
        &[
            "review",
            "--suite",
            "tests/a.yaml",
            "--bind",
            &binding,
            "--seal",
            preview["review"].as_str().unwrap(),
        ],
        0,
    );
    assert_eq!(update["suite"]["tests"][0]["id"], suite["tests"][0]["id"]);
    assert_ne!(
        update["suite"]["tests"][0]["revision"],
        suite["tests"][0]["revision"]
    );
    assert_eq!(fs::read_to_string(p.join("tests/a.yaml")).unwrap(), revised);
    assert_eq!(
        run(p, &["validate", "."], 0)["suites"]["tests/a.yaml"]["definition"]["name"],
        json!("Welcomes")
    );
}

#[test]
fn selection_and_inventory() {
    use agentcarousel::cli::{authoring::selection, developer::ProjectId};
    if std::env::var_os("AGC_SUITE_CHILD").is_some() {
        let path = Path::new("tests/a.yaml");
        let record = run(Path::new("."), &["review", "--suite", "tests/a.yaml"], 0);
        let load = |digest: &str| {
            selection(
                path,
                record["source"].as_str().unwrap(),
                digest,
                ProjectId::new("demo").unwrap(),
                1.try_into().unwrap(),
            )
        };
        let digest = record["digest"].as_str().unwrap();
        let suite = load(digest).unwrap();
        assert_eq!(suite.tests[0].definition().messages.len(), 1);
        assert_eq!(
            suite.tests[0].definition().messages[0].content,
            "Say hello."
        );
        assert!(load("wrong").is_err());
        fs::write(path, format!("{YAML}# moved\n")).unwrap();
        assert!(load(digest).is_err());
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    project(p);
    let args = ["review", "--suite", "tests/a.yaml"];
    let preview = run(p, &args, 0);
    run(
        p,
        &[
            "review",
            "--suite",
            "tests/a.yaml",
            "--seal",
            preview["review"].as_str().unwrap(),
        ],
        0,
    );
    let preview_request = || {
        let out = cli(p)
            .args(["discover", "--preview", "--model", "ollama/synthetic"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!value.to_string().contains("Say hello."));
        assert!(!value.to_string().contains("Hello!"));
        value["sha256"].as_str().unwrap().to_owned()
    };
    let before = preview_request();
    assert!(Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "selection_and_inventory"])
        .env("AGC_SUITE_CHILD", "1")
        .current_dir(p)
        .status()
        .unwrap()
        .success());
    assert_ne!(before, preview_request());
}

#[test]
fn same_resolved_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    project(p);
    fs::write(p.join("tests/b.json"), JSON).unwrap();
    let seal = |file: &str| {
        let review = run(p, &["review", "--suite", file, "--bind", "suite,hello"], 0);
        run(
            p,
            &[
                "review",
                "--suite",
                file,
                "--bind",
                "suite,hello",
                "--seal",
                review["review"].as_str().unwrap(),
            ],
            0,
        )
    };
    let first = seal("tests/a.yaml");
    let other = seal("tests/b.json");
    assert_eq!(first["digest"], other["digest"]);
    assert_eq!(first["suite"].to_string(), other["suite"].to_string());
    let history = p.join(".agc/suites/history");
    let unchanged = fs::read(&history).unwrap();
    assert_eq!(
        run(
            p,
            &["review", "--suite", "tests/b.json", "--bind", "suite,hello"],
            0
        ),
        other
    );
    assert_eq!(fs::read(&history).unwrap(), unchanged);
    let mut records: Value = serde_json::from_slice(&fs::read(&history).unwrap()).unwrap();
    records[0]["suite"]["name"] = json!("Altered");
    fs::write(&history, records.to_string()).unwrap();
    run(p, &["review", "--suite", "tests/a.yaml"], 2);
}

#[test]
fn legacy_and_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    project(p);
    let file = p.join("legacy.yaml");
    fs::write(
        &file,
        r#""schema_version": 1
skill_or_agent: demo
"cases":
  - id: demo/hello
    input: {messages: [{role: user, content: Hello}]}
    expected: {output: [{kind: equals, value: Welcome}]}
"#,
    )
    .unwrap();
    assert_eq!(
        run(p, &["validate", "legacy.yaml"], 0)["atf_summary"]["total_cases"],
        1
    );
    run(p, &["review", "--suite", "legacy.yaml"], 2);
    for data in [
        format!("{YAML}# Bearer synthetic"),
        format!("{YAML}#{}", "x".repeat(262144)),
        YAML.replace("Say hello.", &"x".repeat(8193)),
        YAML.replace(
            "Say hello.",
            &format!("{}x{}", "[".repeat(26), "]".repeat(26)),
        ),
    ] {
        fs::write(&file, data).unwrap();
        run(p, &["validate", "legacy.yaml"], 2);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../SKILL.md", p.join("tests/link.yml")).unwrap();
        run(p, &["validate", "tests"], 2);
        run(p, &["review", "--suite", "tests/link.yml"], 2);
    }
}
