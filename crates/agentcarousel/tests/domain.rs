//! Cross-consumer contract checks. All examples are synthetic and offline.
use agentcarousel::{
    cli::developer::Mode,
    core::{
        domain::{Event, Lifecycle, State, TrialKey, MAX_TRIALS, VERSION},
        reliability::{Reason, Source},
    },
};
use serde_json::{json, Value};
use std::{fs, num::NonZeroU32, process::Command};

fn document(part: &str) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("agentcarousel.toml"), "invalid [").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(tmp.path())
        .env_clear()
        .env("HOME", tmp.path())
        .args(["robots", "domain", part])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn exported_contract() {
    let contract = document("contract");
    assert_eq!(contract["version"], VERSION);
    assert_eq!(contract["execution"]["localDispatchLimit"], MAX_TRIALS);
    for term in [
        "skill",
        "agent",
        "requirement",
        "test",
        "suite",
        "carousel",
        "evaluation",
        "track",
        "plan",
        "run",
        "trial",
        "attempt",
        "result",
    ] {
        assert!(!contract["definition"][term].as_str().unwrap().is_empty());
    }
    let execution = &contract["execution"];
    assert_eq!(
        execution["sources"],
        json!([Source::Fresh, Source::Recorded, Source::Fixture])
    );
    assert_eq!(
        execution["modes"],
        json!([Mode::Instructions, Mode::Simulated, Mode::Real])
    );
    assert_eq!(
        execution["key"],
        json!(["run", "position", "repetition", "mode"])
    );
    assert_eq!(
        execution["rates"],
        json!({"executionsPassed":["passed","planned"],"testsPassingEveryRepetition":["perfect","selected"]})
    );
    let evidence = &contract["evidence"];
    assert_eq!(evidence["credit"], json!([Reason::Matched]));
    assert_eq!(
        evidence["noCredit"],
        json!([
            Reason::Mismatch,
            Reason::Missing,
            Reason::Unobserved,
            Reason::ReviewRequired,
            Reason::ExecutionFailed,
            Reason::Pending,
            Reason::Skipped,
            Reason::Interrupted,
            Reason::Cancelled
        ])
    );
    for key in [
        "integrityImpliesPass",
        "reviewReplacesOriginal",
        "simulationProvesRealEffect",
    ] {
        assert_eq!(evidence[key], false);
    }
}

#[test]
fn definition_to_observation() {
    use agentcarousel::cli::authoring::{
        assertions::{Capability, Evidence, Outcome},
        read,
    };
    let contract = document("contract");
    let rules = &contract["authoring"];
    let example = &rules["example"];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("suite.json");
    let parse = |suite: &Value| {
        fs::write(&path, suite.to_string()).unwrap();
        read(&path)
    };
    let original = parse(example).unwrap();
    let suite = original.definition();
    assert_eq!(suite["version"], rules["suiteVersion"]);
    assert_eq!(suite["tests"][0]["severity"], rules["defaultSeverity"]);
    let yaml = dir.path().join("suite.yaml");
    fs::write(&yaml, serde_yaml::to_string(example).unwrap()).unwrap();
    assert_eq!(read(&yaml).unwrap().definition(), suite);
    for field in ["requiredTestFields", "generatedRequires"] {
        for key in rules[field].as_array().unwrap() {
            let mut bad = example.clone();
            bad["tests"][0]
                .as_object_mut()
                .unwrap()
                .remove(key.as_str().unwrap());
            assert!(parse(&bad).is_err());
        }
    }
    for (target, setups) in rules["setupByTarget"].as_object().unwrap() {
        for setup in ["unbound", "direct-load", "agent-session", "invalid"] {
            let mut input = example.clone();
            input["tests"][0]["target"] = json!(target);
            input["tests"][0]["setup"] = json!(setup);
            assert_eq!(
                parse(&input).is_ok(),
                setups.as_array().unwrap().contains(&json!(setup))
            );
        }
    }
    for severity in rules["severities"].as_array().unwrap() {
        let mut input = example.clone();
        input["tests"][0]["severity"] = severity.clone();
        assert_eq!(
            parse(&input).unwrap().definition()["tests"][0]["severity"],
            *severity
        );
    }
    assert!(original.prepare(0, &[], None).is_err());
    let plan = original.prepare(0, &[Capability::Response], None).unwrap();
    assert_eq!(
        plan.messages(),
        &[json!({"role":"user","content":example["tests"][0]["input"]})]
    );
    assert_eq!(
        plan.evaluate(&Evidence::default())[0].outcome,
        Outcome::Missing
    );
}

#[test]
fn trial_conformance() {
    let schema = document("schema");
    let validator = jsonschema::options().offline().build(&schema).unwrap();
    let examples = document("examples");
    let cases = examples.as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let input = &case["input"];
        assert!(validator.is_valid(input), "{case}");
        let text = input["key"].to_string();
        let key: TrialKey = serde_json::from_str(&text).unwrap();
        let mut trial =
            Lifecycle::new(key, serde_json::from_value(input["limit"].clone()).unwrap()).unwrap();
        let mut rejected = None;
        for (index, step) in input["events"].as_array().unwrap().iter().enumerate() {
            let event = serde_json::from_value(step["event"].clone()).unwrap();
            let attempt = step["attempt"].as_u64().unwrap() as u32;
            if trial.advance(event, attempt).is_err() {
                rejected = Some(index + 1);
                break;
            }
            assert_eq!(trial.key(), key);
        }
        let mut actual = json!({"state": trial.state(), "attempts":trial.attempts()});
        if let Some(index) = rejected {
            actual["rejectedAt"] = json!(index);
        }
        assert_eq!(actual, case["expected"], "{}", case["name"]);
    }
    for (path, value) in [
        ("/version", json!("2.0.0")),
        ("/key/position", json!(0)),
        ("/key/repetition", json!(4097)),
        ("/key/run", json!(" ")),
        ("/key/mode", json!("unknown")),
        ("/limit", json!(0)),
        ("/events/0/attempt", json!(0)),
        ("/events/0/event", json!("pass")),
    ] {
        let mut bad = cases[0]["input"].clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(!validator.is_valid(&bad), "{path}");
    }
    let mut bad = cases[0]["input"].clone();
    bad["key"]["attempt"] = json!(1);
    assert!(!validator.is_valid(&bad));
    assert!(serde_json::from_str::<TrialKey>(&bad["key"].to_string()).is_err());
}

#[test]
fn transition_matrix() {
    use Event::*;
    use State::*;
    let contract = document("contract");
    let rules = &contract["execution"];
    let matrix = rules["transitions"].as_object().unwrap();
    let paths: [(State, &[Event]); 7] = [
        (Planned, &[]),
        (Running, &[Dispatch]),
        (Retryable, &[Dispatch, Retry]),
        (Interrupted, &[Dispatch, Retry, Dispatch, Retry]),
        (ReviewRequired, &[Refuse]),
        (Cancelled, &[Dispatch, Cancel]),
        (Settled, &[Dispatch, Settle]),
    ];
    assert_eq!(matrix.len(), paths.len());
    for (state, path) in paths {
        let name = serde_json::to_value(state).unwrap();
        let row = matrix[name.as_str().unwrap()].as_object().unwrap();
        let mut allowed = 0;
        for event in [Dispatch, Refuse, Retry, Cancel, Settle] {
            let key: TrialKey =
                serde_json::from_str(r#"{"run":"r","position":1,"repetition":1,"mode":"real"}"#)
                    .unwrap();
            let mut trial = Lifecycle::new(key, NonZeroU32::new(2).unwrap()).unwrap();
            for (i, &prior) in path.iter().enumerate() {
                trial.advance(prior, (i / 2 + 1) as u32).unwrap();
            }
            assert_eq!(trial.state(), state);
            let before = trial.attempts();
            let attempt = before + u32::from(matches!(event, Dispatch | Refuse));
            let action = serde_json::to_value(event).unwrap();
            let target = row.get(action.as_str().unwrap());
            assert!(trial.advance(event, attempt + 1).is_err());
            assert_eq!((trial.state(), trial.attempts()), (state, before));
            let result = trial.advance(event, attempt);
            match target {
                None => {
                    assert!(result.is_err());
                    assert_eq!((trial.state(), trial.attempts()), (state, before));
                }
                Some(to) => {
                    allowed += 1;
                    assert_eq!(json!(result.unwrap()), *to);
                    assert_eq!(trial.attempts(), before + u32::from(event == Dispatch));
                }
            }
        }
        assert_eq!(allowed, row.len());
    }
    assert_eq!(rules["initial"], json!(Planned));
    assert_eq!(rules["retryAtLimit"], json!(Interrupted));
    assert_eq!(rules["nextAttemptEvents"], json!([Dispatch, Refuse]));
    assert_eq!(rules["requiresCurrentAuthority"], json!([Dispatch]));
}
