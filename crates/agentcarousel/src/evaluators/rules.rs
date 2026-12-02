use agentcarousel_core::{
    Case, CaseResult, EvalScores, ExecutionTrace, RubricScore, ScoreSource, StepKind, ToolOrder,
    NEEDS_HUMAN_REVIEW_RATIONALE,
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

    if let Some(sequence) = case.expected.tool_sequence.as_ref() {
        if !sequence.is_empty() {
            failures.extend(check_tool_sequence(sequence, trace));
        }
    }

    if let Some(assertions) = case.expected.output.as_ref() {
        for assertion in assertions {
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

/// Apply a case's output assertions and tool-sequence checks to scores from the judge, golden
/// or process evaluator. They are necessary conditions under every evaluator: a failure fails
/// the case (effectiveness 0, not passed) whatever the other evaluator scored.
///
/// The result is recorded as a deterministic `rules` item with weight 0, so it gates the case
/// without moving its effectiveness score. A passing result is recorded only when the case has
/// output assertions: tool-sequence checks alone run against steps the runner synthesized from
/// the fixture, and recording them as a pass would claim a check that checked nothing.
pub fn gate_on_rules(case: &Case, trace: &ExecutionTrace, mut scores: EvalScores) -> EvalScores {
    let has_output_assertions = case
        .expected
        .output
        .as_ref()
        .is_some_and(|assertions| !assertions.is_empty());
    let evaluation = evaluate_case(case, trace);
    if evaluation.passed && !has_output_assertions {
        return scores;
    }
    scores.rubric_scores.push(RubricScore {
        rubric_id: RULES_RUBRIC_ID.to_string(),
        score: if evaluation.passed { 1.0 } else { 0.0 },
        weight: 0.0,
        rationale: (!evaluation.passed).then(|| evaluation.failures.join("; ")),
        source: Some(ScoreSource::Deterministic),
        critical: false,
        judge_score: None,
        auto_check_passed: None,
    });
    if !evaluation.passed {
        scores.effectiveness_score = 0.0;
        scores.passed = false;
    }
    scores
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

        if !evaluation.passed {
            rubric_scores.push(RubricScore {
                rubric_id: RULES_RUBRIC_ID.to_string(),
                score: 0.0,
                weight: 1.0,
                rationale: Some(evaluation.failures.join("; ")),
                source: Some(ScoreSource::Deterministic),
                critical: false,
                judge_score: None,
                auto_check_passed: None,
            });
        }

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

fn check_tool_sequence(
    sequence: &[agentcarousel_core::ToolCallExpectation],
    trace: &ExecutionTrace,
) -> Vec<String> {
    let actual_steps: Vec<&agentcarousel_core::TraceStep> = trace
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::ToolCall)
        .collect();

    let actual_tools: Vec<String> = actual_steps
        .iter()
        .filter_map(|step| step.tool.clone())
        .collect();

    let mut failures = Vec::new();
    let strict_expected: Vec<&agentcarousel_core::ToolCallExpectation> = sequence
        .iter()
        .filter(|expectation| expectation.order == ToolOrder::Strict)
        .collect();

    if !strict_expected.is_empty()
        && (actual_tools.len() != strict_expected.len()
            || !strict_expected
                .iter()
                .zip(actual_steps.iter())
                .all(|(expected, actual)| tool_matches(expected, actual)))
    {
        failures.push(format!(
            "tool sequence mismatch: expected {:?}, got {:?}",
            strict_expected
                .iter()
                .map(|expectation| expectation.tool.clone())
                .collect::<Vec<_>>(),
            actual_tools
        ));
    }

    let subsequence_expected: Vec<&agentcarousel_core::ToolCallExpectation> = sequence
        .iter()
        .filter(|expectation| expectation.order == ToolOrder::Subsequence)
        .collect();
    if !subsequence_expected.is_empty() && !is_subsequence(&subsequence_expected, &actual_steps) {
        failures.push(format!(
            "tool subsequence mismatch: expected {:?} within {:?}",
            subsequence_expected
                .iter()
                .map(|expectation| expectation.tool.clone())
                .collect::<Vec<_>>(),
            actual_tools
        ));
    }

    let unordered_expected: Vec<&agentcarousel_core::ToolCallExpectation> = sequence
        .iter()
        .filter(|expectation| expectation.order == ToolOrder::Unordered)
        .collect();
    for expected in unordered_expected {
        if !actual_steps
            .iter()
            .any(|actual| tool_matches(expected, actual))
        {
            failures.push(format!("missing unordered tool call: {}", expected.tool));
        }
    }

    failures
}

fn is_subsequence(
    expected: &[&agentcarousel_core::ToolCallExpectation],
    actual: &[&agentcarousel_core::TraceStep],
) -> bool {
    let mut index = 0;
    for item in actual {
        if expected
            .get(index)
            .map(|expectation| tool_matches(expectation, item))
            .unwrap_or(false)
        {
            index += 1;
            if index == expected.len() {
                return true;
            }
        }
    }
    expected.is_empty()
}

fn tool_matches(
    expected: &agentcarousel_core::ToolCallExpectation,
    actual: &agentcarousel_core::TraceStep,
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
            case_id: agentcarousel_core::CaseId("s/c".to_string()),
            status: agentcarousel_core::CaseStatus::Passed,
            error: None,
            trace: trace(output),
            metrics: agentcarousel_core::Metrics::default(),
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
}
