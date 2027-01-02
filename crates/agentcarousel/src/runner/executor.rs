use super::tracer::{SecretScrubber, Tracer};
use super::{agent_adapter, generator, GenerationMode, RunnerConfig};
use crate::core::{
    Case, CaseResult, CaseStatus, ExecutionTrace, Metrics, StepKind, TraceSource, TraceStep,
};
use crate::evaluators::{evaluate_case, Evaluator, RulesEvaluator};
use crate::fixtures::{MockEngine, MockReply};
use serde_json::json;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

/// Run a single [`crate::Case`]: replay tool expectations against [`crate::MockEngine`], apply
/// output rules when enabled, and return a [`crate::CaseResult`].
pub async fn run_case(case: Case, mock_engine: &MockEngine, config: &RunnerConfig) -> CaseResult {
    // The lightweight assertion path does not score rubric items. For rubric cases
    // use the same deterministic evaluator as eval, without invoking a model.
    let rubric = case
        .expected
        .rubric
        .as_ref()
        .is_some_and(|items| !items.is_empty());
    let outcome_case = case.expected.outcome().ok().flatten().map(|_| case.clone());
    let mut result = if rubric {
        let mut result = run_case_inner(case.clone(), mock_engine, config, false, None, None).await;
        if result.status == CaseStatus::Passed {
            match RulesEvaluator.evaluate(&case, &result) {
                Ok(mut scores) => {
                    scrub_rationales(&mut result, &mut scores);
                    if !scores.passed {
                        result.status = CaseStatus::Failed;
                        result.error = Some("A deterministic check failed.".into());
                    } else if scores
                        .rubric_scores
                        .iter()
                        .any(|item| item.needs_human_review())
                    {
                        result.status = CaseStatus::NeedsHumanReview;
                        result.error = Some("A rubric criterion needs human review.".into());
                    }
                    result.eval_scores = Some(scores);
                }
                Err(err) => {
                    result.status = CaseStatus::Error;
                    result.error = Some(err.to_string());
                }
            }
        }
        result
    } else {
        run_case_inner(case, mock_engine, config, true, None, None).await
    };
    Tracer::new(SecretScrubber).scrub_trace(&mut result.trace);
    if let Some(case) = outcome_case {
        let mut variants = crate::core::ResponseVariants::default();
        variants.observe(result.trace.final_output.as_deref());
        result.metrics.rotations_v1 = Some(crate::core::Rotations::record(
            &case,
            std::slice::from_ref(&result),
            variants,
        ));
    }
    result
}

pub(super) fn scrub_rationales(result: &mut CaseResult, scores: &mut crate::core::EvalScores) {
    // The test runner checks the original trace. A failing pattern can
    // quote matched output, so scrub it before storing the rationale.
    for item in &mut scores.rubric_scores {
        if let Some(text) = &mut item.rationale {
            let (clean, changed) = SecretScrubber.scrub_string(text);
            *text = clean;
            result.trace.redacted |= changed;
        }
    }
}

/// Same execution path as [`run_case`](crate::run_case) but skips embedded rules scoring
/// (used by the eval harness before attaching evaluator scores).
pub async fn run_case_unscored(
    case: Case,
    mock_engine: &MockEngine,
    config: &RunnerConfig,
    generator_unavailable: Option<Arc<AtomicBool>>,
    repetition: Option<u32>,
    local_rules: bool,
    variants: &mut crate::core::ResponseVariants,
) -> CaseResult {
    let mut result = run_case_inner(
        case,
        mock_engine,
        config,
        false,
        generator_unavailable.as_deref(),
        repetition,
    )
    .await;
    if local_rules {
        variants.observe(result.trace.final_output.as_deref());
    } else {
        record_and_scrub(&mut result.trace, variants);
    }
    result
}

fn record_and_scrub(trace: &mut ExecutionTrace, variants: &mut crate::core::ResponseVariants) {
    variants.observe(trace.final_output.as_deref());
    Tracer::new(SecretScrubber).scrub_trace(trace);
}

// Local rules see the original. Scrub before external evaluation or storage.
async fn run_case_inner(
    case: Case,
    mock_engine: &MockEngine,
    config: &RunnerConfig,
    evaluate_rules: bool,
    generator_unavailable: Option<&AtomicBool>,
    repetition: Option<u32>,
) -> CaseResult {
    let start = Instant::now();
    let input = case.input.messages.clone();
    let mut trace = ExecutionTrace {
        steps: Vec::new(),
        final_output: None,
        redacted: false,
    };
    let mut metrics = Metrics::default();
    let mut error = None;
    let mut status = CaseStatus::Passed;

    if let (Some(adapter), GenerationMode::Live) = (config.agent.as_ref(), config.generation_mode) {
        // Agent adapter: the agent's own tool calls are the trace. Nothing is synthesized
        // from expected.tool_sequence. This deadline covers the entire adapter exchange.
        // Dropping the future cancels HTTP I/O or kills the subprocess.
        let limit =
            std::time::Duration::from_secs(case.timeout_secs.unwrap_or(config.timeout_secs));
        let outcome = match tokio::time::timeout(
            limit,
            agent_adapter::run_agent_case(&case, mock_engine, adapter, config.mock_strict),
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(_) => return timeout_result(case.id, input, case.tags),
        };
        trace.redacted = outcome.redacted;
        trace.steps = outcome.steps;
        trace.final_output = outcome.final_output;
        metrics.tool_calls = outcome.tool_calls;
        if trace.final_output.is_some() {
            metrics.llm_calls = 1;
            metrics.tokens_in = outcome.tokens_in;
            metrics.tokens_out = outcome.tokens_out;
        }
        if let Some(err) = outcome.error {
            status = CaseStatus::Error;
            error = Some(err);
        }
        return finish_case(
            case,
            input,
            trace,
            metrics,
            status,
            error,
            evaluate_rules,
            start,
        );
    }

    if let Some(tool_sequence) = case.expected.tool_sequence.as_ref() {
        for expectation in tool_sequence {
            let args = expectation.args_match.clone().unwrap_or_else(|| json!({}));
            let step_index = trace.steps.len() as u32;
            trace.steps.push(TraceStep {
                index: step_index,
                kind: StepKind::ToolCall,
                tool: Some(expectation.tool.clone()),
                args: Some(args.clone()),
                result: None,
                latency_ms: 0,
                tokens_in: None,
                tokens_out: None,
                source: Some(TraceSource::FixtureExpectation),
            });
            metrics.tool_calls += 1;

            let reply = mock_engine.match_reply(&expectation.tool, &args);
            match reply {
                Some(reply) => {
                    let response = match reply {
                        MockReply::Result(value) => value,
                        MockReply::Error(message) => json!({ "error": message }),
                    };
                    trace.steps.push(TraceStep {
                        index: trace.steps.len() as u32,
                        kind: StepKind::ToolResult,
                        tool: Some(expectation.tool.clone()),
                        args: None,
                        result: Some(response),
                        latency_ms: 0,
                        tokens_in: None,
                        tokens_out: None,
                        source: Some(TraceSource::Mock),
                    });
                }
                None if config.mock_strict => {
                    status = CaseStatus::Error;
                    error = Some(mock_engine.describe_miss(&expectation.tool, &args));
                    break;
                }
                None if config.offline => {
                    status = CaseStatus::Error;
                    error = Some(mock_engine.describe_miss(&expectation.tool, &args));
                    break;
                }
                None => {
                    trace.steps.push(TraceStep {
                        index: trace.steps.len() as u32,
                        kind: StepKind::ToolResult,
                        tool: Some(expectation.tool.clone()),
                        args: None,
                        result: None,
                        latency_ms: 0,
                        tokens_in: None,
                        tokens_out: None,
                        source: Some(TraceSource::FixtureExpectation),
                    });
                }
            }
        }
    }

    if status == CaseStatus::Passed {
        let case_id = case.id.0.clone();
        let mut args = json!({ "case_id": case_id });
        if let Some(n) = repetition {
            args["repetition"] = json!(n)
        }

        let use_mock = match config.generation_mode {
            GenerationMode::MockOnly => true,
            GenerationMode::Live | GenerationMode::Batch => false,
        };

        // Attempt mock lookup once; branch on the result to avoid a double call.
        let mock_response = if use_mock {
            if repetition.is_some() {
                mock_engine.indexed(&args)
            } else {
                mock_engine.match_reply("agent_response", &args)
            }
        } else {
            None
        };

        if let Some(reply) = mock_response {
            match reply {
                MockReply::Result(response) => {
                    trace.final_output = Some(extract_output(response));
                }
                MockReply::Error(message) => {
                    status = CaseStatus::Error;
                    error = Some(format!("agent_response mock returned an error: {message}"));
                }
            }
        } else {
            match config.generation_mode {
                GenerationMode::Live | GenerationMode::Batch => {
                    let live_start = Instant::now();
                    match generator::generate_case_output(&case, config).await {
                        Ok(generated) => {
                            trace.final_output = Some(generated.output);
                            trace.steps.push(TraceStep {
                                index: trace.steps.len() as u32,
                                kind: StepKind::LlmCall,
                                tool: None,
                                args: None,
                                result: Some(generator::generation_step_result(
                                    generator::GeneratorProvider::from_model(
                                        config.generator_model.as_deref().unwrap_or_default(),
                                    ),
                                    config.generator_model.as_deref().unwrap_or("unknown-model"),
                                )),
                                latency_ms: live_start.elapsed().as_millis() as u64,
                                tokens_in: generated
                                    .tokens_in
                                    .and_then(|value| u32::try_from(value).ok()),
                                tokens_out: generated
                                    .tokens_out
                                    .and_then(|value| u32::try_from(value).ok()),
                                source: Some(TraceSource::Observed),
                            });
                            metrics.llm_calls += 1;
                            if !generated.retried {
                                metrics.tokens_in = generated.tokens_in;
                                metrics.tokens_out = generated.tokens_out;
                            }
                        }
                        Err(err) => {
                            if err.is_fatal() {
                                if let Some(flag) = generator_unavailable {
                                    if !flag.swap(true, Ordering::AcqRel) {
                                        eprintln!(
                                            "warn: generator permanently unavailable ({}), skipping remaining cases",
                                            err
                                        );
                                    }
                                }
                            }
                            status = CaseStatus::Error;
                            error = Some(format!("live generation failed: {err}"));
                        }
                    }
                }
                GenerationMode::MockOnly => {
                    if case.expected.output.is_some() && (config.mock_strict || config.offline) {
                        status = CaseStatus::Error;
                        error = Some(mock_engine.describe_miss("agent_response", &args));
                    } else {
                        status = CaseStatus::Error;
                        error = Some(
                            "missing agent_response mock; supply a recorded response".to_string(),
                        );
                    }
                }
            }
        }
    }

    finish_case(
        case,
        input,
        trace,
        metrics,
        status,
        error,
        evaluate_rules,
        start,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_case(
    case: Case,
    input: Vec<crate::core::Message>,
    trace: ExecutionTrace,
    mut metrics: Metrics,
    mut status: CaseStatus,
    mut error: Option<String>,
    evaluate_rules: bool,
    start: Instant,
) -> CaseResult {
    if status == CaseStatus::Passed && evaluate_rules {
        let evaluation = evaluate_case(&case, &trace);
        if !evaluation.passed {
            status = CaseStatus::Failed;
            error = Some(evaluation.failures.join("; "));
        }
    }

    metrics.total_steps = trace.steps.len() as u32;
    metrics.total_latency_ms = start.elapsed().as_millis() as u64;

    CaseResult {
        case_id: case.id,
        status,
        error,
        trace,
        metrics,
        eval_scores: None,
        input,
        discrimination_score: None,
        discrimination_label: None,
        tags: case.tags,
        skip_reason: None,
        critical: false,
        severity: None,
    }
}

pub fn timeout_result(
    case_id: crate::core::CaseId,
    input: Vec<crate::core::Message>,
    tags: Vec<String>,
) -> CaseResult {
    CaseResult {
        case_id,
        status: CaseStatus::TimedOut,
        error: Some("case timed out".to_string()),
        trace: ExecutionTrace {
            steps: Vec::new(),
            final_output: None,
            redacted: false,
        },
        metrics: Metrics::default(),
        eval_scores: None,
        input,
        discrimination_score: None,
        discrimination_label: None,
        tags,
        skip_reason: None,
        critical: false,
        severity: None,
    }
}

fn extract_output(response: serde_json::Value) -> String {
    match response {
        serde_json::Value::String(value) => value,
        serde_json::Value::Object(mut map) => map
            .remove("content")
            .and_then(|value| value.as_str().map(|value| value.to_string()))
            .unwrap_or_else(|| serde_json::Value::Object(map).to_string()),
        other => other.to_string(),
    }
}

#[test]
fn response_identity_precedes_scrubbing() {
    let case: Case =
        serde_json::from_value(json!({"id":"test","input":{"messages":[]},"expected":{}})).unwrap();
    let mut variants = crate::core::ResponseVariants::default();
    let results = [
        "Bearer syntheticA",
        "Bearer syntheticB",
        "Bearer syntheticA",
    ]
    .map(|reply| {
        let mut result = timeout_result(case.id.clone(), vec![], vec![]);
        result.status = CaseStatus::Passed;
        result.trace.final_output = Some(reply.into());
        record_and_scrub(&mut result.trace, &mut variants);
        assert_eq!(
            result.trace.final_output.as_deref(),
            Some("Bearer [REDACTED]")
        );
        result
    });
    let rotations = crate::core::Rotations::record(&case, &results, variants);
    assert_eq!(rotations.variant_counts, Some(vec![2, 1]));
    assert!(!serde_json::to_string(&rotations)
        .unwrap()
        .contains("synthetic"));
}
