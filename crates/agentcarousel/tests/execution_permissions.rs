//! Exercise the host permission boundary without running any project code.
#![cfg(unix)]

use agentcarousel::runtime::permissions::{
    ExecutionPlan, ExecutionReviewer, ExecutionScope, ExecutionSpec, ExecutionTrust,
    PermissionError, UserDecision,
};
use serde_json::{json, Value};
use std::{fs, os::unix::fs::symlink, path::Path};
use tempfile::{tempdir, TempDir};

fn project() -> TempDir {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("scripts")).unwrap();
    for path in ["scripts/task.py", "scripts/other.py"] {
        fs::write(root.join(path), b"pass\n").unwrap();
    }
    for path in ["state.dat", "copy.dat"] {
        fs::write(root.join(path), b"\x00\xffab").unwrap();
    }
    fs::write(root.join("result.txt"), "host only").unwrap();
    dir
}

fn proposal() -> Value {
    json!({
        "scope": {"target": "sample-app", "tool": "run_task", "arguments": {"count": 2}},
        "entry": {"kind": "skill_script", "path": "scripts/task.py"},
        "argv": ["--count", "2"],
        "files": [
            {"path": "scripts/task.py", "access": "read"},
            {"path": "scripts/other.py", "access": "read"},
            {"path": "state.dat", "access": "modify"},
            {"path": "result.txt", "access": "create"}
        ],
        "image": format!("example/runner@sha256:{}", "a".repeat(64)),
        "limits": {
            "cpu_millis_per_second": 500, "memory_bytes": 134217728, "processes": 32,
            "storage_bytes": 8388608, "output_bytes": 4096, "timeout_ms": 5000
        }
    })
}

fn spec(value: Value) -> ExecutionSpec {
    serde_json::from_value(value).unwrap()
}

// The host supplies this separate decision. No data in the project can set it.
struct Reviewer(UserDecision);

impl ExecutionReviewer for Reviewer {
    fn review_execution(&mut self, plan: &ExecutionPlan) -> UserDecision {
        assert!(!plan.inputs().is_empty());
        std::mem::replace(&mut self.0, UserDecision::Decline)
    }
}

fn approved(root: &Path, spec: &ExecutionSpec) -> ExecutionTrust {
    let plan = ExecutionPlan::capture(root, spec.clone()).unwrap();
    let mut trust = ExecutionTrust::default();
    trust
        .review(&plan, &mut Reviewer(UserDecision::Approve))
        .unwrap();
    trust
}

#[test]
fn only_separate_user_review_can_grant_execution() {
    let dir = project();
    let root = dir.path();
    let candidate = spec(proposal());
    let plan = ExecutionPlan::capture(root, candidate.clone()).unwrap();
    let mut forged = proposal();
    forged["approved"] = json!(true);
    forged["approval"] = json!(plan.local_binding());
    assert!(serde_json::from_value::<ExecutionSpec>(forged.clone()).is_err());
    fs::create_dir(root.join(".agc")).unwrap();
    fs::write(root.join(".agc/approval.json"), forged.to_string()).unwrap();
    let mut message = proposal()["scope"].clone();
    message["approved"] = json!(true);
    assert!(serde_json::from_value::<ExecutionScope>(message).is_err());

    let mut trust = ExecutionTrust::default();
    let dispatch = |trust: &mut ExecutionTrust| {
        trust
            .authorize(root, candidate.clone(), &candidate.scope)
            .err()
    };
    assert_eq!(
        dispatch(&mut trust),
        Some(PermissionError::ApprovalRequired)
    );
    let mut host = Reviewer(UserDecision::Approve);
    trust.review(&plan, &mut host).unwrap();
    assert_eq!(dispatch(&mut trust), None);
    assert_eq!(
        trust.review(&plan, &mut host),
        Err(PermissionError::ApprovalRequired)
    );
    assert_eq!(
        dispatch(&mut trust),
        Some(PermissionError::ApprovalRequired)
    );
    trust = approved(root, &candidate);
    trust.revoke();
    assert_eq!(
        dispatch(&mut trust),
        Some(PermissionError::ApprovalRequired)
    );
}

#[test]
fn approved_dispatch_contains_only_reviewed_bytes() {
    let dir = project();
    let root = dir.path();
    for entry in [
        proposal()["entry"].clone(),
        json!({"kind":"google_adk", "path":"scripts/task.py", "symbol":"root_agent"}),
        json!({"kind":"local_http", "path":"scripts/task.py", "port":8000, "route":"/agent"}),
    ] {
        let mut raw = proposal();
        raw["entry"] = entry;
        let candidate = spec(raw);
        let mut trust = approved(root, &candidate);
        let dispatch = trust
            .authorize(root, candidate.clone(), &candidate.scope)
            .unwrap();
        let snapshot = dispatch.plan();
        assert_eq!(snapshot.spec().argv, ["--count", "2"]);
        assert_eq!(snapshot.inputs().len(), 3);
        assert_eq!(snapshot.inputs()[2].path, "state.dat");
        assert_eq!(
            snapshot.inputs()[2].sha256,
            "sha256:e4cd5227505b895076a955c0c49e751cc6ed42c1764b4253824d595a57da4441"
        );
        assert_eq!(snapshot.files().len(), 3);
        assert!(!snapshot.files().contains_key("result.txt"));
        assert!(!snapshot.files().contains_key("copy.dat"));
        fs::write(root.join("state.dat"), b"\x00\xffac").unwrap();
        assert_eq!(snapshot.files()["state.dat"], b"\x00\xffab");
        assert_eq!(
            trust
                .authorize(root, candidate.clone(), &candidate.scope)
                .err(),
            Some(PermissionError::Changed)
        );
        fs::write(root.join("state.dat"), b"\x00\xffab").unwrap();
        assert_eq!(
            trust
                .authorize(root, candidate.clone(), &candidate.scope)
                .err(),
            Some(PermissionError::ApprovalRequired)
        );
    }
}

#[test]
fn identical_clone_cannot_inherit_local_approval() {
    let original = project();
    let cloned = project();
    let candidate = spec(proposal());
    let plan = ExecutionPlan::capture(original.path(), candidate.clone()).unwrap();
    let other = ExecutionPlan::capture(cloned.path(), candidate.clone()).unwrap();
    assert_eq!(plan.digest(), other.digest());
    assert_ne!(plan.local_binding(), other.local_binding());
    let mut trust = approved(original.path(), &candidate);
    assert_eq!(
        trust
            .authorize(cloned.path(), candidate.clone(), &candidate.scope)
            .err(),
        Some(PermissionError::Changed)
    );

    // Even reusing the original path must not transfer a grant to a new directory.
    let mut trust = approved(original.path(), &candidate);
    let saved = tempdir().unwrap();
    fs::rename(original.path(), saved.path().join("original")).unwrap();
    fs::rename(cloned.path(), original.path()).unwrap();
    assert_eq!(
        trust
            .authorize(original.path(), candidate.clone(), &candidate.scope)
            .err(),
        Some(PermissionError::Changed)
    );
}

#[test]
fn a_request_cannot_change_the_approved_mapping() {
    let dir = project();
    let root = dir.path();
    let candidate = spec(proposal());
    let mut trust = approved(root, &candidate);
    for (key, value) in [
        ("target", json!("another-app")),
        ("tool", json!("another_tool")),
        ("arguments", json!({})),
        ("arguments", json!({"count": "2"})),
        ("arguments", json!({"count": 3})),
        ("arguments", json!({"count": 2, "extra": true})),
        ("arguments", json!({"count": 2, "approved": true})),
        ("arguments", json!({"count": "2; echo extra"})),
    ] {
        let mut call = proposal()["scope"].clone();
        call[key] = value;
        let request = serde_json::from_value(call).unwrap();
        assert_eq!(
            trust.authorize(root, candidate.clone(), &request).err(),
            Some(PermissionError::OutOfScope),
            "{request:?}"
        );
    }
    assert!(trust
        .authorize(root, candidate.clone(), &candidate.scope)
        .is_ok());
}

#[test]
fn every_authority_change_requires_fresh_review() {
    let dir = project();
    let root = dir.path();
    let candidate = spec(proposal());
    let before = ExecutionPlan::capture(root, candidate.clone()).unwrap();
    for (field, replacement) in [
        ("/scope/target", json!("another-app")),
        ("/scope/tool", json!("other_task")),
        ("/scope/arguments/count", json!(3)),
        ("/entry/path", json!("scripts/other.py")),
        (
            "/entry",
            json!({"kind":"google_adk","path":"scripts/task.py","symbol":"agent"}),
        ),
        ("/argv", json!(["2", "--count"])),
        ("/files/2/path", json!("copy.dat")),
        ("/files/2/access", json!("read")),
        ("/files/3/path", json!("other.txt")),
        ("/limits/cpu_millis_per_second", json!(100)),
        ("/limits/memory_bytes", json!(67108864)),
        ("/limits/processes", json!(16)),
        ("/limits/storage_bytes", json!(4194304)),
        ("/limits/output_bytes", json!(1024)),
        ("/limits/timeout_ms", json!(5001)),
        (
            "/image",
            json!(format!("example/runner@sha256:{}", "b".repeat(64))),
        ),
    ] {
        let mut raw = proposal();
        *raw.pointer_mut(field).unwrap() = replacement;
        let changed = spec(raw);
        let after = ExecutionPlan::capture(root, changed.clone()).unwrap();
        assert_ne!(before.digest(), after.digest(), "{field}");
        let mut trust = approved(root, &candidate);
        assert_eq!(
            trust.authorize(root, changed.clone(), &changed.scope).err(),
            Some(PermissionError::Changed),
            "{field}"
        );
        assert_eq!(
            trust
                .authorize(root, candidate.clone(), &candidate.scope)
                .err(),
            Some(PermissionError::ApprovalRequired),
            "{field}"
        );
        trust
            .review(&after, &mut Reviewer(UserDecision::Approve))
            .unwrap();
        assert!(trust
            .authorize(root, changed.clone(), &changed.scope)
            .is_ok());
    }
}

#[test]
fn application_approval_binds_the_adk_symbol_and_http_endpoint() {
    let dir = project();
    let root = dir.path();
    for (entry, field, value) in [
        (
            json!({"kind":"google_adk","path":"scripts/task.py","symbol":"agent"}),
            "symbol",
            json!("other"),
        ),
        (
            json!({"kind":"local_http","path":"scripts/task.py","port":8000,"route":"/agent"}),
            "port",
            json!(8001),
        ),
        (
            json!({"kind":"local_http","path":"scripts/task.py","port":8000,"route":"/agent"}),
            "route",
            json!("/other"),
        ),
    ] {
        let mut raw = proposal();
        raw["entry"] = entry;
        let mut trust = approved(root, &spec(raw.clone()));
        raw["entry"][field] = value;
        let changed = spec(raw);
        assert_eq!(
            trust.authorize(root, changed.clone(), &changed.scope).err(),
            Some(PermissionError::Changed),
            "{field}"
        );
    }
}

#[test]
fn changing_the_entry_bytes_or_losing_an_input_revokes_approval() {
    let dir = project();
    let root = dir.path();
    let mut raw = proposal();
    raw["scope"]["arguments"] = json!({});
    raw["argv"] = json!([]);
    let candidate = spec(raw);
    let mut trust = approved(root, &candidate);
    let dispatch = |trust: &mut ExecutionTrust| {
        trust
            .authorize(root, candidate.clone(), &candidate.scope)
            .err()
    };
    assert_eq!(dispatch(&mut trust), None);
    let script = root.join("scripts/task.py");
    fs::write(&script, "pass ").unwrap();
    assert_eq!(dispatch(&mut trust), Some(PermissionError::Changed));
    fs::write(&script, "pass\n").unwrap();
    assert_eq!(
        dispatch(&mut trust),
        Some(PermissionError::ApprovalRequired)
    );
    trust = approved(root, &candidate);
    fs::remove_file(&script).unwrap();
    assert_eq!(dispatch(&mut trust), Some(PermissionError::Unavailable));
    fs::write(&script, "pass\n").unwrap();
    assert_eq!(
        dispatch(&mut trust),
        Some(PermissionError::ApprovalRequired)
    );
}

#[test]
fn unsafe_names_and_conflicting_scopes_are_rejected_before_capture() {
    let dir = project();
    for path in [
        "",
        "/tmp/file",
        "C:/file",
        "a\\b",
        "..",
        "a/../b",
        "./file",
        "dir/./file",
        "dir//file",
        "dir/",
        "dir/name.",
        "bad\0name",
        "-option",
        ".agc/trust",
        ".ssh/id_rsa",
        ".env",
        "keys/id_ed25519",
        "config/credentials.json",
        "tls/server.PEM",
        "docker.sock",
        "*.py",
        "state.dat",
        "STATE.DAT",
        "state.dat/file",
        "scripts",
    ] {
        let mut raw = proposal();
        // Apply the same rules to prospective writes even when no host file exists.
        raw["files"][3]["path"] = json!(path);
        assert_eq!(
            ExecutionPlan::capture(dir.path(), spec(raw)).err(),
            Some(PermissionError::Invalid("file scope")),
            "{path:?}"
        );
    }
    for path in [
        "unlisted.py",
        "state.dat",
        "result.txt",
        "../scripts/task.py",
    ] {
        let mut raw = proposal();
        raw["entry"]["path"] = json!(path);
        assert_eq!(
            ExecutionPlan::capture(dir.path(), spec(raw)).err(),
            Some(PermissionError::Invalid("missing read-only entry file"))
        );
    }
}

#[test]
fn links_and_non_regular_inputs_cannot_replace_reviewed_files() {
    let dir = project();
    let root = dir.path();
    let other = project();
    let input = root.join("state.dat");
    let candidate = spec(proposal());
    let mut trust = approved(root, &candidate);
    fs::remove_file(&input).unwrap();
    symlink(other.path().join("state.dat"), &input).unwrap();
    assert_eq!(
        trust
            .authorize(root, candidate.clone(), &candidate.scope)
            .err(),
        Some(PermissionError::Unavailable)
    );
    let rejected = || {
        assert_eq!(
            ExecutionPlan::capture(root, candidate.clone()).err(),
            Some(PermissionError::Unavailable)
        )
    };
    fs::remove_file(&input).unwrap();
    fs::hard_link(other.path().join("state.dat"), &input).unwrap();
    rejected();
    fs::remove_file(&input).unwrap();
    fs::create_dir(&input).unwrap();
    rejected();
    fs::remove_dir(&input).unwrap();
    fs::write(&input, b"\x00\xffab").unwrap();
    fs::rename(root.join("scripts"), root.join("old")).unwrap();
    symlink(other.path().join("scripts"), root.join("scripts")).unwrap();
    rejected();
}

#[test]
fn invalid_images_arguments_entries_and_limits_have_no_grant() {
    let dir = project();
    let invalid = |field: &str, value: Value, reason: &'static str| {
        let mut raw = proposal();
        *raw.pointer_mut(field).unwrap() = value;
        assert_eq!(
            ExecutionPlan::capture(dir.path(), spec(raw)).err(),
            Some(PermissionError::Invalid(reason)),
            "{field}"
        );
    };
    for pin in [
        "runner:latest".into(),
        "runner@sha256:abc".into(),
        format!("runner@sha256:{}", "g".repeat(64)),
        format!("runner:latest@sha256:{}", "1".repeat(64)),
        format!("--flag@sha256:{}", "1".repeat(64)),
        format!("user@host/image@sha256:{}", "1".repeat(64)),
    ] {
        invalid(
            "/image",
            json!(pin),
            "image must be pinned by SHA-256 digest",
        );
    }
    for arg in [
        "",
        "a\0b",
        "two words",
        "../file",
        ";echo",
        "$(command)",
        "*",
    ] {
        invalid("/argv", json!([arg]), "arguments");
    }
    for args in [
        json!(null),
        json!([]),
        json!({"x": {}}),
        json!({"x": "a\nb"}),
        json!({"--exec": 1}),
    ] {
        invalid("/scope/arguments", args, "arguments");
    }
    invalid("/scope/target", json!("other/target"), "target or tool");
    invalid("/scope/tool", json!("tool;"), "target or tool");
    invalid(
        "/entry",
        json!({"kind":"google_adk","path":"scripts/task.py","symbol":"call()"}),
        "entry point",
    );
    invalid(
        "/entry",
        json!({"kind":"local_http","path":"scripts/task.py","port":80,"route":"//host"}),
        "entry point",
    );
    for key in proposal()["limits"].as_object().unwrap().keys() {
        invalid(&format!("/limits/{key}"), json!(0), "resource limits");
        let excessive = match key.as_str() {
            "cpu_millis_per_second" | "processes" => json!(u32::MAX),
            _ => json!(u64::MAX),
        };
        invalid(&format!("/limits/{key}"), excessive, "resource limits");
    }
    invalid("/limits/storage_bytes", json!(13), "input byte limit");
}
