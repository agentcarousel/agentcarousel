use assert_cmd::Command;
use std::fs;

#[test]
fn test_command_returns_failure_on_bad_output() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture_path = dir.path().join("example-fail.yaml");
    fs::write(
        &fixture_path,
        r#"schema_version: 1
skill_or_agent: example-skill
cases:
  - id: example-skill/positive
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

    wrong_reply(dir.path());
    Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .args([
            "run",
            "--offline",
            fixture_path.to_str().expect("fixture path"),
            "--mock-dir",
            "mocks",
        ])
        .assert()
        .failure()
        .code(1);
}

/// Write a fixture with one case that always fails (its output never contains the
/// expected text), optionally carrying a severity.
fn failing_fixture(dir: &std::path::Path, severity: Option<&str>) -> std::path::PathBuf {
    let severity_line = severity
        .map(|s| format!("    severity: {s}\n"))
        .unwrap_or_default();
    let path = dir.join("severity-fixture.yaml");
    fs::write(
        &path,
        format!(
            r#"schema_version: 1
skill_or_agent: example-skill
cases:
  - id: example-skill/sev
{severity_line}    input:
      messages:
        - role: user
          content: "hello"
    expected:
      output:
        - kind: contains
          value: "does-not-exist"
"#
        ),
    )
    .expect("write fixture");
    wrong_reply(dir);
    path
}

fn wrong_reply(dir: &std::path::Path) {
    fs::create_dir(dir.join("mocks")).unwrap();
    fs::write(
        dir.join("mocks/reply.json"),
        r#"[{"tool":"agent_response","response":"wrong"}]"#,
    )
    .unwrap();
}

#[test]
fn severity_cannot_waive_runtime_errors() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = failing_fixture(dir.path(), Some("P3"));
    fs::write(dir.path().join("mocks/reply.json"), "[]").unwrap();
    agc_test(&fixture, dir.path(), &["--fail-on-severity", "P1"])
        .assert()
        .code(4);
}

fn agc_test(fixture: &std::path::Path, history: &std::path::Path, extra: &[&str]) -> Command {
    let mut cmd = Command::cargo_bin("agc").unwrap();
    cmd.current_dir(history)
        .env("AGENTCAROUSEL_HISTORY_DB", history.join("history.db"))
        .args([
            "run",
            "--offline",
            fixture.to_str().unwrap(),
            "--mock-dir",
            "mocks",
        ])
        .args(extra);
    cmd
}

#[test]
fn fail_on_severity_fails_at_or_above_threshold() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = failing_fixture(dir.path(), Some("P1"));
    agc_test(&fixture, dir.path(), &["--fail-on-severity", "P1"])
        .assert()
        .failure()
        .code(1);
}

#[test]
fn fail_on_severity_passes_when_failures_are_below_threshold() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = failing_fixture(dir.path(), Some("P3"));
    let out = agc_test(&fixture, dir.path(), &["--fail-on-severity", "P1"])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&out.get_output().stderr).to_string();
    assert!(stderr.contains("P3 1"), "{stderr}");
}

#[test]
fn fail_on_severity_counts_unrated_failures_as_failing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = failing_fixture(dir.path(), None);
    let out = agc_test(&fixture, dir.path(), &["--fail-on-severity", "P0"])
        .assert()
        .failure()
        .code(1);
    let stderr = String::from_utf8_lossy(&out.get_output().stderr).to_string();
    assert!(stderr.contains("without severity"), "{stderr}");
}

#[test]
fn without_the_flag_any_failure_still_fails() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = failing_fixture(dir.path(), Some("P3"));
    agc_test(&fixture, dir.path(), &[])
        .assert()
        .failure()
        .code(1);
}

#[test]
fn severity_must_be_uppercase_p0_to_p3() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = failing_fixture(dir.path(), Some("p1"));
    Command::cargo_bin("agc")
        .unwrap()
        .args(["validate", fixture.to_str().unwrap()])
        .assert()
        .failure();
}

#[test]
fn unparseable_local_profile_is_a_config_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    fs::write(
        dir.path().join("agentcarousel.local.toml"),
        "[judge\nmodel = 1\n",
    )
    .unwrap();

    let assert = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir.path())
        .args(["validate", "--json"])
        .assert()
        .failure()
        .code(3);
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    let envelope: serde_json::Value = serde_json::from_str(&stdout).expect("JSON envelope");
    assert_eq!(envelope["error"]["code"], "config_error");
    assert!(envelope["error"]["message"]
        .as_str()
        .unwrap()
        .contains("agentcarousel.local.toml"));
}
