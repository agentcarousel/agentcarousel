//! Exercise compare against synthetic histories, including older records.
use assert_cmd::Command;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::Path;

fn case(id: &str, status: &str) -> Value {
    json!({"case_id":id,"status":status,"trace":{"steps":[]},"metrics":{"total_latency_ms":0}})
}

fn counted(passes: u32, total: u32) -> Value {
    let mut row = case("a", "flaky");
    row["metrics"]["runs_succeeded"] = json!(passes);
    row["metrics"]["runs_attempted"] = json!(total);
    row
}

fn save(dir: &Path, id: &str, cases: &[Value]) {
    let db = Connection::open(dir.join("history.db")).unwrap();
    db.execute(
        "CREATE TABLE IF NOT EXISTS runs (id TEXT PRIMARY KEY, started_at TEXT, run_json TEXT)",
        [],
    )
    .unwrap();
    let count: u32 = db
        .query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))
        .unwrap();
    let time = format!("2026-01-01T00:00:{count:02}Z");
    let passed = cases.iter().filter(|c| c["status"] == "passed").count();
    let failed = cases.iter().filter(|c| c["status"] == "failed").count();
    let rate = passed as f64 / (passed + failed).max(1) as f64;
    let scores: Vec<_> = cases
        .iter()
        .filter_map(|c| c["eval_scores"]["effectiveness_score"].as_f64())
        .collect();
    let mean = (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64);
    let run = json!({
        "id":id, "schema_version":1, "started_at":time, "command":"eval",
        "agentcarousel_version":"0.19.0", "config_hash":"test", "skill_or_agent":"demo",
        "cases":cases, "summary":{"total":cases.len(),"passed":passed,"failed":failed,
            "pass_rate":rate,"mean_effectiveness_score":mean,"mean_latency_ms":0,"overall_status":"pass"}
    });
    db.execute(
        "INSERT INTO runs VALUES (?1,?2,?3)",
        params![id, time, run.to_string()],
    )
    .unwrap();
}

fn compare(dir: &Path, args: &[&str], code: i32) -> Value {
    let result = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("history.db"))
        .args(["compare", "--json"])
        .args(args)
        .assert()
        .code(code);
    let body: Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
    if code <= 1 && args.first() != Some(&"tag") {
        assert_eq!(body["data"]["regression"], code == 1, "{body}");
    }
    body
}

#[test]
fn compare_preserves_each_runs_attempts() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut detailed = counted(1, 3);
    let attempts = ["passed", "passed", "failed"]
        .map(|status| json!({"status":status,"observed_calls":[],"simulated_results":0}));
    detailed["metrics"]["rotations_v1"] = json!({"attempts":attempts,"required":[],"forbidden":[]});
    save(dir, "detailed", &[detailed]);
    save(dir, "counts", &[counted(2, 3)]);
    save(dir, "lower", &[counted(1, 3)]);
    save(dir, "single", &[case("a", "failed")]);
    for baseline in ["detailed", "counts"] {
        for (id, loss) in [("single", 2.0 / 3.0), ("lower", 1.0 / 3.0)] {
            for (a, b, delta, code) in [(baseline, id, -loss, 1), (id, baseline, loss, 0)] {
                let result = compare(dir, &[b, "--baseline", a], code);
                let actual = result["data"]["cases"][0]["pass_rate_delta"]
                    .as_f64()
                    .unwrap();
                assert!((actual - delta).abs() < 1e-6, "{result}");
            }
        }
    }
    for (id, row) in [
        ("unknown", case("a", "flaky")),
        ("invalid", counted(4, 3)),
        ("skipped", case("a", "skipped")),
    ] {
        save(dir, id, &[row]);
        let result = compare(dir, &[id, "--baseline", "counts"], 2);
        assert_eq!(result["error"]["code"], "no_comparable_cases");
    }
}

#[test]
fn compare_uses_complete_counts_when_only_some_attempts_survive() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "base", &[counted(2, 3)]);
    for (id, successes, retained, code) in [
        ("drop", 1, "passed", 1),
        ("same", 2, "failed", 0),
        ("zero", 0, "failed", 1),
    ] {
        let mut row = counted(successes, 3);
        row["metrics"]["rotations_v1"] = json!({"required":[],"forbidden":[],
            "attempts":[{"status":retained,"observed_calls":[],"simulated_results":0}]});
        save(dir, id, &[row]);
        for (a, b, sign, rc) in [("base", id, 1.0, code), (id, "base", -1.0, 0)] {
            let result = compare(dir, &[b, "--baseline", a], rc);
            let case = &result["data"]["cases"][0];
            let expected = sign * (successes as f64 - 2.0) / 3.0;
            assert!((case["pass_rate_delta"].as_f64().unwrap() - expected).abs() < 1e-6);
            if successes == 2 {
                assert!(case["behavior_change"].is_null());
            }
        }
    }
    let mut partial = counted(0, 3);
    partial["metrics"]
        .as_object_mut()
        .unwrap()
        .remove("runs_succeeded");
    save(dir, "partial", &[partial.clone()]);
    compare(dir, &["partial", "--baseline", "base"], 2);
    // A different matched case still supplies useful evidence.
    save(dir, "both", &[counted(2, 3), case("b", "passed")]);
    save(dir, "some", &[partial, case("b", "passed")]);
    let result = compare(dir, &["some", "--baseline", "both"], 0);
    assert_eq!(result["data"]["comparable_cases"], 1);
    assert!(result["data"]["cases"][0]["pass_rate_delta"].is_null());
}

#[test]
fn compare_recomputes_summary_pass_rates_from_the_cases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for id in ["original", "stale"] {
        save(dir, id, &[case("a", "passed")]);
    }
    Connection::open(dir.join("history.db"))
        .unwrap()
        .execute(
            "UPDATE runs SET run_json=json_set(run_json,'$.summary.pass_rate',0) WHERE id='stale'",
            [],
        )
        .unwrap();
    let result = compare(dir, &["stale", "--baseline", "original"], 0);
    assert_eq!(result["data"]["pass_rate_delta"], 0.0);
}

#[test]
fn compare_keeps_case_regressions_when_the_mean_change_is_insignificant() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut rows = ["a", "b", "c", "d", "e"].map(|id| scored(id, 1.0));
    save(dir, "before", &rows);
    rows[4] = scored("e", 0.98);
    rows[4]["status"] = json!("failed");
    save(dir, "after", &rows);
    let result = compare(dir, &["after", "--baseline", "before"], 1);
    let data = &result["data"];
    assert_eq!(data["significant"], false);
    assert_eq!(data["overall_effectiveness_delta"], -0.004);
    assert_eq!(data["cases"][4]["pass_rate_delta"], -1.0);
    assert_eq!(data["cases"][4]["regression"], true);
}

#[test]
fn compare_checks_rates_over_the_same_cases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "mixed", &[case("b", "passed"), counted(0, 3)]);
    save(dir, "failed", &[case("b", "passed"), case("a", "failed")]);
    let diff = compare(dir, &["failed", "--baseline", "mixed"], 0);
    assert_eq!(diff["data"]["pass_rate_delta"], -0.5);
    assert!(diff["data"]["comparability_warnings"]
        .to_string()
        .contains("reference only"));

    save(dir, "perfect", &[case("a", "passed")]);
    for (id, passes, code) in [("within", 19, 0), ("outside", 18, 1)] {
        save(dir, id, &[counted(passes, 20)]);
        let diff = compare(dir, &[id, "--baseline", "perfect"], code);
        assert_eq!(diff["data"]["cases"][0]["regression"], code == 1);
    }
}

#[test]
fn compare_rejects_duplicate_ids_in_either_run() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "unique", &[case("a", "passed")]);
    compare(dir, &["unique", "--baseline", "unique"], 0);
    for (id, left, right) in [("first", "passed", "failed"), ("last", "failed", "passed")] {
        save(dir, id, &[case("a", left), case("a", right)]);
        for (a, b) in [(id, id), (id, "unique"), ("unique", id)] {
            let result = compare(dir, &[b, "--baseline", a], 2);
            assert_eq!(result["error"]["code"], "validation_failed");
            assert!(result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Duplicate case ID"));
        }
    }
}

#[test]
fn compare_distinguishes_missing_and_unreadable_history() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("history.db");
    std::fs::write(&path, b"invalid database").unwrap();
    for id in ["current", "--latest"] {
        let body = compare(dir, &[id], 4);
        assert_eq!(body["error"]["code"], "runtime_error");
    }
    std::fs::remove_file(&path).unwrap();
    save(dir, "broken", &[case("a", "passed")]);
    save(dir, "current", &[case("a", "passed")]);
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE runs SET run_json = '{}' WHERE id='broken'", [])
        .unwrap();
    for args in [
        &["broken"][..],
        &["current", "--baseline", "broken"],
        &["--latest"],
    ] {
        let body = compare(dir, args, 4);
        assert_eq!(body["error"]["code"], "runtime_error");
    }
    for args in [&["absent"][..], &["current", "--baseline", "absent"]] {
        let body = compare(dir, args, 5);
        assert_eq!(body["error"]["code"], "run_not_found");
    }
    db.execute("UPDATE runs SET run_json = '{}'", []).unwrap();
    compare(dir, &["--latest"], 4);
}

#[test]
fn compare_resolves_exact_ids_and_tags_before_unique_prefixes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "run-base", &[case("a", "passed")]);
    let tagged = compare(dir, &["tag", "run-", "--name", "stable"], 0);
    assert_eq!(tagged["data"]["run_id"], "run-base");
    for id in ["run-other", "stable-candidate"] {
        save(dir, id, &[case("a", "failed")]);
    }
    compare(dir, &["run-", "--baseline", "run-base"], 2);
    compare(dir, &["--latest", "--baseline", "run-"], 2);
    for (id, code) in [("run-", 2), ("missing", 5), ("run_%", 5)] {
        compare(dir, &["tag", id, "--name", "stable"], code);
    }
    // A broken project index must also leave the existing SQLite tag intact.
    let index = dir.join(".agc/evidence/run-other");
    std::fs::create_dir_all(&index).unwrap();
    std::fs::write(index.join("index.json"), "{}").unwrap();
    compare(dir, &["tag", "run-other", "--name", "stable"], 4);
    for spec in ["stable", "run-b", "run-base"] {
        let result = compare(dir, &["--latest", "--baseline", spec], 1);
        assert_eq!(result["data"]["baseline_run_id"], "run-base");
    }
    save(dir, "stable", &[case("a", "failed")]);
    let conflict = compare(dir, &["--latest", "--baseline", "stable"], 2);
    assert_eq!(conflict["error"]["code"], "ambiguous_run");
    let tagged = compare(dir, &["stable", "--baseline-tag", "stable"], 1);
    assert_eq!(tagged["data"]["baseline_run_id"], "run-base");
    compare(dir, &["run-base", "--baseline-tag", "run-base"], 5);
    compare(dir, &["stable", "--baseline", "stab"], 2);
    compare(dir, &["run-base", "--baseline", "run-base"], 0);
    compare(dir, &["run-base", "--baseline-tag", "stable"], 0);
}

#[test]
fn compare_never_follows_a_deleted_tag_target_as_a_prefix() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "old", &[case("a", "passed")]);
    compare(dir, &["tag", "old", "--name", "prod"], 0);
    save(dir, "old-new", &[case("a", "failed")]);
    Connection::open(dir.join("history.db"))
        .unwrap()
        .execute("DELETE FROM runs WHERE id='old'", [])
        .unwrap();
    compare(dir, &["--latest", "--baseline", "prod"], 5);
}

#[test]
fn compare_validates_limits_before_looking_up_runs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for number in ["nan", "inf", "-inf", "-0.01", "1.1", "1.00000001"] {
        for arg in ["threshold", "significance"] {
            let body = compare(dir, &["--latest", &format!("--{arg}={number}")], 2);
            assert_eq!(body["error"]["code"], "invalid_args");
        }
    }
    assert!(!dir.join("history.db").exists());
    std::fs::create_dir(dir.join(".agc")).unwrap();
    std::fs::write(dir.join("SKILL.md"), "Test project").unwrap();
    std::fs::write(
        dir.join(".agc/project.toml"),
        "version = 1\ninstructions = 'SKILL.md'\n",
    )
    .unwrap();
    let config = dir.join("agentcarousel.toml");
    for number in ["nan", "inf", "-0.01", "1.1", "1.00000001"] {
        std::fs::write(
            &config,
            format!("[report]\nregression_threshold = {number}\n"),
        )
        .unwrap();
        let body = compare(dir, &["--latest"], 3);
        assert_eq!(body["error"]["code"], "config_error");
        Command::cargo_bin("agc")
            .unwrap()
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir)
            .args(["carousel", "--offline", "--suite", "fixtures", "--json"])
            .assert()
            .code(3);
    }
    save(dir, "before", &[case("a", "passed")]);
    save(dir, "after", &[case("a", "failed")]);
    for (number, code) in [("0.0", 1), ("1.0", 0)] {
        std::fs::write(
            &config,
            format!("[report]\nregression_threshold = {number}\n"),
        )
        .unwrap();
        compare(dir, &["after", "--baseline", "before"], code);
        compare(
            dir,
            &["after", "--baseline", "before", "--threshold", number],
            code,
        );
    }
}

fn scored(id: &str, score: f64) -> Value {
    let passed = score >= 0.8;
    let mut result = case(id, if passed { "passed" } else { "failed" });
    result["eval_scores"] = json!({
        "effectiveness_score":score, "rubric_scores":[], "evaluator":"rules", "passed":passed
    });
    result
}

#[test]
fn compare_uses_only_matched_scores_for_effectiveness() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "all", &[scored("a", 0.5), scored("b", 1.0)]);
    for (id, value, code) in [("same", 0.5, 0), ("worse", 0.25, 1)] {
        save(dir, id, &[scored("a", value), case("b", "skipped")]);
        let result = compare(dir, &[id, "--baseline", "all"], code);
        let data = &result["data"];
        assert_eq!(data["samples_baseline"], json!([0.5]));
        assert_eq!(data["samples_current"], json!([value]));
        assert_eq!(data["overall_effectiveness_delta"], value - 0.5);
        assert_eq!(data["baseline_mean_effectiveness"], 0.75);
        assert_eq!(data["current_mean_effectiveness"], value);
    }
    save(dir, "other", &[scored("c", 0.0)]);
    let result = compare(dir, &["other", "--baseline", "all"], 2);
    assert_eq!(result["ok"], false);
    assert_eq!(result["error"]["code"], "no_comparable_cases");
    assert!(result["error"]["message"]
        .as_str()
        .unwrap()
        .contains("other"));
    save(
        dir,
        "score-only",
        &[{
            let mut row = scored("a", 0.5);
            row["status"] = json!("flaky");
            row
        }],
    );
    let result = compare(dir, &["score-only", "--baseline", "all"], 0);
    assert_eq!(result["data"]["comparable_cases"], 1);
    assert_eq!(result["data"]["cases"][0]["delta"], 0.0);
    assert!(result["data"]["cases"][0]["pass_rate_delta"].is_null());
}

#[test]
fn compare_honors_decimal_boundaries_without_masking_small_losses() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    save(dir, "perfect", &[scored("a", 1.0)]);
    for (id, score, code) in [
        ("above", 0.951, 0),
        ("limit", 0.95, 0),
        ("below", 0.949, 1),
        ("just-below", 0.94999994, 1),
    ] {
        save(dir, id, &[scored("a", score)]);
        let result = compare(dir, &[id, "--baseline", "perfect"], code);
        let data = &result["data"];
        assert_eq!(data["cases"][0]["regression"], code == 1);
        assert_eq!(
            data["overall_effectiveness_delta"],
            data["cases"][0]["delta"]
        );
        if id == "limit" {
            assert_eq!(
                -data["overall_effectiveness_delta"].as_f64().unwrap(),
                data["threshold"]
            );
        }
    }
    save(dir, "tiny", &[scored("a", 0.99999994)]);
    compare(
        dir,
        &[
            "limit",
            "--baseline",
            "perfect",
            "--threshold",
            "0.0499999999",
        ],
        1,
    );
    compare(
        dir,
        &["tiny", "--baseline", "perfect", "--threshold", "0"],
        1,
    );
    compare(dir, &["tiny", "--baseline", "tiny", "--threshold", "0"], 0);
}

#[test]
fn compare_breaks_timestamp_ties_in_history_order() {
    for (older, immediate, expected) in [("failed", "passed", 1), ("passed", "failed", 0)] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        save(dir, "older", &[case("a", older)]);
        save(dir, "immediate", &[case("a", immediate)]);
        save(dir, "current", &[case("a", "failed")]);
        let db = Connection::open(dir.join("history.db")).unwrap();
        db.execute("UPDATE runs SET started_at=(SELECT started_at FROM runs WHERE id='current') WHERE id='immediate'", []).unwrap();
        for args in [&[][..], &["--latest"], &["current"]] {
            let result = compare(dir, args, expected);
            assert_eq!(result["data"]["baseline_run_id"], "immediate");
            assert_eq!(result["data"]["current_run_id"], "current");
        }
        let previous = compare(dir, &["immediate"], 1 - expected);
        assert_eq!(previous["data"]["baseline_run_id"], "older");
    }
}

#[test]
fn compare_keeps_the_finer_scores_decimal_places() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (id, value) in [
        ("full", 1.0),
        ("small", 0.051),
        ("limit", 0.001),
        ("below", 0.000999999),
        ("tiny", 0.000000001),
    ] {
        let mut row = scored("a", value);
        row["status"] = json!("passed");
        save(dir, id, &[row]);
    }
    compare(dir, &["limit", "--baseline", "small"], 0);
    let drop = compare(dir, &["below", "--baseline", "small"], 1);
    assert_eq!(drop["data"]["cases"][0]["delta"], -0.050000001);
    let boundary = compare(
        dir,
        &["tiny", "--baseline", "full", "--threshold", "0.999999999"],
        0,
    );
    assert_eq!(
        boundary["data"]["overall_effectiveness_delta"],
        -0.999999999
    );
    for (id, value) in [("before", 1.0), ("after", 0.95)] {
        save(dir, id, &["a", "b", "c"].map(|key| scored(key, value)));
    }
    let same = compare(dir, &["after", "--baseline", "before"], 0);
    assert_eq!(same["data"]["overall_effectiveness_delta"], -0.05);
}

#[test]
fn compare_finds_the_previous_matching_skill_beyond_unrelated_runs() {
    for gap in [20, 21] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        compare(dir, &[], 5);
        save(dir, "base", &[case("a", "passed")]);
        for i in 0..gap {
            save(dir, &format!("other-{i}"), &[case("a", "failed")]);
        }
        save(dir, "current", &[case("a", "failed")]);
        let db = Connection::open(dir.join("history.db")).unwrap();
        db.execute("UPDATE runs SET run_json=json_set(run_json,'$.skill_or_agent','other') WHERE id LIKE 'other-%'",[]).unwrap();
        for args in [&[][..], &["--latest"], &["current"]] {
            let result = compare(dir, args, 1);
            assert_eq!(result["data"]["current_run_id"], "current");
            assert_eq!(result["data"]["baseline_run_id"], "base");
        }
        db.execute("DELETE FROM runs WHERE id='base'", []).unwrap();
        let missing = compare(dir, &["current"], 5);
        assert_eq!(missing["error"]["code"], "no_baseline");
    }
}

#[test]
fn compare_fails_when_an_unscored_test_stops_passing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    save(dir, "passing", &[case("demo/check", "passed")]);
    save(dir, "failing", &[case("demo/check", "failed")]);
    compare(dir, &["tag", "passing", "--name", "reference"], 0);
    let result = compare(dir, &["--latest", "--baseline", "reference"], 1);
    let data = &result["data"];
    assert_eq!(result["ok"], true);
    assert_eq!(data["pass_rate_delta"], -1.0);
    assert_eq!(data["regression"], true);
    assert_eq!(data["cases"][0]["regression"], true);
    assert_eq!(data["cases"][0]["pass_rate_delta"], -1.0);
    assert!(data["overall_effectiveness_delta"].is_null());
    assert!(data["cases"][0]["delta"].is_null());
    assert_eq!(data["samples_current"], json!([]));
    assert!(data["p_value"].is_null());

    for id in ["passing", "failing"] {
        let result = compare(dir, &[id, "--baseline", "failing"], 0);
        assert_eq!(result["data"]["regression"], false);
    }
    let at_limit = compare(
        dir,
        &["failing", "--baseline", "passing", "--threshold", "1"],
        0,
    );
    assert_eq!(at_limit["data"]["regression"], false);
}

#[cfg(feature = "dashboard")]
#[test]
fn dashboard_uses_project_gate() {
    use std::{net::TcpListener, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    save(root, "start", &[counted(5, 5)]);
    save(root, "end", &[counted(1, 5)]);
    save(root, "other", &[case("z", "passed")]);
    compare(root, &["tag", "start", "--name", "reference"], 0);
    std::fs::write(
        root.join("agentcarousel.toml"),
        "[report]\nregression_threshold = 0.2\n",
    )
    .unwrap();
    let expected = compare(root, &["end", "--baseline", "reference"], 1);
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env("HOME", root)
        .env("AGENTCAROUSEL_HISTORY_DB", root.join("history.db"))
        .args(["dashboard", "--port", &addr.port().to_string()])
        .spawn()
        .unwrap();
    use agentcarousel::core::tls::{blocking_client_builder, Policy};
    let client = blocking_client_builder(Policy::RequirePq)
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let get = |id: &str| {
        client
            .get(format!("http://{addr}/api/compare?a=reference&b={id}"))
            .send()
    };
    let mut result = get("end");
    for _ in 0..80 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        result = get("end");
    }
    let disjoint = get("other");
    let _ = child.kill();
    child.wait().unwrap();
    assert_eq!(result.unwrap().json::<Value>().unwrap(), expected["data"]);
    assert_eq!(disjoint.unwrap().status().as_u16(), 422);
}

fn history_cli(dir: &Path, args: &[&str], code: i32) -> Value {
    let result = Command::cargo_bin("agc")
        .unwrap()
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("AGENTCAROUSEL_WORKLOAD", "synthetic")
        .env("AGENTCAROUSEL_HISTORY_DB", dir.join("history.db"))
        .args(args)
        .arg("--json")
        .assert()
        .code(code);
    let output = result.get_output();
    assert!(!output.stdout.contains(&27) && !output.stderr.contains(&27));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn history_window_rejects_damage_before_filtering() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::create_dir_all(dir.join("fixtures/demo")).unwrap();
    std::fs::write(
        dir.join("fixtures/demo/cases.yaml"),
        "schema_version: 1
skill_or_agent: demo
cases:
- id: demo/check
  input:
    messages:
    - role: user
      content: hello
  expected:
    output:
    - kind: equals
      value: done
",
    )
    .unwrap();
    let commands: &[&[&str]] = &[
        &["metrics"],
        &["metrics", "--skill", "demo"],
        &["compliance", "report", "--all-models", "--skill", "demo"],
        &["compliance", "gaps", "--all-models"],
    ];
    for args in commands {
        let empty = history_cli(dir, args, 0);
        assert_eq!(empty["ok"], true);
        if args[0] == "metrics" {
            assert_eq!(empty["data"]["analysis_window_runs"], 0);
        }
    }
    save(dir, "older", &[case("a", "passed")]);
    save(dir, "candidate", &[case("a", "passed")]);
    save(dir, "newer", &[case("a", "failed")]);
    let db = Connection::open(dir.join("history.db")).unwrap();
    db.execute("UPDATE runs SET run_json=json_set(run_json,'$.skill_or_agent','other') WHERE id='candidate'",[]).unwrap();
    for (args, expected) in [(commands[0], 3), (commands[1], 2)] {
        assert_eq!(
            history_cli(dir, args, 0)["data"]["analysis_window_runs"],
            expected
        );
    }
    let original: String = db
        .query_row("SELECT run_json FROM runs WHERE id='candidate'", [], |r| {
            r.get(0)
        })
        .unwrap();
    for (expression, reason) in [
        (
            "json_set(?1,'$.id','private-other-id')",
            "conflicting run ID",
        ),
        ("CAST(?1 AS BLOB)", "storage type"),
        ("substr(?1,1,4)", "Invalid run JSON"),
        ("json_remove(?1,'$.summary')", "Invalid run JSON"),
    ] {
        db.execute(
            &format!("UPDATE runs SET run_json={expression} WHERE id='candidate'"),
            [&original],
        )
        .unwrap();
        let snapshot = || {
            db.query_row(
                "SELECT typeof(run_json),hex(run_json) FROM runs WHERE id='candidate'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .unwrap()
        };
        let before = snapshot();
        for args in commands {
            let error = history_cli(dir, args, 4);
            assert_eq!(error["error"]["code"], "history_error");
            assert!(
                error["error"]["message"].as_str().unwrap().contains(reason),
                "{error}"
            );
            assert!(error.get("data").is_none());
            assert!(!error.to_string().contains("private-other-id"));
        }
        let limited = history_cli(dir, &["metrics", "--skill", "demo", "--limit", "1"], 0);
        assert_eq!(limited["data"]["analysis_window_runs"], 1);
        assert_eq!(snapshot(), before);
    }
}
