//! Exercise the local views in isolated CLI projects without starting a target.
use agentcarousel::{
    cli::developer::*,
    core::{CaseStatus, Run as Stored},
    runtime::permissions::UserDecision,
};
use serde_json::{json, Value};
use std::{fs, num::NonZeroU32 as N, path::Path, process::Command};

fn n(i: u32) -> N {
    N::new(i).unwrap()
}
fn greeting() -> Definition {
    serde_json::from_value(json!({
        "name":"Greet by name","setup":"loadSkill",
        "messages":[{"role":"user","content":"Say hello to Neema."}],
        "fixtures":{},"assertions":[{"reply":"Hello, Neema!"}]
    }))
    .unwrap()
}
fn test(definition: Definition) -> Test {
    Test::new(
        TestId::new("hello").unwrap(),
        TestRevision::new("x1").unwrap(),
        n(1),
        b"source",
        definition,
    )
    .unwrap()
}

#[test]
fn definitions_and_history() {
    for binding in [
        json!({"kind":"agent","adapter":"a1"}),
        json!({"kind":"skill","host":"h1"}),
        json!({"kind":"system","composition":"c1"}),
    ] {
        let typed: Binding = serde_json::from_value(binding.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), binding);
    }
    for mixed in [
        json!({"kind":"skill","host":"h","adapter":"a"}),
        json!({"kind":"agent","adapter":"a","composition":"c"}),
        json!({"kind":"agent"}),
    ] {
        assert!(serde_json::from_value::<Binding>(mixed).is_err());
    }
    let original = test(greeting());
    let mut data = serde_json::to_value(original.definition()).unwrap();
    assert_eq!(
        test(serde_json::from_value(data.clone()).unwrap()).pin(),
        original.pin()
    );
    data["grant"] = json!(true);
    assert!(serde_json::from_value::<Definition>(data).is_err());
    let mut blank = greeting();
    blank.assertions.clear();
    assert_eq!(
        Test::new(
            TestId::new("hello").unwrap(),
            TestRevision::new("x1").unwrap(),
            n(1),
            b"",
            blank
        )
        .unwrap_err(),
        Error::Invalid
    );
    let run: Stored =
        serde_json::from_str(include_str!("fixtures/compatibility_018/outcomes.json")).unwrap();
    let saved = serde_json::to_vec(&run).unwrap();
    assert!(!run.cases.is_empty());
    for (view, case) in historical(&run).zip(&run.cases) {
        assert_eq!(view.test, ResultTest::Legacy(&case.case_id));
        assert_eq!(view.status, case.status);
        assert!(view.origin.is_none() && view.trial.is_none());
    }
    assert_eq!(serde_json::to_vec(&run).unwrap(), saved);
}

fn cli(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_agc"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("CI", "1")
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

const RULES: &str = "1\n2\n3\n4\nGreet.\n6\n7\n8\n9";
#[test]
fn isolated_projects() {
    if let Ok(kind) = std::env::var("AGC_TEST_DEVELOPER_CHILD") {
        return project_example(&kind);
    }
    // The project loader uses cwd. Never change the test runner's workspace.
    for kind in ["skill", "untrusted", "agent"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .current_dir(root)
            .env_clear()
            .env("CI", "1")
            .env("HOME", root)
            .env("AGC_TEST_DEVELOPER_CHILD", kind);
        if kind == "skill" {
            fs::write(root.join("SKILL.md"), "Greet.").unwrap();
            cli(root, &["init", "--skill", "SKILL.md", "--yes"]);
        } else {
            cli(root, &["init", "--framework", "http", "--starter", "--yes"]);
            assert!(!root.join("SKILL.md").exists());
        }
        fs::write(root.join("rules.txt"), RULES).unwrap();
        if kind != "skill" {
            let info = cli(root, &["trust", "--target", "local", "--show"]);
            let adapter = info["integration_sha256"].as_str().unwrap();
            child.env("EXAMPLE_ADAPTER", adapter);
            if kind == "agent" {
                child.env("AGC_TRUSTED_TARGET_SHA256", adapter);
            }
        }
        for var in ["TERM", "LANG", "NO_COLOR", "CLICOLOR_FORCE"] {
            if let Some(value) = std::env::var_os(var) {
                child.env(var, value);
            }
        }
        assert!(child
            .args(["--exact", "isolated_projects", "--nocapture"])
            .status()
            .unwrap()
            .success());
    }
}

fn project_example(kind: &str) {
    use sha2::{Digest, Sha256};
    let id = ProjectId::new("desk").unwrap();
    let p = Project::current(id.clone()).unwrap();
    let skill = kind == "skill";
    let mut d = greeting();
    let binding = if skill {
        Binding::Skill {
            host: "host-1".into(),
        }
    } else {
        d.setup = Setup::AgentSession;
        Binding::Agent {
            adapter: std::env::var("EXAMPLE_ADAPTER").unwrap(),
        }
    };
    let target = Target {
        project: id.clone(),
        name: "greeting".into(),
        pin: Revision::new(
            TargetId::new("t").unwrap(),
            TargetRevision::new("t2").unwrap(),
            n(2),
            b"package",
            b"Greet.",
        ),
        binding,
        observations: [(Channel::Reply, Availability::Supported)].into(),
    };
    let suite = Suite {
        project: id,
        name: "greetings".into(),
        pin: Revision::new(
            SuiteId::new("s").unwrap(),
            SuiteRevision::new("s1").unwrap(),
            n(1),
            b"input",
            b"normalized",
        ),
        tests: vec![test(d)],
    };
    let link = Source {
        test: suite.tests[0].pin().revision.clone(),
        target: target.pin.revision.clone(),
        path: "rules.txt".into(),
        digest: Sha256::digest(RULES.as_bytes()).into(),
        line: n(5),
    };
    let targets = std::slice::from_ref(&target);
    let suites = std::slice::from_ref(&suite);
    let links = std::slice::from_ref(&link);
    let select = |ts: &[Target], ss: &[Suite]| p.select(ts, "greeting@2", ss, "greetings@1", links);
    if kind == "untrusted" {
        assert_eq!(select(targets, suites).unwrap_err(), Error::Trust);
        return;
    }
    let selection = select(targets, suites).unwrap();
    let text = selection.preview();
    println!("{text}");
    assert!(
        text.contains("greeting@2")
            && text.contains("greetings@1")
            && text.contains("Hello, Neema!")
    );
    if skill {
        assert!(text.contains("Load the skill"))
    }
    assert!(selection
        .clone()
        .review(Mode::Simulated, n(2), UserDecision::Decline)
        .is_err());
    let approve = || {
        selection
            .clone()
            .review(Mode::Simulated, n(2), UserDecision::Approve)
            .unwrap()
    };
    let run = approve().bind(targets, suites, links).unwrap();
    for (status, origin) in [
        (CaseStatus::Flaky, EvidenceClass::Observed),
        (CaseStatus::Passed, EvidenceClass::Unobserved),
        (CaseStatus::Passed, EvidenceClass::NotTested),
    ] {
        assert_eq!(
            run.result(n(1), n(1), status, origin).unwrap_err(),
            Error::Evidence
        );
    }
    let result = run
        .result(n(1), n(2), CaseStatus::Failed, EvidenceClass::AgentReported)
        .unwrap();
    let machine = serde_json::to_value(result).unwrap();
    assert_eq!(machine["test"], json!({"revision":"x1"}));
    assert_eq!(machine["trial"], json!([1, 2, "simulated"]));
    assert_eq!(machine["origin"], "agent_reported");
    assert!(!machine.to_string().contains("Hello"));
    for (i, j) in [(2, 1), (1, 3)] {
        assert!(run
            .result(n(i), n(j), CaseStatus::Passed, EvidenceClass::Observed)
            .is_err())
    }
    assert_eq!(
        select(&[target.clone(), target.clone()], suites).unwrap_err(),
        Error::Reference
    );
    assert_eq!(
        select(targets, &[suite.clone(), suite.clone()]).unwrap_err(),
        Error::Reference
    );
    let mut foreign = target.clone();
    foreign.project = ProjectId::new("other").unwrap();
    assert_eq!(select(&[foreign], suites).unwrap_err(), Error::Reference);
    let mut changed = target.clone();
    changed.binding = Binding::System {
        composition: "c1".into(),
    };
    assert_eq!(select(&[changed], suites).unwrap_err(), Error::Unsupported);
    let mut moved = link.clone();
    moved.line = n(9);
    assert!(matches!(
        approve().bind(targets, suites, &[moved]),
        Err(Error::Moved { old: 5, new: 9 })
    ));
    assert!(approve().bind(targets, suites, &[]).is_err());
    let mut renamed = target.clone();
    renamed.name = "other".into();
    assert!(approve().bind(&[renamed], suites, links).is_err());
    let mut repacked = target.clone();
    repacked.pin.raw = [7; 32];
    assert!(matches!(
        approve().bind(&[repacked], suites, links),
        Err(Error::Changed)
    ));
    let mut replacement = target.clone();
    replacement.pin.id = TargetId::new("another").unwrap();
    assert!(approve().bind(&[replacement], suites, links).is_err());
    assert_eq!(selection.suite().tests[0].pin(), suite.tests[0].pin());
    let mut tool = greeting();
    tool.name = "Recent delivery delay".into();
    tool.setup = Setup::Unbound;
    tool.assertions = vec![Assertion::Tool("lookup_shipment".into())];
    let mut calls = suite.clone();
    calls.tests = vec![test(tool)];
    assert_eq!(target.availability(Channel::Tools), Availability::Unknown);
    assert!(matches!(
        select(targets, std::slice::from_ref(&calls)),
        Err(Error::Capability { .. })
    ));
    let mut adapter = target.clone();
    for channel in [
        Channel::Tools,
        Channel::Selection,
        Channel::State,
        Channel::Script,
        Channel::Files,
        Channel::Judge,
    ] {
        adapter
            .observations
            .insert(channel, Availability::Unavailable);
    }
    let error = select(std::slice::from_ref(&adapter), std::slice::from_ref(&calls))
        .unwrap_err()
        .to_string();
    assert!(error.contains("replies only") && error.contains("expect.tools.lookup_shipment"));
    adapter
        .observations
        .insert(Channel::Tools, Availability::Supported);
    let adapters = &[adapter];
    let with_tools = &[calls];
    let tools_run = select(adapters, with_tools)
        .unwrap()
        .review(Mode::Simulated, n(1), UserDecision::Approve)
        .unwrap()
        .bind(adapters, with_tools, links)
        .unwrap();
    for origin in [EvidenceClass::AgentReported, EvidenceClass::Simulated] {
        assert_eq!(
            tools_run
                .result(n(1), n(1), CaseStatus::Passed, origin)
                .unwrap_err(),
            Error::Evidence
        );
    }
    assert!(tools_run
        .result(n(1), n(1), CaseStatus::Passed, EvidenceClass::Observed)
        .is_ok());
    let mut silent = target.clone();
    silent.observations.clear();
    assert!(matches!(
        select(&[silent], suites),
        Err(Error::Capability { channel: "response", field, .. }) if field == "expect.response"
    ));
    let mut updated = target.clone();
    updated.pin.version = n(3);
    updated.pin.revision = TargetRevision::new("t3").unwrap();
    let mut rebound = link.clone();
    rebound.target = updated.pin.revision.clone();
    let next = p
        .select(&[updated], "greeting@3", suites, "greetings@1", &[rebound])
        .unwrap();
    assert_eq!(
        next.suite().tests[0].pin(),
        selection.suite().tests[0].pin()
    );
    let mut stale = link.clone();
    stale.digest = [0; 32];
    assert!(matches!(
        p.select(targets, "greeting@2", suites, "greetings@1", &[stale]),
        Err(Error::Changed)
    ));
}
