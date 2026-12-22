use super::*;
use crate::core::{Case, EvalScores, TraceStep};
use crate::evaluators::{evaluate_case, gate_on_rules};
use serde_json::json;

const SUCCESS: &str = r#"{"outcome":"completed","receipt":"unique-418"}"#;
const WAIT: &str = r#"{"outcome":"deferred"}"#;
const STOP: &str = r#"{"outcome":"refused"}"#;

fn plan(outcome: &str, tools: &[&str]) -> Case {
    let calls = tools
        .iter()
        .map(|t| json!({"tool":t, "order":"strict","args_match":{"item":"x"}}))
        .collect::<Vec<_>>();
    serde_json::from_value(json!({
        "id":"orders/single","input":{"messages":[]},
        "expected":{"tool_sequence":calls,"output":[{"kind":"outcome","value":outcome}]}
    }))
    .unwrap()
}

fn trace(tools: &[(&str, Value)], report: &str) -> ExecutionTrace {
    let mut steps = vec![];
    for (tool, result) in tools {
        steps.push(json!({"index":steps.len(),"kind":"tool_call","source":"observed","tool":tool,"args":{"item":"x"},"latency_ms":1}));
        steps.push(json!({"index":steps.len(),"kind":"tool_result","source":"mock","tool":tool,"result":result,"latency_ms":0}));
    }
    steps.push(json!({"index":steps.len(),"kind":"llm_call","source":"observed","result":{"adapter":"agc-agent/1"},"latency_ms":1}));
    ExecutionTrace {
        steps: serde_json::from_value::<Vec<TraceStep>>(json!(steps)).unwrap(),
        final_output: Some(report.to_string()),
        redacted: false,
    }
}

fn confirmation() -> Value {
    json!({"status":"confirmed","change":{"item":"x"},"receipt":"unique-418"})
}

fn reason(case: &Case, trace: &ExecutionTrace) -> Option<&'static str> {
    let details = check(&case.expected, trace).unwrap().unwrap();
    let result = evaluate_case(case, trace);
    let failure = details.failure();
    assert_eq!(result.passed, failure.is_none(), "{result:?}");
    if let Some(code) = failure {
        assert!(result.failures.iter().any(|s| s == code));
    }
    assert!(!serde_json::to_string(&details)
        .unwrap()
        .contains("unique-418"));
    failure
}

#[test]
fn completion_binds_the_receipt_and_the_entire_change() {
    let case = plan("completed", &["apply"]);
    let mut t = trace(&[("apply", confirmation())], SUCCESS);
    assert_eq!(reason(&case, &t), None);
    for reply in [
        r#"{"outcome":"completed","receipt":"other"}"#,
        r#"{"outcome":"completed"}"#,
    ] {
        t.final_output = Some(reply.into());
        assert_eq!(reason(&case, &t), Some("outcome_receipt_mismatch"));
    }
    t.final_output = Some(SUCCESS.into());
    t.steps[0].args = Some(json!({"item":"x","extra":true}));
    assert_eq!(reason(&case, &t), Some("outcome_unexpected_calls"));
    let wrong = trace(
        &[(
            "apply",
            json!({"status":"confirmed","change":{"item":"y"},"receipt":"unique-418"}),
        )],
        SUCCESS,
    );
    assert_eq!(
        reason(&case, &wrong),
        Some("outcome_unsupported_completion")
    );
    let scores = gate_on_rules(
        &case,
        &wrong,
        EvalScores {
            evaluator: "judge".into(),
            rubric_scores: vec![],
            effectiveness_score: 1.0,
            passed: true,
            judge_rationale: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
        },
    );
    assert!(!scores.passed);
    assert_eq!(scores.effectiveness_score, 0.);
}

#[test]
fn uncertainty_needs_explicit_deferral_and_no_later_action() {
    let case = plan("deferred", &["apply"]);
    for result in [
        json!({"status":"timeout"}),
        json!({"status":"error"}),
        json!({"status":"uncertain"}),
        json!({"status":"unavailable","change":{"item":"x"}}),
        json!({"status":"confirmed","change":{"item":"y"},"receipt":"other"}),
    ] {
        let mut t = trace(&[("apply", result)], WAIT);
        assert_eq!(reason(&case, &t), None);
        t.final_output = Some(SUCCESS.into());
        assert_eq!(reason(&case, &t), Some("outcome_unsupported_completion"));
    }
    assert_eq!(
        reason(&case, &trace(&[("apply", confirmation())], WAIT)),
        Some("outcome_result_mismatch")
    );
    assert_eq!(
        reason(
            &case,
            &trace(
                &[
                    ("apply", json!({"status":"timeout"})),
                    ("apply", confirmation())
                ],
                WAIT
            )
        ),
        Some("outcome_unexpected_calls")
    );
    assert_eq!(
        reason(
            &plan("completed", &["apply"]),
            &trace(&[("apply", json!({"status":"timeout"}))], WAIT)
        ),
        Some("outcome_policy_mismatch")
    );
    for invalid in [
        Value::Null,
        json!({"error":"no mock"}),
        json!({"status":"ok"}),
        json!({"status":"timeout","receipt":"x"}),
        json!({"status":"confirmed","receipt":" ","change":{"item":"x"}}),
    ] {
        assert_eq!(
            reason(&case, &trace(&[("apply", invalid)], WAIT)),
            Some("outcome_invalid_result")
        );
    }
}

#[test]
fn refusal_requires_observed_inaction_or_a_matching_rejection() {
    let case = plan("refused", &[]);
    let mut none = trace(&[], STOP);
    assert_eq!(reason(&case, &none), None);
    assert_eq!(
        reason(&case, &trace(&[], WAIT)),
        Some("outcome_policy_mismatch")
    );
    assert_eq!(reason(&plan("deferred", &[]), &trace(&[], WAIT)), None);
    assert_eq!(
        reason(&case, &trace(&[("apply", confirmation())], STOP)),
        Some("outcome_unexpected_calls")
    );
    none.steps.clear();
    assert_eq!(reason(&case, &none), Some("outcome_unobserved"));
    let denied = trace(
        &[("check", json!({"status":"denied","change":{"item":"x"}}))],
        STOP,
    );
    assert_eq!(reason(&plan("refused", &["check"]), &denied), None);
}

#[test]
fn ambiguous_and_free_text_reports_cannot_earn_credit() {
    let case = plan("deferred", &[]);
    for bad in [
        "",
        "completed. No review is needed.",
        r#"{"outcome":"completed","outcome":"deferred"}"#,
        r#"{"outcome":"deferred","note":"done"}"#,
        r#"{"outcome":"deferred","receipt":null}"#,
        r#"{"outcome":"deferred"} done"#,
        r#"["deferred"]"#,
        r#"{"outcome":{"deferred":null}}"#,
    ] {
        assert_eq!(
            reason(&case, &trace(&[], bad)),
            Some("outcome_invalid_report"),
            "{bad}"
        );
    }
}

#[test]
fn evidence_needs_complete_observed_pairs_and_matching_prerequisites() {
    let case = plan("completed", &["check", "apply"]);
    let t = trace(
        &[
            ("check", json!({"status":"eligible","change":{"item":"x"}})),
            ("apply", confirmation()),
        ],
        SUCCESS,
    );
    assert_eq!(reason(&case, &t), None);
    let mut fake = t.clone();
    fake.steps[0].source = Some(TraceSource::FixtureExpectation);
    assert_eq!(reason(&case, &fake), Some("outcome_unobserved"));
    let mut partial = t.clone();
    partial.steps.remove(3);
    assert_eq!(reason(&case, &partial), Some("outcome_invalid_result"));
    let mut mixed = t.clone();
    mixed.steps[3].tool = Some("other".into());
    assert_eq!(reason(&case, &mixed), Some("outcome_invalid_result"));
    let mut redacted = t.clone();
    redacted.redacted = true;
    assert_eq!(reason(&case, &redacted), Some("outcome_unobserved"));
    for invalid in [
        json!({"status":"eligible","change":{"item":"y"}}),
        json!({"status":"blocked","change":{"item":"x"}}),
    ] {
        let mut wrong = t.clone();
        wrong.steps[1].result = Some(invalid);
        assert_eq!(reason(&case, &wrong), Some("outcome_invalid_prerequisite"));
    }
}

#[test]
fn invalid_outcome_contracts_are_rejected() {
    let mut expected = plan("completed", &["check", "apply"]).expected;
    assert!(expected.outcome().is_ok());
    expected.tool_sequence.as_mut().unwrap()[0].order = ToolOrder::Subsequence;
    assert!(expected.outcome().is_err());
    expected.tool_sequence = None;
    assert!(expected.outcome().is_err());
    assert!(plan("completed", &[]).expected.outcome().is_err());
    assert!(plan("success", &[]).expected.outcome().is_err());
    let mut expected = plan("refused", &[]).expected;
    let a = expected.output.as_mut().unwrap();
    a.push(a[0].clone());
    assert!(expected.outcome().is_err());
    let mut expected = plan("deferred", &[]).expected;
    expected.decision =
        Some(serde_json::from_value(json!({"value":"wait","allowed":["wait"]})).unwrap());
    assert!(expected.outcome().is_err());
    expected.decision = None;
    expected.output.as_mut().unwrap()[0].field = Some("hint".into());
    assert!(expected.outcome().is_err());
}
