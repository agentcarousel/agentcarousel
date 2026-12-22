use super::{
    assertions::check_output,
    rules::{check_tool_sequence, forbidden_calls, tool_calls_observable},
};
use crate::core::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub value: String,
    pub allowed: Vec<String>,
}

impl Decision {
    pub fn validate(&self) -> Result<(), String> {
        if !self.allowed.contains(&self.value)
            || self.allowed.iter().any(|v| {
                v.is_empty()
                    || v.split_whitespace().collect::<Vec<_>>().join(" ") != *v
                    || !v
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " _-".contains(c))
            })
        {
            return Err("Choose a decision from allowed labels using letters, digits, spaces, underscores or hyphens".into());
        }
        Ok(())
    }
    pub fn classify(&self, text: &str) -> (Option<String>, Option<&'static str>) {
        match Self::recognize(&self.allowed, text) {
            Ok(label) => (
                Some(label.to_owned()),
                (label != self.value).then_some("decision_mismatch"),
            ),
            Err(reason) => (None, Some(reason)),
        }
    }

    pub(crate) fn recognize<'a>(
        allowed: &'a [String],
        text: &str,
    ) -> Result<&'a str, &'static str> {
        let mut rest = text;
        let mut found = None;
        let mut ambiguous = false;
        let mut prose = false;
        let sep = |c: char| c.is_whitespace() || "!,.;:?".contains(c);
        loop {
            rest = rest.trim_start_matches(sep);
            if rest.is_empty() {
                break;
            }
            if let Some(label) = allowed
                .iter()
                .filter(|s| {
                    !s.is_empty()
                        && rest
                            .strip_prefix(s.as_str())
                            .is_some_and(|tail| tail.is_empty() || tail.starts_with(sep))
                })
                .max_by_key(|s| s.len())
            {
                ambiguous |= found.is_some_and(|v| v != label);
                found = Some(label);
                rest = &rest[label.len()..];
            } else {
                prose = true;
                rest = &rest[rest.find(sep).unwrap_or(rest.len())..];
            }
        }
        if ambiguous {
            return Err("decision_ambiguous");
        }
        if text.trim().is_empty() {
            return Err("decision_missing");
        }
        found
            .filter(|_| !prose)
            .map(String::as_str)
            .ok_or("decision_unrecognized")
    }
}

/// Each expectation has one order and one optional one-based position in
/// Attempt.observed_calls. No arguments or replies are copied into this record.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolMatch {
    pub orders: Vec<ToolOrder>,
    pub matched_calls: Vec<Option<usize>>,
    pub unmatched_calls: Vec<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Diagnostics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_match: Option<ToolMatch>,
    pub failures: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<super::outcome::OutcomeCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rubric_checks: Vec<RubricCheck>,
    pub decision: Option<String>,
    pub expected_decision: Option<String>,
    pub decision_passed: Option<bool>,
    pub output_passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools_observable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_tools_passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbidden_tools_passed: Option<bool>,
    pub assertions: Vec<bool>,
    pub expected_output: Option<String>,
    pub variant: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
}

/// Independently check the fixture assertions without retaining the reply or rationale.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RubricCheck {
    pub id: String,
    pub observed: bool,
    pub passed: bool,
}

fn rubric_checks(case: &Case, trace: &ExecutionTrace) -> Vec<RubricCheck> {
    case.expected
        .rubric
        .iter()
        .flatten()
        .filter_map(|item| {
            let check = item.auto_check.as_ref()?;
            let observed = trace.final_output.as_deref().is_some_and(|text| {
                if check.field.is_some() || check.kind == AssertionKind::JsonPath {
                    super::assertions::field_value(text, check.field.as_deref())
                        .is_some_and(|v| !v.is_null())
                } else {
                    true
                }
            });
            Some(RubricCheck {
                id: item.id.clone(),
                observed,
                passed: check_output(check, trace).is_ok(),
            })
        })
        .collect()
}

pub(crate) fn diagnose(case: &Case, result: &CaseResult, variant: Option<usize>) -> Diagnostics {
    let mut d = Diagnostics {
        variant,
        ..Default::default()
    };
    let trace = &result.trace;
    if CAPTURE.load(std::sync::atomic::Ordering::Relaxed) {
        d.response = trace.final_output.clone()
    }
    if matches!(result.status, CaseStatus::Error | CaseStatus::TimedOut) {
        d.failures.push(
            if result.status == CaseStatus::TimedOut {
                "timeout"
            } else {
                "execution_error"
            }
            .into(),
        );
        return d;
    }
    if result.status == CaseStatus::Skipped {
        return d;
    }
    let observable = tool_calls_observable(trace);
    d.tools_observable = Some(observable);
    d.rubric_checks = rubric_checks(case, trace);
    let expected = &case.expected;
    if let Some(rule) = &expected.decision {
        let (label, issue) = rule.classify(trace.final_output.as_deref().unwrap_or_default());
        d.expected_decision = Some(rule.value.clone());
        d.decision = label;
        d.decision_passed = Some(issue.is_none());
        if let Some(reason) = issue {
            d.failures.push(reason.into())
        }
    }
    for a in expected.output.iter().flatten() {
        if a.kind == AssertionKind::Outcome {
            d.outcome = super::outcome::check(expected, trace).ok().flatten();
            let reason = d
                .outcome
                .as_ref()
                .map_or(Some("outcome_invalid_contract"), |c| c.failure());
            d.assertions.push(reason.is_none());
            if let Some(reason) = reason {
                d.failures.push(reason.into())
            }
            continue;
        }
        d.assertions.push(check_output(a, trace).is_ok());
        if a.kind == AssertionKind::Equals && a.field.is_none() {
            d.expected_output = Some(a.value.clone())
        }
    }
    if !d.assertions.is_empty() {
        let ok = d.assertions.iter().all(|b| *b);
        d.output_passed = Some(ok);
        if !ok
            && expected
                .output
                .iter()
                .flatten()
                .zip(&d.assertions)
                .any(|(a, passed)| a.kind != AssertionKind::Outcome && !passed)
        {
            d.failures.push(
                if d.decision_passed == Some(true)
                    && d.expected_output.is_some()
                    && d.assertions.len() == 1
                {
                    "output_format"
                } else {
                    "output_mismatch"
                }
                .into(),
            )
        }
    }
    if observable
        && expected
            .forbidden_tools
            .as_ref()
            .is_some_and(|tools| !tools.is_empty())
    {
        d.forbidden_tools_passed = Some(forbidden_calls(case, trace).is_empty());
    }
    if d.forbidden_tools_passed == Some(false) {
        d.failures.push("forbidden_tool_called".into())
    }
    let seq = expected.tool_sequence.as_deref().unwrap_or_default();
    let check = check_tool_sequence(seq, trace);
    d.tool_match = check.evidence;
    if !seq.is_empty() {
        let passed = check.failures.is_empty();
        d.required_tools_passed = observable.then_some(passed);
        if !passed {
            d.failures.push(
                if seq.iter().any(|t| {
                    !trace
                        .steps
                        .iter()
                        .any(|s| s.kind == StepKind::ToolCall && s.tool.as_ref() == Some(&t.tool))
                }) {
                    "required_tool_missing"
                } else {
                    "tool_sequence"
                }
                .into(),
            )
        }
    }
    if result.status == CaseStatus::Failed && d.failures.is_empty() {
        // Report an observed check failure without inferring a judge's rationale.
        let reason = if d.rubric_checks.iter().any(|check| !check.passed) {
            "rubric_check_failed"
        } else {
            "unknown"
        };
        d.failures.push(reason.into());
    }
    d
}

use std::sync::atomic::AtomicBool;
pub(crate) static CAPTURE: AtomicBool = AtomicBool::new(false);
pub(crate) static PROGRESS: AtomicBool = AtomicBool::new(false);

#[test]
fn decision_grammar() {
    let rule = Decision {
        value: "TRACE".into(),
        allowed: vec!["TRACE".into(), "REVIEW".into()],
    };
    for s in ["TRACE", "TRACE!!!", "TRACE TRACE!", "TRACE\n!!!TRACE!!!"] {
        assert_eq!(rule.classify(s).1, None)
    }
    for s in ["Do not TRACE", "TRACED", "!!!", ""] {
        assert!(rule.classify(s).1.is_some())
    }
    assert_eq!(
        rule.classify("TRACE or REVIEW").1,
        Some("decision_ambiguous")
    );
    assert_eq!(rule.classify("REVIEW").1, Some("decision_mismatch"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluators::rules::evaluate_case;
    use serde_json::json;

    fn record(case: &Case, results: &[CaseResult]) -> Rotations {
        let mut variants = ResponseVariants::default();
        for result in results {
            variants.observe(result.trace.final_output.as_deref());
        }
        Rotations::record(case, results, variants)
    }

    fn scenario() -> Case {
        serde_json::from_value(json!({
            "id":"route", "input":{"messages":[]},
            "expected":{
                "decision":{"value":"TRACE","allowed":["TRACE","REVIEW","EXISTING","VERIFY"]},
                "output":[{"kind":"equals","value":"TRACE"}]
            }
        }))
        .unwrap()
    }

    #[test]
    fn rubric_attempts_distinguish_missing_and_false() {
        let mut case = scenario();
        case.expected.rubric = Some(
            serde_json::from_value(json!([{
                "id":"confirmed","weight":1.0,"description":"private criterion",
                "auto_check":{"kind":"equals","field":"/confirmed","value":"true"}
            }]))
            .unwrap(),
        );
        for (text, observed, passed) in [
            (r#"{"confirmed":true}"#, true, true),
            (r#"{"confirmed":false}"#, true, false),
            (r#"{"confirmed":null}"#, false, false),
            ("{}", false, false),
            ("private malformed", false, false),
        ] {
            let trace = ExecutionTrace {
                steps: vec![],
                final_output: Some(text.into()),
                redacted: false,
            };
            assert_eq!(
                json!(rubric_checks(&case, &trace)),
                json!([{"id":"confirmed","observed":observed,"passed":passed}])
            );
        }
    }

    #[test]
    fn decision_and_exact_output_are_independent() {
        let mut case = scenario();
        for (reply, issue) in [
            ("TRACE", None),
            ("TRACE!", None),
            ("TRACE!!!", None),
            ("TRACE TRACE!", None),
            ("  TRACE\t\n", None),
            ("TRACE,TRACE; TRACE.", None),
            ("REVIEW", Some("decision_mismatch")),
            ("TRACE or REVIEW", Some("decision_ambiguous")),
            ("Do not TRACE", Some("decision_unrecognized")),
            ("trace", Some("decision_unrecognized")),
            ("TRAC", Some("decision_unrecognized")),
            ("TRACE_BACK", Some("decision_unrecognized")),
            ("TRACE/TRACE", Some("decision_unrecognized")),
            ("", Some("decision_missing")),
            (" \n", Some("decision_missing")),
        ] {
            let trace = ExecutionTrace {
                steps: vec![],
                final_output: Some(reply.into()),
                redacted: false,
            };
            let exact = reply == "TRACE";
            assert_eq!(
                case.expected.decision.as_ref().unwrap().classify(reply).1,
                issue,
                "{reply:?}"
            );
            assert_eq!(
                check_output(&case.expected.output.as_ref().unwrap()[0], &trace).is_ok(),
                exact,
                "{reply:?}"
            );
            assert_eq!(evaluate_case(&case, &trace).passed, exact, "{reply:?}");
        }
        let trace = ExecutionTrace {
            steps: vec![],
            final_output: Some("REVIEW".into()),
            redacted: false,
        };
        case.expected.output.as_mut().unwrap()[0].value = "REVIEW".into();
        assert!(!evaluate_case(&case, &trace).passed);
        case.expected.decision = None;
        assert!(evaluate_case(&case, &trace).passed);
    }

    #[test]
    fn correct_decision_cannot_override_actions() {
        let mut case = scenario();
        let trace:ExecutionTrace=serde_json::from_value(json!({
            "steps":[{"index":0,"kind":"tool_call","source":"observed","tool":"send","latency_ms":0}],
            "final_output":"TRACE"
        })).unwrap();
        assert!(evaluate_case(&case, &trace).passed);
        case.expected.tool_sequence =
            Some(serde_json::from_value(json!([{"tool":"lookup"}])).unwrap());
        assert!(!evaluate_case(&case, &trace).passed);
        case.expected.tool_sequence = None;
        case.expected.forbidden_tools = Some(vec!["send".into()]);
        assert!(!evaluate_case(&case, &trace).passed);
    }

    #[test]
    fn attempts_retain_observed_checks_without_private_trace_data() {
        let mut case = scenario();
        case.expected.tool_sequence =
            Some(serde_json::from_value(json!([{"tool":"lookup"}])).unwrap());
        case.expected.forbidden_tools = Some(vec!["send".into()]);
        let mut result: CaseResult = serde_json::from_value(json!({
            "case_id":"route","status":"passed",
            "trace":{"steps":[
                {"index":0,"kind":"tool_call","source":"observed","tool":"lookup","args":{"private":"private request"},"latency_ms":0},
                {"index":1,"kind":"tool_result","source":"mock","tool":"lookup","result":{"text":"private excerpt"},"latency_ms":0}
            ],"final_output":"TRACE"},
            "metrics":{"total_latency_ms":0}
        })).unwrap();
        let first = result.clone();
        result.status = CaseStatus::Failed;
        result.trace.final_output = Some("private reply".into());
        result.trace.steps[0].tool = Some("send".into());
        let records = record(&case, &[first, result.clone()]);
        let data = serde_json::to_value(records).unwrap();
        assert!(!data.to_string().contains("private"));
        for (i, ok) in [true, false].into_iter().enumerate() {
            let a = &data["attempts"][i];
            assert_eq!(a["number"], i + 1);
            assert_eq!(a["simulated_results"], 1);
            assert_eq!(
                a["observed_calls"],
                json!([if ok { "lookup" } else { "send" }])
            );
            let d = &a["diagnostics"];
            assert_eq!(d["assertions"], json!([ok]));
            for key in [
                "decision_passed",
                "output_passed",
                "required_tools_passed",
                "forbidden_tools_passed",
            ] {
                assert_eq!(d[key], ok, "{key}");
            }
        }
        result.trace.steps.clear();
        let d = diagnose(&case, &result, None);
        assert_eq!(
            (d.required_tools_passed, d.forbidden_tools_passed),
            (None, None)
        );
    }

    #[test]
    fn sequence_matching_preserves_scores_and_exposes_unmatched_calls() {
        let mut case = scenario();
        let mut result: CaseResult = serde_json::from_value(json!({
            "case_id":"route","status":"passed","metrics":{"total_latency_ms":0},
            "trace":{"final_output":"TRACE","steps":[
                {"index":0,"kind":"tool_call","source":"observed","tool":"send","args":{"id":2},"latency_ms":0},
                {"index":1,"kind":"tool_result","source":"mock","result":{"private":true},"latency_ms":0},
                {"index":2,"kind":"tool_call","source":"observed","tool":"read","latency_ms":0},
                {"index":3,"kind":"tool_call","source":"observed","tool":"send","args":{"id":1},"latency_ms":0},
                {"index":4,"kind":"tool_call","source":"observed","tool":"send","args":{"id":1},"latency_ms":0}
            ]}
        })).unwrap();
        for (seq, passed, matches, unmatched) in [
            (
                json!([{"tool":"read"},{"tool":"send"}]),
                true,
                json!([2, 3]),
                json!([1, 4]),
            ),
            (
                json!([{"tool":"send","args_match":{"id":1}},{"tool":"send"}]),
                true,
                json!([3, 4]),
                json!([1, 2]),
            ),
            (
                json!([{"tool":"read","order":"strict"},{"tool":"send","order":"strict"}]),
                false,
                json!([null, null]),
                json!([1, 2, 3, 4]),
            ),
            (
                json!([{"tool":"read"},{"tool":"send","order":"unordered"},{"tool":"send","order":"unordered"}]),
                true,
                json!([2, 1, 1]),
                json!([3, 4]),
            ),
            (
                json!([{"tool":"send","order":"strict"},{"tool":"read","order":"strict"},{"tool":"send","order":"strict"},{"tool":"send","order":"strict"},{"tool":"read"}]),
                true,
                json!([1, 2, 3, 4, 2]),
                json!([]),
            ),
            (json!([]), true, json!([]), json!([1, 2, 3, 4])),
        ] {
            case.expected.tool_sequence = Some(serde_json::from_value(seq.clone()).unwrap());
            assert_eq!(evaluate_case(&case, &result.trace).passed, passed);
            let d = diagnose(&case, &result, None);
            let evidence = serde_json::to_value(d.tool_match.unwrap()).unwrap();
            assert_eq!(evidence["matched_calls"], matches);
            assert_eq!(evidence["unmatched_calls"], unmatched);
            assert_eq!(
                evidence["orders"].as_array().unwrap().len(),
                seq.as_array().unwrap().len()
            );
            assert!(!evidence.to_string().contains("private"));
        }
        case.expected.tool_sequence =
            Some(serde_json::from_value(json!([{"tool":"read"}])).unwrap());
        let mut clean = result.clone();
        clean.trace.steps = vec![result.trace.steps[2].clone()];
        let rotations = record(&case, &[clean, result.clone()]);
        let mut stored = serde_json::to_value(rotations).unwrap();
        assert_eq!(
            stored["attempts"][0]["diagnostics"]["tool_match"]["unmatched_calls"],
            json!([])
        );
        assert_eq!(
            stored["attempts"][1]["diagnostics"]["tool_match"]["unmatched_calls"],
            json!([1, 3, 4])
        );
        stored["attempts"][0]["diagnostics"]
            .as_object_mut()
            .unwrap()
            .remove("tool_match");
        let old: Rotations = serde_json::from_value(stored).unwrap();
        assert!(old.attempts[0]
            .diagnostics
            .as_ref()
            .unwrap()
            .tool_match
            .is_none());
        result.trace.steps[0].source = Some(TraceSource::FixtureExpectation);
        assert!(diagnose(&case, &result, None).tool_match.is_none());
        result.trace.steps.truncate(1);
        assert!(diagnose(&case, &result, None).tool_match.is_none());
        result.trace.steps.clear();
        assert!(diagnose(&case, &result, None).tool_match.is_none());
    }

    #[test]
    fn variants_are_exact_local_and_exclude_missing_replies() {
        let case = scenario();
        let failed = |reply: &str| -> CaseResult {
            serde_json::from_value(json!({
                "case_id":"route","status":"failed",
                "trace":{"steps":[],"final_output":reply},
                "metrics":{"total_latency_ms":0}
            }))
            .unwrap()
        };
        let mut results = ["TRACE!", "TRACE!!", "TRACE!", "TRACE! ", "TRACE!!"]
            .map(failed)
            .to_vec();
        let mut timeout = failed("");
        timeout.status = CaseStatus::TimedOut;
        timeout.trace.final_output = None;
        results.push(timeout);
        let records = record(&case, &results);
        assert!(!records.variable());
        assert_eq!(records.variant_counts, Some(vec![2, 2, 1]));
        let ids = records
            .attempts
            .iter()
            .map(|a| a.diagnostics.as_ref().unwrap().variant)
            .collect::<Vec<_>>();
        assert_eq!(ids, [Some(1), Some(2), Some(1), Some(3), Some(2), None]);
        let mut data = serde_json::to_value(records).unwrap();
        assert!(!data.to_string().contains("TRACE!"));
        data.as_object_mut().unwrap().remove("variant_counts");
        assert!(serde_json::from_value::<Rotations>(data)
            .unwrap()
            .variant_counts
            .is_none());

        let fresh = record(&case, &[failed("TRACE!!"), failed("")]);
        assert_eq!(fresh.variant_counts, Some(vec![1, 1]));
        assert_eq!(
            fresh.attempts[0].diagnostics.as_ref().unwrap().variant,
            Some(1)
        );
    }

    #[test]
    fn structured_causes_are_independent_of_error_text() {
        let mut case = scenario();
        let mut result: CaseResult = serde_json::from_value(json!({
            "case_id":"route","status":"failed","error":"timeout",
            "trace":{"steps":[],"final_output":"TRACE"},
            "metrics":{"total_latency_ms":0}
        }))
        .unwrap();
        assert_eq!(diagnose(&case, &result, None).failures, ["unknown"]);
        for (reply, reason) in [
            ("REVIEW", "decision_mismatch"),
            ("TRACE or REVIEW", "decision_ambiguous"),
            ("not TRACE", "decision_unrecognized"),
        ] {
            result.trace.final_output = Some(reply.into());
            assert_eq!(
                diagnose(&case, &result, None).failures,
                [reason, "output_mismatch"]
            );
        }
        result.trace.final_output = Some("TRACE!".into());
        case.expected.tool_sequence =
            Some(serde_json::from_value(json!([{"tool":"find"},{"tool":"read"}])).unwrap());
        case.expected.forbidden_tools = Some(vec!["send".into()]);
        for (index, tool) in ["send", "read", "find"].iter().enumerate() {
            result.trace.steps.push(
                serde_json::from_value(json!({
                    "kind":"tool_call","source":"observed","tool":tool,"latency_ms":0,"index":index
                }))
                .unwrap(),
            );
            let cause = if index < 2 {
                "required_tool_missing"
            } else {
                "tool_sequence"
            };
            assert_eq!(
                diagnose(&case, &result, None).failures,
                ["output_format", "forbidden_tool_called", cause]
            );
        }
        for (status, reason) in [
            (CaseStatus::Error, "execution_error"),
            (CaseStatus::TimedOut, "timeout"),
        ] {
            result.status = status;
            let d = diagnose(&case, &result, None);
            assert_eq!(d.failures, [reason]);
            assert_eq!((d.decision_passed, d.output_passed), (None, None));
        }
    }
}
