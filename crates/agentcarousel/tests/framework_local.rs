use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn agc(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_agc"));
    c.current_dir(dir)
        .stdin(Stdio::null())
        .env("CI", "1")
        .env_remove("AGC_TRUSTED_TARGET_SHA256");
    c
}
fn ok(dir: &Path, args: &[&str]) -> Value {
    let out = agc(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
fn reject(dir: &Path, args: &[&str], msg: &str) {
    let out = agc(dir).args(args).output().unwrap();
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(msg),
        "{out:?}"
    );
}
const TRUST: &[&str] = &["trust", "--target", "local", "--show"];
const EVAL: &[&str] = &["eval", "--target", "local"];
#[test]
fn preview_detects_without_importing_and_conflicts_are_non_destructive() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let source="from google.adk.agents import Agent\nopen('imported','w').close()\nroot_agent = Agent(name='assistant')\n";
    fs::write(p.join("agent.py"), source).unwrap();
    assert_eq!(ok(p, &["init", "--dry-run"])["entry"], "agent:root_agent");
    assert!(!p.join(".agc").exists());
    let args = ["init", "--framework", "google-adk", "--yes"];
    ok(p, &args);
    assert_eq!(ok(p, &args)["create"], serde_json::json!([]));
    let file = p.join(".agc/adapters/google_adk.py");
    fs::write(&file, "custom").unwrap();
    reject(p, &args, "differ");
    assert_eq!(fs::read_to_string(file).unwrap(), "custom");
    assert_eq!(fs::read_to_string(p.join("agent.py")).unwrap(), source);
    assert!(!p.join("imported").exists());
    reject(p, EVAL, "No accepted cases");
    fs::write(p.join("second.py"), source.replace("assistant", "other")).unwrap();
    reject(p, &["init", "--dry-run"], "Candidates");
    assert_eq!(
        ok(p, &["init", "--dry-run", "--agent", "other"])["entry"],
        "second:root_agent"
    );
}
#[test]
fn starters_ship_valid_suites_and_never_replace_existing_projects() {
    for framework in ["google-adk", "openai-agents", "langgraph", "http"] {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let args = ["init", "--framework", framework, "--starter", "--yes"];
        fs::write(p.join("README"), "existing").unwrap();
        reject(p, &args, "empty");
        assert!(!p.join(".agc").exists());
        fs::remove_file(p.join("README")).unwrap();
        ok(p, &args);
        ok(p, &args);
        let out = agc(p).args(["validate", ".agc/fixtures"]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}
#[test]
fn authorization_is_independent_and_bound_to_the_integration() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    ok(p, &["init", "--framework", "http", "--starter", "--yes"]);
    reject(p, EVAL, "Untrusted");
    reject(p, &["trust", "--target", "local"], "interactive");
    let before = ok(p, TRUST);
    fs::write(p.join("agent.py"), "raise Exception()").unwrap();
    assert_eq!(
        ok(p, TRUST)["integration_sha256"],
        before["integration_sha256"]
    );
    fs::write(p.join(".agc/mocks/calendar.json"), "[]").unwrap();
    assert_ne!(
        ok(p, TRUST)["integration_sha256"],
        before["integration_sha256"]
    );
    let out = agc(p)
        .args(EVAL)
        .env(
            "AGC_TRUSTED_TARGET_SHA256",
            before["integration_sha256"].as_str().unwrap(),
        )
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("Untrusted"));
    let fixture = p.join(".agc/fixtures/calendar.yaml");
    let original = fs::read_to_string(&fixture).unwrap();
    fs::write(
        &fixture,
        original.replace(
            "      messages:",
            "      env_overrides: {PATH: override}\n      messages:",
        ),
    )
    .unwrap();
    reject(p, EVAL, "environment overrides");
    reject(
        p,
        &["eval", "--target", "local", "--model", "mock"],
        "cannot be used",
    );
}
#[test]
fn only_literal_loopback_is_accepted() {
    let d = tempfile::tempdir().unwrap();
    for url in [
        "https://example.org",
        "http://localhost",
        "http://127.1",
        "http://127.0.0.1/?token=a",
        "http://x@127.0.0.1",
    ] {
        reject(
            d.path(),
            &["init", "--framework", "http", "--entry", url, "--yes"],
            "literal loopback",
        )
    }
}
#[cfg(unix)]
#[test]
fn symlinked_directory_cannot_redirect_writes() {
    let d = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join(".agc")).unwrap();
    reject(
        d.path(),
        &[
            "init",
            "--framework",
            "http",
            "--entry",
            "http://127.0.0.1:41793/agent",
            "--yes",
        ],
        "symlink",
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0)
}

#[test]
fn python_inspection_binds_runtime_dependencies_adapter_and_target_without_executing() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    ok(
        p,
        &["init", "--starter", "--framework", "langgraph", "--yes"],
    );
    fs::create_dir_all(p.join(".venv/bin")).unwrap();
    fs::create_dir_all(p.join(".venv/lib")).unwrap();
    fs::write(
        p.join(".venv/pyvenv.cfg"),
        "include-system-site-packages = false\n",
    )
    .unwrap();
    fs::write(p.join(".venv/bin/python"), "fake runtime").unwrap();
    fs::write(p.join(".venv/lib/sdk.py"), "fake sdk").unwrap();
    let baseline = ok(p, TRUST);
    for file in [
        ".venv/bin/python",
        ".venv/lib/sdk.py",
        ".agc/adapters/langgraph.py",
        "requirements.txt",
        ".agc/project.toml",
    ] {
        let path = p.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let changed = if file.ends_with("toml") {
            original.replace("agent:graph", "agent:other")
        } else {
            format!("{original}\n# change")
        };
        fs::write(&path, changed).unwrap();
        assert_ne!(
            ok(p, TRUST)["integration_sha256"],
            baseline["integration_sha256"],
            "{file}"
        );
        let result = agc(p)
            .args(EVAL)
            .env(
                "AGC_TRUSTED_TARGET_SHA256",
                baseline["integration_sha256"].as_str().unwrap(),
            )
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("Untrusted"),
            "{file} {result:?}"
        );
        fs::write(path, original).unwrap();
    }
}

#[test]
fn parcel_desk_discovery_keeps_the_skill_separate_from_the_graph() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let skill = p.join("parcel-review");
    fs::create_dir_all(skill.join("fixtures/parcel-review")).unwrap();
    fs::create_dir(skill.join("mocks")).unwrap();
    fs::create_dir(p.join("agent")).unwrap();
    fs::write(
        p.join("agent/agent.py"),
        "from langgraph.graph import StateGraph\ngraph = builder.compile()\n",
    )
    .unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: parcel-review\n---\nInstructions",
    )
    .unwrap();
    for file in [
        "fixtures/parcel-review/cases.yaml",
        "fixtures/parcel-review/prompt.md",
        "mocks/responses.json",
    ] {
        fs::write(skill.join(file), "").unwrap();
    }
    let list = ok(p, &["init", "--list"]);
    assert_eq!(list["candidates"][0]["entry"], "agent.agent:graph");
    assert_eq!(list["skills"][0]["name"], "parcel-review");
    assert_eq!(
        list["skills"][0]["suites"][0],
        "parcel-review/fixtures/parcel-review/cases.yaml"
    );
    assert_eq!(list["has_suite"], true);
    reject(p, &["init", "--yes"], "--skill");
    assert_eq!(
        ok(p, &["init", "--skill", "parcel-review", "--dry-run"])["skill"],
        list["skills"][0]
    );
    assert_eq!(
        ok(p, &["init", "--agent", "graph", "--dry-run"])["entry"],
        "agent.agent:graph"
    );
    let direct = ok(&skill, &["init", "--skill", "parcel-review"]);
    assert_eq!(direct["skill"]["instructions"], "SKILL.md");
    assert_eq!(
        direct["skill"]["prompt"],
        "fixtures/parcel-review/prompt.md"
    );
    assert_eq!(direct["skill"]["mocks"], "mocks/responses.json");
    assert!(!p.join(".agc").exists() && !skill.join(".agc").exists());
}

#[test]
fn standalone_skills_are_scoped_and_missing_metadata_is_reported() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::create_dir_all(p.join("one/fixtures")).unwrap();
    fs::create_dir(p.join("two")).unwrap();
    fs::write(p.join("one/SKILL.md"), "---\nname: 'review'\n---\n").unwrap();
    fs::write(p.join("one/fixtures/cases.yml"), "").unwrap();
    fs::write(p.join("two/SKILL.md"), "---\nname: [\n---").unwrap();
    let list = ok(p, &["init", "--list", "--json"]);
    assert_eq!(list["skills"].as_array().unwrap().len(), 2);
    assert_eq!(list["skills"][0]["name"], "review");
    assert_eq!(list["skills"][0]["suites"][0], "one/fixtures/cases.yml");
    let second = ok(p, &["init", "--skill", "two", "--yes"]);
    assert!(second["skill"]["warning"].is_string());
    assert_eq!(second["skill"]["suites"], serde_json::json!([]));
    reject(p, &["init", "--skill", "missing"], "No standalone skill");
    fs::remove_file(p.join("one/SKILL.md")).unwrap();
    reject(&p.join("one"), &["init", "--dry-run"], "fixtures/cases.yml");
}

#[test]
fn scan_reports_hyphenated_project_without_importing_it_from_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("agents/parcel-desk");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("agent.py"),
        "from langgraph.graph import StateGraph\ngraph = builder.compile()\n",
    )
    .unwrap();
    let scan = ok(root, &["scan"]);
    assert_eq!(scan["candidates"][0]["directory"], "agents/parcel-desk");
    assert_eq!(scan["candidates"][0]["entry"], "agent:graph");
    reject(root, &["init", "--yes"], "agc scan");
    assert!(!root.join(".agc").exists());
    assert_eq!(
        ok(root, &["init", "agents/parcel-desk", "--dry-run"])["entry"],
        "agent:graph"
    );
}

#[test]
fn scan_uses_the_requested_root_and_mixed_subjects_require_selection() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let app = root.join("desk");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("SKILL.md"), "---\nname: parcel\n---\nReview").unwrap();
    fs::write(
        app.join("agent.py"),
        "open('executed', 'w').close()\nfrom agents import Agent\na = Agent()\n",
    )
    .unwrap();
    reject(root, &["init", "desk", "--yes"], "Multiple subjects");
    assert!(!app.join(".agc").exists());
    ok(root, &["init", "desk", "--skill", "SKILL.md", "--yes"]);
    let prompt = root.join("plain");
    fs::create_dir(&prompt).unwrap();
    fs::write(prompt.join("prompt.md"), "Instructions").unwrap();
    ok(root, &["init", "plain", "--yes"]);
    assert_eq!(
        ok(root, &["scan"])["initialized"],
        serde_json::json!(["desk", "plain"])
    );
    assert_eq!(
        ok(root, &["scan", "desk"])["initialized"],
        serde_json::json!(["."])
    );
    assert!(!app.join("executed").exists() && !root.join(".agc").exists());
}
