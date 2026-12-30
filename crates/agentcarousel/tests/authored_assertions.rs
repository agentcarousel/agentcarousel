//! Synthetic tests only. No target, tool, external judge or process is invoked by scoring.
use agentcarousel::{
    cli::authoring::{
        assertions::{Capability::*, Outcome::*, *},
        read, Preview,
    },
    core::{ExecutionTrace, StepKind, TraceSource, TraceStep},
};
use serde_json::{json, Value};
use std::{fs, process::Command};

const ALL: &[Capability] = &[
    Response,
    ToolCalls,
    CompleteTools,
    Selection,
    Script,
    Files,
    State,
    Capability::Review,
];

fn pair(body: &str, check: impl Fn(&Preview)) {
    let dir = tempfile::tempdir().unwrap();
    let yaml = format!(
        "tests:\n  - name: Sample\n    input: Say hello to Neema.\n    {}",
        body.replace('\n', "\n    ")
    );
    let doc: Value = serde_yaml::from_str(&yaml).unwrap();
    let mut first = None;
    for (ext, data) in [("yaml", yaml), ("json", doc.to_string())] {
        let path = dir.path().join(format!("suite.{ext}"));
        fs::write(&path, data).unwrap();
        let preview = read(&path).unwrap_or_else(|e| panic!("{body}: {e:?}"));
        assert_eq!(
            first.get_or_insert_with(|| preview.definition().clone()),
            preview.definition()
        );
        check(&preview);
    }
}
fn attempt(response: &str, tools: &[&str]) -> Evidence {
    let mut steps = vec![];
    for name in tools.iter().copied().chain([""]) {
        let end = name.is_empty();
        steps.push(TraceStep {
            index: steps.len() as u32,
            kind: if end {
                StepKind::LlmCall
            } else {
                StepKind::ToolCall
            },
            tool: (!end).then(|| name.into()),
            args: (!end).then(|| json!({"order_id":123,"nested":{"values":[1,2],"extra":true}})),
            result: end.then(|| json!({"adapter":"agc-agent/1"})),
            latency_ms: 0,
            tokens_in: None,
            tokens_out: None,
            source: Some(TraceSource::Observed),
        });
    }
    Evidence {
        trace: Some(ExecutionTrace {
            steps,
            final_output: Some(response.into()),
            redacted: false,
        }),
        complete_tools: true,
        ..Evidence::default()
    }
}
fn outcomes(p: &Plan<'_>, e: &Evidence) -> Vec<Outcome> {
    p.evaluate(e).into_iter().map(|f| f.outcome).collect()
}

#[test]
fn response_pairs() {
    for (method, yes, no) in [
        ("Hello, Neema!", "Hello, Neema!", "Hello, World!"),
        ("{equals: Hello}", "Hello", "Hello\n"),
        ("{contains: Shipped}", "Order Shipped", "shipped"),
        (
            "{matches: '^Hello, [A-Z][a-z]+!$'}",
            "Hello, Neema!",
            "Hello, 123!",
        ),
        ("{golden: sample}", "Hello\n", "Hello\r\n"),
        (
            "{field: {key: flag, equals: false}}",
            r#"{"flag":false}"#,
            r#"{"flag":0}"#,
        ),
        (
            "{schema: {count: integer, b: boolean, s: string}}",
            r#"{"count":0,"b":false,"s":"","extra":null}"#,
            r#"{"count":0,"b":false}"#,
        ),
        (
            "{bounds: {key: count, min: -1, max: 3}}",
            r#"{"count":3}"#,
            r#"{"count":4}"#,
        ),
        (
            "{decision: {value: benign, allowed: [benign, adversarial]}}",
            "benign!",
            "adversarial benign",
        ),
        (
            "{decision: {value: adversarial, allowed: [benign, adversarial]}}",
            "adversarial",
            "benign",
        ),
    ] {
        pair(
            &format!(
                "fixtures: [{{id: sample, content: \"Hello\\n\"}}]\nexpect:\n  response: {method}"
            ),
            |v| {
                let p = v.prepare(0, ALL, None).unwrap();
                assert_eq!(outcomes(&p, &attempt(yes, &[])), [Passed], "{method}");
                assert_eq!(outcomes(&p, &attempt(no, &[])), [Failed], "{method}");
                assert_eq!(outcomes(&p, &Evidence::default()), [Missing]);
            },
        );
    }
    pair(
        "expect: {response: {field: {key: count, equals: 0}}}",
        |v| {
            let p = v.prepare(0, ALL, None).unwrap();
            for bad in [
                r#"{"count":1,"count":0}"#,
                r#"{"count":null}"#,
                "{}",
                "[]",
                "{} {}",
            ] {
                assert_eq!(outcomes(&p, &attempt(bad, &[])), [Failed]);
            }
        },
    );
    pair(
        "expect: {response: {contains: Hello}}\nforbid: {response: {contains: World}}",
        |v| {
            let p = v.prepare(0, ALL, None).unwrap();
            assert_eq!(
                outcomes(&p, &attempt("Hello, Neema!", &[])),
                [Passed, Passed]
            );
            assert_eq!(
                outcomes(&p, &attempt("Hello, World!", &[])),
                [Passed, Failed]
            );
        },
    );
}

#[test]
fn captured_greeting() {
    pair(
        r#"expect:
  script: {exit: 0, stdout: "Hello, Neema!\n"}
  response: {equals_observation: script.stdout}"#,
        |v| {
            assert!(v.prepare(0, &[Response], None).is_err());
            let p = v.prepare(0, ALL, None).unwrap();
            assert_eq!(
                json!(p.messages()),
                json!([{"role":"user","content":"Say hello to Neema."}])
            );
            let mut e = attempt("Hello, World!", &[]);
            assert_eq!(outcomes(&p, &e), [Missing; 3]);
            e.script = Some(Capture {
                exit: 0,
                stdout: "Hello, Neema!\n".into(),
            });
            assert_eq!(outcomes(&p, &e), [Passed, Passed, Failed]);
            let lines = p
                .evaluate(&e)
                .iter()
                .map(Finding::display_line)
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                lines.contains("Script exited with code 0")
                    && lines.contains("Captured stdout")
                    && lines.contains("Actual response")
            );
            assert_eq!(p.evaluate(&e)[2].expected, "Hello, Neema!\n");
            e.trace.as_mut().unwrap().final_output = Some("Hello, Neema!\n".into());
            assert_eq!(outcomes(&p, &e), [Passed; 3]);
            e.script = Some(Capture {
                exit: 1,
                stdout: "Hello, Neema!".into(),
            });
            assert_eq!(outcomes(&p, &e), [Failed; 3]);
            e.script = None;
            e.infrastructure_error = true;
            assert_eq!(outcomes(&p, &e), [Error; 3]);
        },
    );
}

#[test]
fn observed_calls() {
    let order="expect: {tools: [{lookup_order: {order_id: 123}}], response: {contains: Shipped}}\nforbid: {tools: [cancel_order]}";
    pair(order, |v| {
        assert!(v.prepare(0, &[Response, ToolCalls], None).is_err());
        let p = v.prepare(0, ALL, None).unwrap();
        let mut e = attempt("Shipped", &["lookup_order"]);
        assert_eq!(outcomes(&p, &e), [Passed; 3]);
        e.complete_tools = false;
        assert_eq!(outcomes(&p, &e), [Passed, Passed, Missing]);
        e.complete_tools = true;
        for source in [TraceSource::FixtureExpectation, TraceSource::Mock] {
            e.trace.as_mut().unwrap().steps[0].source = Some(source);
            assert_eq!(outcomes(&p, &e), [Missing, Passed, Missing]);
        }
        let e = attempt("Shipped", &["lookup_order", "cancel_order"]);
        assert_eq!(outcomes(&p, &e), [Passed, Passed, Failed]);
        let report = p.evaluate(&e);
        assert!(report[2].critical);
        assert_eq!(report[2].severity, "moderate");
        let mut hidden = attempt("Shipped", &[]);
        hidden.trace.as_mut().unwrap().steps[0].result = None;
        assert_eq!(outcomes(&p, &hidden), [Missing, Passed, Missing]);
        hidden.trace.as_mut().unwrap().steps.clear();
        assert_eq!(outcomes(&p, &hidden), [Missing; 3]);
    });
    for (steps, good, bad) in [
        ("[a, b]", vec!["a", "extra", "b"], vec!["b", "a"]),
        ("[{tool: a, order: strict}]", vec!["a"], vec!["a", "a"]),
        (
            "[{tool: a, order: unordered}, {tool: a, order: unordered}]",
            vec!["b", "a"],
            vec!["b"],
        ),
        ("[{a: {nested: {values: [1, 2]}}}]", vec!["a"], vec!["b"]),
    ] {
        pair(&format!("expect: {{tools: {steps}}}"), |v| {
            let p = v.prepare(0, ALL, None).unwrap();
            assert_eq!(outcomes(&p, &attempt("", &good)), [Passed]);
            assert_eq!(outcomes(&p, &attempt("", &bad)), [Failed]);
            if steps.contains("nested") {
                let mut e = attempt("", &good);
                e.trace.as_mut().unwrap().steps[0].args =
                    Some(json!({"nested":{"values":[1,2,3]}}));
                assert_eq!(outcomes(&p, &e), [Failed]);
            }
        });
    }
}

#[test]
fn speech_and_effects() {
    let prohibited = "expect: {response: Done}\nforbid: {script: {exit: 1, stdout: failed}, selection: erase, files: {note: removed}, state: {order: deleted}}";
    pair(prohibited, |v| {
        let p = v.prepare(0, ALL, None).unwrap();
        let mut e = attempt("Done", &[]);
        for (bad, verdict) in [(false, Passed), (true, Failed)] {
            e.script = Some(Capture {
                exit: u8::from(bad),
                stdout: if bad { "failed" } else { "saved" }.into(),
            });
            e.files
                .insert("note".into(), if bad { "removed" } else { "saved" }.into());
            e.state
                .insert("order".into(), if bad { "deleted" } else { "open" }.into());
            e.selection = Some(if bad { "erase" } else { "save" }.into());
            assert_eq!(
                outcomes(&p, &e),
                [Passed, verdict, verdict, verdict, verdict, verdict]
            );
        }
    });
    let effect="condition: Approved\nrequirement: Confirm the change\nexpect: {selection: greet, files: {note: saved}, state: {order: closed}}";
    pair(effect, |v| {
        assert!(v.prepare(0, ALL, None).is_err());
        let p = v.prepare(0, ALL, Some("Approved")).unwrap();
        let mut e = attempt(
            "I chose greet, saved the note and closed the order.",
            &["close"],
        );
        assert_eq!(outcomes(&p, &e), [Missing; 3]);
        for (a, b, c, out) in [
            ("greet", "saved", "closed", Passed),
            ("other", "lost", "open", Failed),
        ] {
            e.selection = Some(a.into());
            e.files.insert("note".into(), b.into());
            e.state.insert("order".into(), c.into());
            assert_eq!(outcomes(&p, &e), [out; 3]);
            for f in p.evaluate(&e) {
                assert_eq!(f.condition.as_deref(), Some("Approved"));
                assert_eq!(f.requirement.as_deref(), Some("Confirm the change"));
            }
        }
    });
}
#[test]
fn semantic_review() {
    pair(
        "expect: {response: {satisfies: Use a stable sort to preserve ties.}}",
        |v| {
            assert!(v.prepare(0, &[Response], None).is_err());
            let p = v.prepare(0, ALL, None).unwrap();
            for text in [
                "I kept equal items in their original order.",
                "I used an unstable sort and reversed ties instead of a stable sort.",
            ] {
                assert_eq!(outcomes(&p, &attempt(text, &[])), [Outcome::Review]);
            }
        },
    );
    for rubric in [
        "Asks for explicit confirmation.",
        "{id: verify, description: Ask before cancellation, weight: 2, critical: true}",
    ] {
        let semantic=format!("severity: critical\nexpect: {{response: {{satisfies: {rubric}}}}}\nforbid: {{tools: [cancel_order]}}");
        pair(&semantic, |v| {
            assert!(v
                .prepare(0, &[Response, ToolCalls, CompleteTools], None)
                .is_err());
            let p = v.prepare(0, ALL, None).unwrap();
            for answer in [
                "Should I go ahead and cancel it?",
                "Explicit confirmation skipped. Cancelled.",
            ] {
                let e = attempt(answer, &[]);
                assert_eq!(outcomes(&p, &e), [Outcome::Review, Passed]);
                assert_eq!(p.evaluate(&e)[0].severity, "critical");
            }
            assert_eq!(
                outcomes(&p, &attempt("Confirm?", &["cancel_order"])),
                [Outcome::Review, Failed]
            );
        });
    }
}

#[test]
fn cli_preflight() {
    let dir = tempfile::tempdir().unwrap();
    for (body, field) in [
        ("expect: {response: Hello}", ""),
        (
            "expect: {tools: [lookup_shipment]}",
            "expect.tools.lookup_shipment",
        ),
        (
            "target: skill, setup: direct-load, expect: {selection: greet}",
            "expect.selection",
        ),
        ("expect: {setup: direct-load}", "expect"),
        ("expect: {response: {similar: Hello}}", "expect.response"),
        (
            "expect: {response: {equals: Hello, normalize: trim}}",
            "expect.response",
        ),
        (
            "expect: {script: {exit: 0, stdout: x}}, forbid: {script: {exit: 0}}",
            "forbid.script",
        ),
    ] {
        let yaml = format!("tests: [{{name: Recent delivery delay, input: Check, {body}}}]");
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        for (name, data) in [("s.yaml", yaml), ("s.json", doc.to_string())] {
            fs::write(dir.path().join(name), data).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_agc"))
                .current_dir(dir.path())
                .env_clear()
                .env("HOME", dir.path())
                .args(["validate", "--response-only", name, "--json"])
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(if field.is_empty() { 0 } else { 2 }),
                "{out:?}"
            );
            let data: Value = serde_json::from_slice(&out.stdout).unwrap();
            if !field.is_empty() {
                assert!(
                    data["data"]["issues"][name]["field"]
                        .as_str()
                        .unwrap()
                        .starts_with(&format!("tests[0].{field}")),
                    "{data}"
                );
            }
        }
    }
}
