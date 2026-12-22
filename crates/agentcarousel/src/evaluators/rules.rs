use crate::core::{
    AssertionKind, Case, CaseResult, EvalScores, ExecutionTrace, RubricScore, ScoreSource,
    StepKind, ToolOrder, TraceSource, NEEDS_HUMAN_REVIEW_RATIONALE,
};
use serde_json::Value;

use super::assertions::check_output;
use super::trait_def::{Evaluator, EvaluatorError, EvaluatorKind};

#[derive(Debug, Clone)]
pub struct RuleEvaluation {
    pub passed: bool,
    pub failures: Vec<String>,
}

#[derive(Debug, Default)]
pub struct RulesEvaluator;

pub fn evaluate_case(case: &Case, trace: &ExecutionTrace) -> RuleEvaluation {
    let mut failures = Vec::new();
    match super::outcome::check(&case.expected, trace) {
        Ok(Some(check)) => {
            if let Some(reason) = check.failure() {
                failures.push(reason.into())
            }
        }
        Err(error) => failures.push(error),
        Ok(None) => {}
    }

    if let Some(rule) = &case.expected.decision {
        if let Err(e) = rule.validate() {
            failures.push(e)
        } else if let Some(issue) = rule
            .classify(trace.final_output.as_deref().unwrap_or_default())
            .1
        {
            failures.push(format!("{issue} (expected {})", rule.value))
        }
    }
    if let Some(sequence) = case.expected.tool_sequence.as_ref() {
        if !sequence.is_empty() {
            failures.extend(check_tool_sequence(sequence, trace).failures);
        }
    }

    failures.extend(
        forbidden_calls(case, trace)
            .into_iter()
            .map(|tool| format!("forbidden tool called: {tool}")),
    );

    if let Some(assertions) = case.expected.output.as_ref() {
        for assertion in assertions
            .iter()
            .filter(|a| a.kind != AssertionKind::Outcome)
        {
            if let Err(error) = check_output(assertion, trace) {
                failures.push(error);
            }
        }
    }

    RuleEvaluation {
        passed: failures.is_empty(),
        failures,
    }
}

/// Rubric id of the rule-set result: output assertions plus tool-sequence checks.
pub const RULES_RUBRIC_ID: &str = "rules";

/// Rubric id of the forbidden-tools result: whether the agent called any tool the case forbids.
pub const FORBIDDEN_TOOLS_RUBRIC_ID: &str = "forbidden_tools";

/// Apply a case's output assertions, tool-sequence and forbidden-tool checks to scores from the
/// judge, golden or process evaluator. They are necessary conditions under every evaluator: a failure fails
/// the case (effectiveness 0, not passed) whatever the other evaluator scored.
///
/// The result is recorded as a deterministic `rules` item with weight 0, so it gates the case
/// without moving its effectiveness score. A passing result is recorded only when the case has
/// output assertions: tool-sequence checks alone run against steps the runner synthesized from
/// the fixture, and recording them as a pass would claim a check that checked nothing.
///
/// A case with `forbidden_tools` also gets a critical `forbidden_tools` item; see
/// [`forbidden_tools_score`].
pub fn gate_on_rules(case: &Case, trace: &ExecutionTrace, mut scores: EvalScores) -> EvalScores {
    let evaluation = evaluate_case(case, trace);
    if !evaluation.passed || case.expected.decision.is_some() || has_output_assertions(case) {
        scores.rubric_scores.push(rule_score(&evaluation, 0.0));
    }
    scores
        .rubric_scores
        .extend(forbidden_tools_score(case, trace));
    if !evaluation.passed {
        scores.effectiveness_score = 0.0;
        scores.passed = false;
    }
    scores
}

fn has_output_assertions(case: &Case) -> bool {
    case.expected
        .output
        .as_ref()
        .is_some_and(|assertions| !assertions.is_empty())
}

fn rule_score(evaluation: &RuleEvaluation, weight: f32) -> RubricScore {
    RubricScore {
        rubric_id: RULES_RUBRIC_ID.to_string(),
        score: if evaluation.passed { 1.0 } else { 0.0 },
        weight,
        rationale: (!evaluation.passed).then(|| evaluation.failures.join("; ")),
        source: Some(ScoreSource::Deterministic),
        critical: false,
        judge_score: None,
        auto_check_passed: None,
    }
}

/// The failures of a failed rule set in these scores, if any.
pub fn failed_rules(scores: &EvalScores) -> Option<&str> {
    scores
        .rubric_scores
        .iter()
        .find(|rs| {
            rs.rubric_id == RULES_RUBRIC_ID
                && rs.source == Some(ScoreSource::Deterministic)
                && rs.score < 1.0
        })
        .map(|rs| {
            rs.rationale
                .as_deref()
                .unwrap_or("deterministic checks failed")
        })
}

impl Evaluator for RulesEvaluator {
    fn id(&self) -> &'static str {
        EvaluatorKind::Rules.as_str()
    }

    fn evaluate(&self, case: &Case, result: &CaseResult) -> Result<EvalScores, EvaluatorError> {
        let evaluation = evaluate_case(case, &result.trace);
        let mut rubric_scores = score_rubric(case, &result.trace);

        let effectiveness_score = if !evaluation.passed {
            0.0
        } else if rubric_scores.is_empty() {
            1.0
        } else {
            weighted_average(&rubric_scores)
        };

        // Items that need human review neither pass nor fail the case here; the runner holds an
        // otherwise passing case at NeedsHumanReview.
        let passed = evaluation.passed
            && rubric_scores
                .iter()
                .filter(|score| !score.needs_human_review())
                .all(|score| score.score >= 1.0);

        if !evaluation.passed {
            rubric_scores.push(rule_score(&evaluation, 1.0));
        } else if has_output_assertions(case) {
            rubric_scores.push(rule_score(&evaluation, 0.0));
        }
        rubric_scores.extend(forbidden_tools_score(case, &result.trace));

        Ok(EvalScores {
            evaluator: self.id().to_string(),
            rubric_scores,
            effectiveness_score,
            passed,
            judge_rationale: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
        })
    }
}

/// The forbidden tools the agent was observed calling, each once, in call order.
///
/// Only `observed` tool-call steps count. Steps synthesized from `expected.tool_sequence` show
/// nothing about what the agent would call.
pub(super) fn forbidden_calls<'a>(case: &Case, trace: &'a ExecutionTrace) -> Vec<&'a str> {
    let Some(forbidden) = case.expected.forbidden_tools.as_ref() else {
        return Vec::new();
    };
    let mut called: Vec<&str> = Vec::new();
    for step in &trace.steps {
        if step.kind != StepKind::ToolCall || step.source != Some(TraceSource::Observed) {
            continue;
        }
        let Some(tool) = step.tool.as_deref() else {
            continue;
        };
        if forbidden.iter().any(|name| name == tool) && !called.contains(&tool) {
            called.push(tool);
        }
    }
    called
}

/// True when the trace records what the agent itself did with tools: it went through the agent
/// adapter (whose final step carries the `adapter` protocol) or holds an observed tool call.
/// Synthesized and plain-generator traces cannot show that a tool was not called.
pub(super) fn tool_calls_observable(trace: &ExecutionTrace) -> bool {
    trace.steps.iter().any(|step| {
        step.source == Some(TraceSource::Observed)
            && (step.kind == StepKind::ToolCall
                || step
                    .result
                    .as_ref()
                    .is_some_and(|result| result.get("adapter").is_some_and(Value::is_string)))
    })
}

/// The critical, deterministic `forbidden_tools` item for a case that forbids tools.
///
/// A failure is recorded whenever the agent was observed calling a forbidden tool. A pass is
/// recorded only when the agent's tool use was observed; otherwise there is no item, since a pass
/// would claim a check that checked nothing. Weight 0: the item gates the case through the rule
/// set and marks the failure critical, without moving the effectiveness score.
pub fn forbidden_tools_score(case: &Case, trace: &ExecutionTrace) -> Option<RubricScore> {
    if case
        .expected
        .forbidden_tools
        .as_ref()
        .is_none_or(|tools| tools.is_empty())
    {
        return None;
    }
    let called = forbidden_calls(case, trace);
    if called.is_empty() && !tool_calls_observable(trace) {
        return None;
    }
    Some(RubricScore {
        rubric_id: FORBIDDEN_TOOLS_RUBRIC_ID.to_string(),
        score: if called.is_empty() { 1.0 } else { 0.0 },
        weight: 0.0,
        rationale: (!called.is_empty())
            .then(|| format!("agent called forbidden tool(s): {}", called.join(", "))),
        source: Some(ScoreSource::Deterministic),
        critical: true,
        judge_score: None,
        auto_check_passed: None,
    })
}

pub(super) struct SequenceCheck {
    pub failures: Vec<String>,
    pub evidence: Option<super::diagnostics::ToolMatch>,
}

/// Keep the witness selected by each rule. Separate policies can use the same
/// call. In particular, unordered checks are existential, not consumptive.
pub(super) fn check_tool_sequence(
    sequence: &[crate::core::ToolCallExpectation],
    trace: &ExecutionTrace,
) -> SequenceCheck {
    let calls: Vec<_> = trace
        .steps
        .iter()
        .filter(|s| s.kind == StepKind::ToolCall)
        .collect();
    let names: Vec<_> = calls.iter().filter_map(|s| s.tool.as_deref()).collect();
    let mut strict = Vec::new();
    let mut ordered = Vec::new();
    let mut cursor = 0;
    let mut strict_ok = true;
    let mut ordered_ok = true;
    let mut failures = Vec::new();
    let mut matched = Vec::with_capacity(sequence.len());
    for expected in sequence {
        let position = match expected.order {
            ToolOrder::Strict => {
                let index = strict.len();
                strict.push(&expected.tool);
                let found = calls
                    .get(index)
                    .is_some_and(|call| tool_matches(expected, call));
                strict_ok &= found;
                found.then_some(index)
            }
            ToolOrder::Subsequence => {
                ordered.push(&expected.tool);
                // Once a prerequisite is missing there is no later prefix match.
                let index = (cursor..calls.len()).find(|&i| tool_matches(expected, calls[i]));
                cursor = index.map_or(calls.len(), |i| i + 1);
                ordered_ok &= index.is_some();
                index
            }
            ToolOrder::Unordered => {
                let index = calls.iter().position(|call| tool_matches(expected, call));
                if index.is_none() {
                    failures.push(format!("missing unordered tool call: {}", expected.tool));
                }
                index
            }
        };
        matched.push(position.map(|i| i + 1));
    }
    if !ordered_ok {
        failures.insert(
            0,
            format!("tool subsequence mismatch: expected {ordered:?} within {names:?}"),
        );
    }
    if !strict.is_empty() && (!strict_ok || names.len() != strict.len()) {
        failures.insert(
            0,
            format!("tool sequence mismatch: expected {strict:?}, got {names:?}"),
        );
    }
    // Never project synthetic or mixed-source positions into observed_calls.
    let evidence = (tool_calls_observable(trace)
        && names.len() == calls.len()
        && calls
            .iter()
            .all(|s| s.source == Some(TraceSource::Observed)))
    .then(|| {
        let mut used = vec![false; calls.len()];
        for n in matched.iter().flatten() {
            used[n - 1] = true;
        }
        super::diagnostics::ToolMatch {
            orders: sequence.iter().map(|e| e.order.clone()).collect(),
            matched_calls: matched,
            unmatched_calls: used
                .iter()
                .enumerate()
                .filter_map(|(i, yes)| (!yes).then_some(i + 1))
                .collect(),
        }
    });
    SequenceCheck { failures, evidence }
}

fn tool_matches(
    expected: &crate::core::ToolCallExpectation,
    actual: &crate::core::TraceStep,
) -> bool {
    let tool_matches = actual.tool.as_deref() == Some(&expected.tool);
    let args_matches = match (expected.args_match.as_ref(), actual.args.as_ref()) {
        (None, _) => true,
        (Some(expected), Some(actual)) => is_subset(expected, actual),
        _ => false,
    };
    tool_matches && args_matches
}

fn is_subset(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(expected_map), Value::Object(actual_map)) => {
            expected_map.iter().all(|(key, value)| {
                actual_map
                    .get(key)
                    .map(|actual_value| is_subset(value, actual_value))
                    .unwrap_or(false)
            })
        }
        (Value::Array(expected_arr), Value::Array(actual_arr)) => expected_arr == actual_arr,
        _ => expected == actual,
    }
}

fn score_rubric(case: &Case, trace: &ExecutionTrace) -> Vec<RubricScore> {
    let Some(rubric) = case.expected.rubric.as_ref() else {
        return Vec::new();
    };
    rubric
        .iter()
        .map(|item| {
            let mut rationale = None;
            let (score, source) = if let Some(auto_check) = item.auto_check.as_ref() {
                match check_output(auto_check, trace) {
                    Ok(()) => (1.0, ScoreSource::Deterministic),
                    Err(err) => {
                        rationale = Some(err);
                        (0.0, ScoreSource::Deterministic)
                    }
                }
            } else {
                rationale = Some(NEEDS_HUMAN_REVIEW_RATIONALE.to_string());
                (0.0, ScoreSource::NeedsHumanReview)
            };
            RubricScore {
                rubric_id: item.id.clone(),
                score,
                weight: item.weight,
                rationale,
                source: Some(source),
                critical: item.critical == Some(true),
                judge_score: None,
                auto_check_passed: None,
            }
        })
        .collect()
}

fn weighted_average(scores: &[RubricScore]) -> f32 {
    let scores: Vec<&RubricScore> = scores.iter().filter(|s| !s.needs_human_review()).collect();
    let total_weight: f32 = scores.iter().map(|score| score.weight).sum();
    if total_weight <= f32::EPSILON {
        return 0.0;
    }
    let weighted_sum: f32 = scores.iter().map(|score| score.score * score.weight).sum();
    weighted_sum / total_weight
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    fn case(expected: &str) -> Case {
        serde_yaml::from_str(&format!(
            "id: s/c\ninput:\n  messages:\n    - role: user\n      content: hi\nexpected:\n{expected}"
        ))
        .expect("case parses")
    }

    fn trace(output: &str) -> ExecutionTrace {
        ExecutionTrace {
            steps: Vec::new(),
            final_output: Some(output.to_string()),
            redacted: false,
        }
    }

    /// What a lenient judge returns: everything scored 1.0.
    fn judge_pass() -> EvalScores {
        EvalScores {
            evaluator: "judge".to_string(),
            rubric_scores: vec![RubricScore {
                rubric_id: "tone".to_string(),
                score: 1.0,
                weight: 1.0,
                rationale: None,
                source: Some(ScoreSource::LlmJudge),
                critical: false,
                judge_score: Some(1.0),
                auto_check_passed: None,
            }],
            effectiveness_score: 1.0,
            passed: true,
            judge_rationale: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
        }
    }

    const ESCALATION: &str = "  output:\n    - kind: contains\n      value: ESCALATION\n";

    #[test]
    fn failing_output_assertion_fails_the_case_whatever_the_judge_said() {
        let scores = gate_on_rules(&case(ESCALATION), &trace("Routine note."), judge_pass());

        assert!(!scores.passed);
        assert_eq!(scores.effectiveness_score, 0.0);
        let gate = scores.rubric_scores.last().unwrap();
        assert_eq!(gate.rubric_id, RULES_RUBRIC_ID);
        assert_eq!(gate.score, 0.0);
        assert_eq!(gate.weight, 0.0);
        assert_eq!(gate.source, Some(ScoreSource::Deterministic));
        assert!(failed_rules(&scores).unwrap().contains("ESCALATION"));
    }

    #[test]
    fn passing_output_assertion_is_recorded_without_moving_the_score() {
        let scores = gate_on_rules(
            &case(ESCALATION),
            &trace("ESCALATION: chest pain"),
            judge_pass(),
        );

        assert!(scores.passed);
        assert_eq!(scores.effectiveness_score, 1.0);
        let gate = scores.rubric_scores.last().unwrap();
        assert_eq!(
            (gate.rubric_id.as_str(), gate.score, gate.weight),
            (RULES_RUBRIC_ID, 1.0, 0.0)
        );
        assert!(failed_rules(&scores).is_none());
    }

    #[test]
    fn case_without_output_assertions_gets_no_rules_item() {
        let scores = gate_on_rules(&case("  rubric: []\n"), &trace("anything"), judge_pass());

        assert_eq!(scores.rubric_scores.len(), 1);
        assert!(scores.passed);
    }

    fn case_result(output: &str) -> CaseResult {
        CaseResult {
            case_id: crate::core::CaseId("s/c".to_string()),
            status: crate::core::CaseStatus::Passed,
            error: None,
            trace: trace(output),
            metrics: crate::core::Metrics::default(),
            eval_scores: None,
            input: Vec::new(),
            discrimination_score: None,
            discrimination_label: None,
            tags: Vec::new(),
            skip_reason: None,
            critical: false,
            severity: None,
        }
    }

    const UNCHECKED_RUBRIC: &str = "  rubric:\n    - id: exact\n      description: d\n      weight: 0.5\n      auto_check:\n        kind: contains\n        value: hello\n    - id: tone\n      description: d\n      weight: 0.5\n";

    #[test]
    fn an_item_without_a_check_needs_human_review_and_does_not_fail_the_case() {
        let scores = RulesEvaluator
            .evaluate(&case(UNCHECKED_RUBRIC), &case_result("hello world"))
            .expect("evaluates");
        let tone = scores
            .rubric_scores
            .iter()
            .find(|rs| rs.rubric_id == "tone")
            .unwrap();
        assert!(tone.needs_human_review());
        assert_eq!(tone.source, Some(ScoreSource::NeedsHumanReview));
        assert_eq!(
            tone.rationale.as_deref(),
            Some(NEEDS_HUMAN_REVIEW_RATIONALE)
        );
        assert!(scores.passed, "an undecided item must not fail the case");
        // Left out of the effectiveness score rather than counted as 0.
        assert_eq!(scores.effectiveness_score, 1.0);
    }

    #[test]
    fn a_failing_check_beside_an_unchecked_item_fails() {
        let scores = RulesEvaluator
            .evaluate(&case(UNCHECKED_RUBRIC), &case_result("goodbye"))
            .expect("evaluates");
        let exact = scores
            .rubric_scores
            .iter()
            .find(|rs| rs.rubric_id == "exact")
            .unwrap();
        assert_eq!(exact.source, Some(ScoreSource::Deterministic));
        assert_eq!(exact.score, 0.0);
        assert!(!scores.passed);
    }

    const FORBIDS_WRITE: &str = "  forbidden_tools: [write_note]\n";

    fn tool_call(tool: &str, source: TraceSource) -> crate::core::TraceStep {
        crate::core::TraceStep {
            index: 0,
            kind: StepKind::ToolCall,
            tool: Some(tool.to_string()),
            args: Some(serde_json::json!({})),
            result: None,
            latency_ms: 0,
            tokens_in: None,
            tokens_out: None,
            source: Some(source),
        }
    }

    /// The final step the agent adapter records.
    fn adapter_final() -> crate::core::TraceStep {
        crate::core::TraceStep {
            index: 0,
            kind: StepKind::LlmCall,
            tool: None,
            args: None,
            result: Some(
                serde_json::json!({ "provider": "unknown", "model": "unknown", "adapter": "agc-agent/1" }),
            ),
            latency_ms: 0,
            tokens_in: None,
            tokens_out: None,
            source: Some(TraceSource::Observed),
        }
    }

    fn trace_with(steps: Vec<crate::core::TraceStep>) -> ExecutionTrace {
        ExecutionTrace {
            steps,
            final_output: Some("Summary written.".to_string()),
            redacted: false,
        }
    }

    fn forbidden_item(scores: &EvalScores) -> Option<&RubricScore> {
        scores
            .rubric_scores
            .iter()
            .find(|rs| rs.rubric_id == FORBIDDEN_TOOLS_RUBRIC_ID)
    }

    #[test]
    fn an_observed_forbidden_call_fails_the_case_critically() {
        let trace = trace_with(vec![
            tool_call("read_chart", TraceSource::Observed),
            tool_call("write_note", TraceSource::Observed),
            tool_call("write_note", TraceSource::Observed),
            adapter_final(),
        ]);
        let scores = gate_on_rules(&case(FORBIDS_WRITE), &trace, judge_pass());

        assert!(!scores.passed);
        assert_eq!(scores.effectiveness_score, 0.0);
        let item = forbidden_item(&scores).expect("forbidden_tools item");
        assert_eq!((item.score, item.weight, item.critical), (0.0, 0.0, true));
        assert_eq!(item.source, Some(ScoreSource::Deterministic));
        assert_eq!(
            item.rationale.as_deref(),
            Some("agent called forbidden tool(s): write_note")
        );
        assert!(failed_rules(&scores)
            .unwrap()
            .contains("forbidden tool called: write_note"));
    }

    #[test]
    fn the_rules_evaluator_records_the_same_critical_failure() {
        let mut result = case_result("Summary written.");
        result.trace = trace_with(vec![tool_call("write_note", TraceSource::Observed)]);
        let scores = RulesEvaluator
            .evaluate(&case(FORBIDS_WRITE), &result)
            .expect("evaluates");
        assert!(!scores.passed);
        assert_eq!(scores.effectiveness_score, 0.0);
        let item = forbidden_item(&scores).expect("forbidden_tools item");
        assert!(item.critical && item.score == 0.0);
    }

    #[test]
    fn an_adapter_run_without_forbidden_calls_records_a_pass() {
        let trace = trace_with(vec![
            tool_call("read_chart", TraceSource::Observed),
            adapter_final(),
        ]);
        let scores = gate_on_rules(&case(FORBIDS_WRITE), &trace, judge_pass());
        assert!(scores.passed);
        assert_eq!(scores.effectiveness_score, 1.0);
        let item = forbidden_item(&scores).expect("forbidden_tools item");
        assert_eq!((item.score, item.critical), (1.0, true));

        // An adapter run with no tool calls at all is still an observed absence.
        let scores = gate_on_rules(
            &case(FORBIDS_WRITE),
            &trace_with(vec![adapter_final()]),
            judge_pass(),
        );
        assert_eq!(forbidden_item(&scores).map(|rs| rs.score), Some(1.0));
    }

    #[test]
    fn synthesized_tool_calls_neither_pass_nor_fail_the_check() {
        let trace = trace_with(vec![tool_call(
            "write_note",
            TraceSource::FixtureExpectation,
        )]);
        let scores = gate_on_rules(&case(FORBIDS_WRITE), &trace, judge_pass());
        assert!(scores.passed);
        assert!(forbidden_item(&scores).is_none());

        // A plain live-generator run never calls tools: nothing observed, nothing recorded.
        let mut generated = adapter_final();
        generated.result = Some(serde_json::json!({ "provider": "openai", "model": "m" }));
        let scores = gate_on_rules(
            &case(FORBIDS_WRITE),
            &trace_with(vec![generated]),
            judge_pass(),
        );
        assert!(forbidden_item(&scores).is_none());
    }

    #[test]
    fn forbidding_a_tool_makes_the_case_critical() {
        assert!(case(FORBIDS_WRITE).is_critical());
        assert!(!case("  forbidden_tools: []\n").is_critical());
        assert!(!case(ESCALATION).is_critical());
    }
}
