//! The hosted AgentCarousel registry is retired: registry commands have no default URL,
//! fail with a clear message and exit 4, make no network call, and are hidden from help.

use assert_cmd::Command;

const RETIRED: &str = "no longer runs a hosted registry";

/// An `agc` command in an empty temp dir with every registry URL and token variable
/// removed, and proxies pointed at a closed port so any network attempt would fail fast.
fn agc(dir: &std::path::Path) -> Command {
    let mut cmd = Command::cargo_bin("agentcarousel").unwrap();
    cmd.current_dir(dir)
        .env_remove("REGISTRY_API_BASE_URL")
        .env_remove("REGISTRY_URL")
        .env_remove("AGENTCAROUSEL_REGISTRY_URL")
        .env_remove("AGENTCAROUSEL_API_TOKEN")
        .env("HOME", dir)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("NO_COLOR", "1");
    cmd
}

fn combined(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn bundle_pull_without_url_reports_retired_registry() {
    let dir = tempfile::tempdir().unwrap();
    let out = agc(dir.path())
        .args(["bundle", "pull", "demo-1.0.0"])
        .assert()
        .code(4)
        .get_output()
        .clone();
    let text = combined(&out);
    assert!(text.contains(RETIRED), "got: {text}");
    assert!(
        text.contains("agc verify"),
        "should point to agc verify: {text}"
    );
    assert!(
        !dir.path().join("pulled-bundles").exists(),
        "nothing should be written"
    );
}

#[test]
fn trust_check_without_url_never_reports_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let out = agc(dir.path())
        .args(["--json", "trust-check", "demo-1.0.0"])
        .assert()
        .code(4)
        .get_output()
        .clone();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("json output");
    assert_eq!(json["ok"], false, "got: {stdout}");
    assert!(
        json["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains(RETIRED),
        "got: {stdout}"
    );
}

#[test]
fn compare_tag_registry_without_url_reports_retired_registry() {
    let dir = tempfile::tempdir().unwrap();
    let out = agc(dir.path())
        .args(["compare", "tag", "NOSUCHRUN0", "--name", "x", "--registry"])
        .assert()
        .code(2)
        .get_output()
        .clone();
    let text = combined(&out);
    assert!(text.contains(RETIRED), "got: {text}");
}

#[test]
fn help_hides_retired_registry_commands() {
    let dir = tempfile::tempdir().unwrap();
    let out = agc(dir.path())
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .clone();
    let text = String::from_utf8_lossy(&out.stdout);
    for hidden in ["publish", "trust-check"] {
        assert!(
            !text.lines().any(|l| l.trim_start().starts_with(hidden)),
            "`{hidden}` should be hidden from --help:\n{text}"
        );
    }
    assert!(
        !text.contains("registry"),
        "help should not mention a registry:\n{text}"
    );

    let bundle = agc(dir.path())
        .args(["bundle", "--help"])
        .assert()
        .success()
        .get_output()
        .clone();
    let bundle_text = String::from_utf8_lossy(&bundle.stdout);
    assert!(
        !bundle_text
            .lines()
            .any(|l| l.trim_start().starts_with("pull")),
        "`bundle pull` should be hidden:\n{bundle_text}"
    );
}

#[test]
fn hidden_commands_still_parse_for_existing_scripts() {
    let dir = tempfile::tempdir().unwrap();
    agc(dir.path())
        .args(["publish", "--help"])
        .assert()
        .success();
    agc(dir.path())
        .args(["trust-check", "--help"])
        .assert()
        .success();
    agc(dir.path())
        .args(["bundle", "pull", "--help"])
        .assert()
        .success();
}

#[test]
fn doctor_no_longer_checks_registry_token() {
    let dir = tempfile::tempdir().unwrap();
    let out = agc(dir.path()).args(["doctor", "--json"]).output().unwrap();
    let text = combined(&out);
    assert!(
        !text.contains("Registry token"),
        "doctor should not report a registry token:\n{text}"
    );
}
