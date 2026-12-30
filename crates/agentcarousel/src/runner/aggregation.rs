use crate::core::{
    Case, CaseId, CaseResult, CaseStatus, EvalScores, ExecutionTrace, Metrics, OverallStatus,
    ProviderErrorMetrics, RubricScore, RunSummary, Severity,
};
use crate::evaluators::EvaluatorKind;
use std::collections::{HashMap, HashSet};

/// Not-tested placeholder for a suite case that produced no result (assurance spec INV-1).
fn not_tested_result(
    case_id: CaseId,
    tags: Vec<String>,
    critical: bool,
    severity: Option<Severity>,
    reason: &str,
) -> CaseResult {
    CaseResult {
        case_id,
        status: CaseStatus::Skipped,
        error: None,
        trace: ExecutionTrace {
            steps: Vec::new(),
            final_output: None,
            redacted: false,
        },
        metrics: Metrics::default(),
        eval_scores: None,
        input: Vec::new(),
        discrimination_score: None,
        discrimination_label: None,
        tags,
        skip_reason: Some(reason.to_string()),
        critical,
        severity,
    }
}

/// A case the runner was asked to execute: id, tags, whether it is critical, and its severity.
pub(super) type PlannedCase = (CaseId, Vec<String>, bool, Option<Severity>);

/// Record every suite case that has no result: planned cases never reached (e.g. after
/// `--fail-fast`) as `not_executed`, and filtered-out cases as `excluded_by_filter`.
pub(super) fn append_not_tested(
    results: &mut Vec<CaseResult>,
    planned: &[PlannedCase],
    excluded: Vec<Case>,
) {
    let seen: HashSet<String> = results.iter().map(|r| r.case_id.0.clone()).collect();
    for (case_id, tags, critical, severity) in planned {
        if !seen.contains(&case_id.0) {
            results.push(not_tested_result(
                case_id.clone(),
                tags.clone(),
                *critical,
                *severity,
                "not_executed",
            ));
        }
    }
    for case in excluded {
        if !seen.contains(&case.id.0) {
            let critical = case.is_critical();
            let severity = case.severity;
            results.push(not_tested_result(
                case.id,
                case.tags,
                critical,
                severity,
                "excluded_by_filter",
            ));
        }
    }
}

/// Copy each planned case's criticality and severity onto its result.
pub(super) fn mark_critical(results: &mut [CaseResult], planned: &[PlannedCase]) {
    let critical: HashSet<&str> = planned
        .iter()
        .filter(|(_, _, critical, _)| *critical)
        .map(|(id, _, _, _)| id.0.as_str())
        .collect();
    let severity: HashMap<&str, Severity> = planned
        .iter()
        .filter_map(|(id, _, _, sev)| sev.map(|s| (id.0.as_str(), s)))
        .collect();
    for result in results.iter_mut() {
        if critical.contains(result.case_id.0.as_str()) {
            result.critical = true;
        }
        if let Some(sev) = severity.get(result.case_id.0.as_str()) {
            result.severity = Some(*sev);
        }
    }
}

pub(super) fn aggregate_case_results(
    case: &Case,
    results: &[CaseResult],
    runs: u32,
    effectiveness_threshold: f32,
    variants: crate::core::ResponseVariants,
) -> CaseResult {
    let status = aggregate_status(results);
    let mut metrics = aggregate_metrics(results, runs);
    metrics.rotations_v1 = Some(crate::core::Rotations::record(case, results, variants));
    let eval_scores = aggregate_eval_scores(results, effectiveness_threshold);
    let representative = results
        .iter()
        .find(|result| result.status == CaseStatus::Passed)
        .unwrap_or_else(|| results.first().expect("at least one run"));

    let error = if status == CaseStatus::Flaky {
        Some("inconsistent results across runs".to_string())
    } else {
        representative.error.clone()
    };

    CaseResult {
        case_id: case.id.clone(),
        status,
        error,
        trace: representative.trace.clone(),
        metrics,
        eval_scores,
        input: case.input.messages.clone(),
        discrimination_score: None,
        discrimination_label: None,
        tags: case.tags.clone(),
        skip_reason: None,
        critical: false,
        severity: case.severity,
    }
}

fn aggregate_status(results: &[CaseResult]) -> CaseStatus {
    let unique: HashSet<CaseStatus> = results.iter().map(|result| result.status.clone()).collect();
    if unique.len() == 1 {
        unique.into_iter().next().unwrap_or(CaseStatus::Error)
    } else if unique
        .iter()
        .all(|s| matches!(s, CaseStatus::Passed | CaseStatus::NeedsHumanReview))
    {
        // Some runs passed and some still need a human: the case is held, not flaky, because no
        // run failed and a human still has to decide the undecided items.
        CaseStatus::NeedsHumanReview
    } else {
        CaseStatus::Flaky
    }
}

fn aggregate_metrics(results: &[CaseResult], runs: u32) -> Metrics {
    let mut metrics = Metrics::default();
    let count = results.len() as u64;
    if count == 0 {
        return metrics;
    }

    let sum_latency: u64 = results
        .iter()
        .map(|result| result.metrics.total_latency_ms)
        .sum();
    let sum_llm: u32 = results.iter().map(|result| result.metrics.llm_calls).sum();
    let sum_tool: u32 = results.iter().map(|result| result.metrics.tool_calls).sum();
    let sum_steps: u32 = results
        .iter()
        .map(|result| result.metrics.total_steps)
        .sum();

    let usage = crate::core::UsageV1::collect_usage(results);
    metrics.usage_v1 = Some(usage);
    let mean_latency = sum_latency as f64 / count as f64;
    metrics.total_latency_ms = mean_latency.round() as u64;
    metrics.llm_calls = sum_llm / count as u32;
    metrics.tool_calls = sum_tool / count as u32;
    metrics.total_steps = sum_steps / count as u32;
    metrics.tokens_in = usage.generator.input.mean();
    metrics.tokens_out = usage.generator.output.mean();
    metrics.judge_tokens_in = usage.judge.input.mean();
    metrics.judge_tokens_out = usage.judge.output.mean();
    metrics.estimated_cost_usd = results
        .iter()
        .map(|r| r.metrics.estimated_cost_usd)
        .sum::<Option<f64>>()
        .map(|sum| sum / count as f64);
    if count > 1 {
        let latency_variance = results
            .iter()
            .map(|result| {
                let diff = result.metrics.total_latency_ms as f64 - mean_latency;
                diff * diff
            })
            .sum::<f64>()
            / count as f64;
        metrics.latency_variance_ms2 = Some(latency_variance);
        metrics.latency_stddev_ms = Some(latency_variance.sqrt());
    }
    let (effectiveness_variance, effectiveness_stddev) = effectiveness_variance_stats(results);
    metrics.effectiveness_variance = effectiveness_variance;
    metrics.effectiveness_stddev = effectiveness_stddev;
    metrics.runs_attempted = runs;
    let succeeded = results
        .iter()
        .filter(|result| result.status == CaseStatus::Passed)
        .count() as u32;
    metrics.runs_succeeded = Some(succeeded);
    if runs > 0 {
        metrics.error_rate = Some(1.0 - (succeeded as f32 / runs as f32));
    }
    metrics.consistency_score = Some(consistency_score(results));
    metrics.provider_errors = sum_provider_errors(results);
    metrics
}

fn effectiveness_variance_stats(results: &[CaseResult]) -> (Option<f32>, Option<f32>) {
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut count = 0.0_f64;
    for result in results {
        if let Some(scores) = result.eval_scores.as_ref() {
            let value = scores.effectiveness_score as f64;
            sum += value;
            sum_sq += value * value;
            count += 1.0;
        }
    }
    if count <= 1.0 {
        return (None, None);
    }
    let mean = sum / count;
    let variance = ((sum_sq / count) - (mean * mean)).max(0.0);
    let stddev = variance.sqrt();
    (Some(variance as f32), Some(stddev as f32))
}

pub(super) fn sum_provider_errors(results: &[CaseResult]) -> ProviderErrorMetrics {
    let mut metrics = ProviderErrorMetrics::default();
    for result in results {
        metrics.status_429 += result.metrics.provider_errors.status_429;
        metrics.status_500 += result.metrics.provider_errors.status_500;
        metrics.status_503 += result.metrics.provider_errors.status_503;
        metrics.status_504 += result.metrics.provider_errors.status_504;
    }
    metrics
}

pub(super) fn apply_provider_error_metrics(result: &mut CaseResult) {
    let Some(error) = result.error.as_deref() else {
        return;
    };
    let Some(status) = extract_http_status(error) else {
        return;
    };
    match status {
        429 => result.metrics.provider_errors.status_429 += 1,
        500 => result.metrics.provider_errors.status_500 += 1,
        503 => result.metrics.provider_errors.status_503 += 1,
        504 => result.metrics.provider_errors.status_504 += 1,
        _ => {}
    }
}

fn extract_http_status(error: &str) -> Option<u16> {
    let candidates = [429_u16, 500, 503, 504];
    for code in candidates {
        let code_str = code.to_string();
        let patterns = [
            format!("({code_str})"),
            format!(" {code_str} "),
            format!(" {code_str}:"),
            format!(" {code_str})"),
        ];
        if patterns.iter().any(|pattern| error.contains(pattern)) {
            return Some(code);
        }
    }
    None
}

fn aggregate_eval_scores(
    results: &[CaseResult],
    effectiveness_threshold: f32,
) -> Option<EvalScores> {
    let collected: Vec<&EvalScores> = results
        .iter()
        .filter_map(|result| result.eval_scores.as_ref())
        .collect();
    if collected.is_empty() {
        return None;
    }

    let evaluator = collected
        .first()
        .map(|scores| scores.evaluator.clone())
        .unwrap_or_else(|| EvaluatorKind::Rules.as_str().to_string());
    // Repeating an identical score must preserve it, even at zero tolerance.
    let effectiveness_score = (collected
        .iter()
        .map(|scores| f64::from(scores.effectiveness_score))
        .sum::<f64>()
        / collected.len() as f64) as f32;

    #[derive(Default)]
    struct RubricAccumulator {
        sum_score: f64,
        weight: f32,
        count: u32,
        rationale: Option<String>,
        source: Option<crate::core::ScoreSource>,
        critical: bool,
        judge_sum: f64,
        judge_count: u32,
        auto_check_passed: Option<bool>,
    }
    let mut rubric_map: HashMap<String, RubricAccumulator> = HashMap::new();
    for scores in &collected {
        for rubric in &scores.rubric_scores {
            let entry = rubric_map
                .entry(rubric.rubric_id.clone())
                .or_insert_with(|| RubricAccumulator {
                    weight: rubric.weight,
                    ..Default::default()
                });
            entry.sum_score += f64::from(rubric.score);
            entry.count += 1;
            if entry.rationale.is_none() {
                entry.rationale = rubric.rationale.clone();
            }
            entry.source = merge_score_source(entry.source, rubric.source);
            entry.critical |= rubric.critical;
            if let Some(judge_score) = rubric.judge_score {
                entry.judge_sum += f64::from(judge_score);
                entry.judge_count += 1;
            }
            // Passed across runs only if the check passed in every run that paired it.
            if let Some(passed) = rubric.auto_check_passed {
                entry.auto_check_passed = Some(entry.auto_check_passed.unwrap_or(true) && passed);
            }
        }
    }
    let rubric_scores = rubric_map
        .into_iter()
        .map(|(rubric_id, acc)| RubricScore {
            rubric_id,
            score: if acc.count == 0 {
                0.0
            } else {
                (acc.sum_score / f64::from(acc.count)) as f32
            },
            weight: acc.weight,
            rationale: acc.rationale,
            source: acc.source,
            critical: acc.critical,
            judge_score: (acc.judge_count > 0)
                .then(|| (acc.judge_sum / f64::from(acc.judge_count)) as f32),
            auto_check_passed: acc.auto_check_passed,
        })
        .collect();

    let judge_rationale = collected
        .iter()
        .find_map(|scores| scores.judge_rationale.clone());

    let judge = crate::core::UsageV1::collect_usage(results).judge;
    let judge_tokens_in = judge.input.total;
    let judge_tokens_out = judge.output.total;

    Some(EvalScores {
        evaluator,
        rubric_scores,
        effectiveness_score,
        passed: effectiveness_score >= effectiveness_threshold,
        judge_rationale,
        judge_tokens_in,
        judge_tokens_out,
    })
}

fn consistency_score(results: &[CaseResult]) -> f32 {
    if results.len() <= 1 {
        return 1.0;
    }
    let mut counts: HashMap<String, u32> = HashMap::new();
    for result in results {
        let signature = format!(
            "{:?}|{}",
            result.status,
            result.trace.final_output.clone().unwrap_or_default()
        );
        *counts.entry(signature).or_insert(0) += 1;
    }
    let max = counts.values().copied().max().unwrap_or(0) as f32;
    max / results.len() as f32
}

pub(super) fn build_summary(results: &[CaseResult]) -> RunSummary {
    let total = results.len() as u32;
    let mut passed = 0;
    let mut failed = 0;
    let mut skipped = 0;
    let mut flaky = 0;
    let mut errored = 0;
    let mut timed_out = 0;
    let mut needs_human_review = 0;
    let mut latency_sum = 0u64;
    let mut effectiveness_sum = 0.0;
    let mut effectiveness_count = 0u32;
    let mut provider_errors = ProviderErrorMetrics::default();

    for result in results {
        latency_sum += result.metrics.total_latency_ms;
        provider_errors.status_429 += result.metrics.provider_errors.status_429;
        provider_errors.status_500 += result.metrics.provider_errors.status_500;
        provider_errors.status_503 += result.metrics.provider_errors.status_503;
        provider_errors.status_504 += result.metrics.provider_errors.status_504;
        if let Some(scores) = result.eval_scores.as_ref() {
            effectiveness_sum += f64::from(scores.effectiveness_score);
            effectiveness_count += 1;
        }
        match result.status {
            CaseStatus::Passed => passed += 1,
            CaseStatus::Failed => failed += 1,
            CaseStatus::Skipped => skipped += 1,
            CaseStatus::Flaky => flaky += 1,
            CaseStatus::TimedOut => timed_out += 1,
            CaseStatus::Error => errored += 1,
            CaseStatus::NeedsHumanReview => needs_human_review += 1,
        }
    }

    let effective_total = total.saturating_sub(flaky).saturating_sub(skipped);
    let pass_rate = if effective_total == 0 {
        0.0
    } else {
        passed as f32 / effective_total as f32
    };
    // Latency describes executed cases only; not-tested placeholders have none.
    let executed = total.saturating_sub(skipped);
    let mean_latency_ms = if executed == 0 {
        0.0
    } else {
        latency_sum as f64 / executed as f64
    };
    let mean_effectiveness_score = if effectiveness_count == 0 {
        None
    } else {
        Some((effectiveness_sum / f64::from(effectiveness_count)) as f32)
    };
    // A held case is not a pass: the run passes only when every executed case passed.
    let overall_status =
        if failed == 0 && timed_out == 0 && errored == 0 && flaky == 0 && needs_human_review == 0 {
            OverallStatus::Pass
        } else {
            OverallStatus::Fail
        };

    let usage = crate::core::UsageV1::collect_usage(results);
    let tokens_in = usage.generator.input.total;
    let tokens_out = usage.generator.output.total;
    let mean_tokens_per_judged_case = usage
        .generator
        .combined()
        .and_then(|n| n.checked_div(u64::from(executed)));

    let mut latencies: Vec<f64> = results
        .iter()
        .filter(|r| r.status != CaseStatus::Skipped)
        .map(|r| r.metrics.total_latency_ms as f64)
        .collect();
    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let latency_p50_ms = percentile(&latencies, 50.0);
    let latency_p95_ms = percentile(&latencies, 95.0);
    let latency_p99_ms = percentile(&latencies, 99.0);

    let judge_tokens_in = usage.judge.input.total;
    let judge_tokens_out = usage.judge.output.total;

    RunSummary {
        usage_v1: Some(usage),
        reliability: None,
        outcomes: crate::core::OutcomeSummary::from_cases(results),
        total,
        passed,
        failed,
        skipped,
        flaky,
        errored,
        timed_out,
        needs_human_review,
        pass_rate,
        mean_latency_ms,
        mean_effectiveness_score,
        provider_errors,
        overall_status,
        tokens_in,
        tokens_out,
        mean_tokens_per_judged_case,
        latency_p50_ms,
        latency_p95_ms,
        latency_p99_ms,
        judge_tokens_in,
        judge_tokens_out,
        gen_cost_usd: None,
        judge_cost_usd: None,
        total_cost_usd: None,
        generator_model: None,
        judge_model: None,
        command_line: None,
        integration: None,
    }
}

fn percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.len() < 2 {
        return None;
    }
    let idx = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    Some(sorted[idx.min(sorted.len() - 1)])
}

/// Combine the score provenance of one rubric item across repetitions. When methods differ,
/// an LLM judge anywhere makes the averaged score judge-derived (assurance spec INV-4).
fn merge_score_source(
    current: Option<crate::core::ScoreSource>,
    next: Option<crate::core::ScoreSource>,
) -> Option<crate::core::ScoreSource> {
    use crate::core::ScoreSource;
    match (current, next) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) if a == b => Some(a),
        (Some(ScoreSource::LlmJudge), _) | (_, Some(ScoreSource::LlmJudge)) => {
            Some(ScoreSource::LlmJudge)
        }
        (Some(ScoreSource::NeedsHumanReview), other)
        | (other, Some(ScoreSource::NeedsHumanReview)) => other,
        (Some(a), Some(_)) => Some(a),
    }
}

#[cfg(test)]
mod aggregate_status_tests {
    use super::*;

    fn with_status(status: CaseStatus) -> CaseResult {
        let mut r = not_tested_result(CaseId("s/c".to_string()), Vec::new(), false, None, "x");
        r.status = status;
        r
    }

    fn measured(input: Option<u64>, output: Option<u64>) -> CaseResult {
        let mut r = with_status(CaseStatus::Passed);
        r.metrics.tokens_in = input;
        r.metrics.tokens_out = output;
        r.metrics.judge_attempted = true;
        r.metrics.judge_tokens_in = output;
        r.metrics.judge_tokens_out = input;
        r
    }

    #[test]
    fn repeated_usage_keeps_original_sums_and_independent_coverage() {
        let mut row = measured(None, None);
        row.metrics = aggregate_metrics(&[measured(Some(3), None), measured(Some(4), None)], 2);
        assert_eq!(
            (row.metrics.tokens_in, row.metrics.tokens_out),
            (Some(3), None)
        );
        let s = build_summary(&[row]);
        let bytes = serde_json::to_vec(&s).unwrap();
        let s: RunSummary = serde_json::from_slice(&bytes).unwrap();
        assert_eq!((s.tokens_in, s.tokens_out), (Some(7), None));
        assert_eq!((s.judge_tokens_in, s.judge_tokens_out), (None, Some(7)));
        assert_eq!(s.mean_tokens_per_judged_case, None);
        let u = s.usage_v1.unwrap();
        assert_eq!(
            (u.generator.input.observed, u.generator.output.observed),
            (2, 0)
        );
        assert_eq!(u.combined(), None);
        assert_eq!(u.complete_cost(Some(0.2), None), None);
        assert_eq!(u.complete_cost(None, Some(0.2)), None);
    }

    #[test]
    fn partial_usage_never_becomes_a_zero_or_a_partial_sum() {
        for (i, o) in [
            (None, None),
            (None, Some(7)),
            (Some(7), None),
            (Some(0), Some(0)),
        ] {
            let s = build_summary(&[measured(i, o)]);
            assert_eq!((s.tokens_in, s.tokens_out), (i, o));
            assert_eq!((s.judge_tokens_in, s.judge_tokens_out), (o, i));
            assert_eq!(s.mean_tokens_per_judged_case, i.zip(o).map(|(a, b)| a + b));
        }
        let s = build_summary(&[measured(Some(0), Some(3)), measured(None, Some(4))]);
        assert_eq!((s.tokens_in, s.tokens_out), (None, Some(7)));
        assert_eq!(s.usage_v1.unwrap().generator.input.observed, 1);
        let s = build_summary(&[
            measured(Some(u64::MAX), Some(1)),
            measured(Some(1), Some(2)),
        ]);
        assert_eq!((s.tokens_in, s.tokens_out), (None, Some(3)));
    }

    #[test]
    fn complete_prices_require_all_applicable_roles() {
        let mut r = measured(Some(3), Some(0));
        let usage = build_summary(&[r.clone()]).usage_v1.unwrap();
        assert_eq!(usage.complete_cost(Some(1.0), Some(2.0)), Some(3.0));
        assert_eq!(usage.complete_cost(Some(1.0), None), None);
        r.metrics.judge_tokens_in = None;
        let usage = build_summary(&[r.clone()]).usage_v1.unwrap();
        assert_eq!(usage.complete_cost(Some(1.0), Some(2.0)), None);
        r.metrics.judge_tokens_out = None;
        r.metrics.judge_attempted = false;
        let usage = build_summary(&[r]).usage_v1.unwrap();
        assert_eq!(usage.complete_cost(Some(1.0), None), Some(1.0));
    }

    #[test]
    fn legacy_summary_withholds_ambiguous_usage_and_costs_without_rewriting() {
        let mut v = serde_json::to_value(build_summary(&[measured(Some(3), Some(0))])).unwrap();
        v["gen_cost_usd"] = 0.1.into();
        v["judge_cost_usd"] = 0.2.into();
        v["total_cost_usd"] = 0.3.into();
        v["usage_v1"]["generator"]["output"]["observed"] = 0.into();
        assert!(serde_json::from_value::<RunSummary>(v.clone()).is_err());
        v.as_object_mut().unwrap().remove("usage_v1");
        let bytes = serde_json::to_vec(&v).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &bytes).unwrap();
        let s: RunSummary = serde_json::from_reader(file.reopen().unwrap()).unwrap();
        assert_eq!(
            (
                s.tokens_in,
                s.tokens_out,
                s.judge_tokens_in,
                s.judge_tokens_out
            ),
            (None, None, None, None)
        );
        assert_eq!(
            (
                s.gen_cost_usd,
                s.judge_cost_usd,
                s.total_cost_usd,
                s.mean_tokens_per_judged_case
            ),
            (None, None, None, None)
        );
        assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
    }

    #[test]
    fn passed_and_held_runs_hold_the_case_instead_of_making_it_flaky() {
        let runs = [
            with_status(CaseStatus::Passed),
            with_status(CaseStatus::NeedsHumanReview),
        ];
        assert_eq!(aggregate_status(&runs), CaseStatus::NeedsHumanReview);
    }

    #[test]
    fn a_failed_run_beside_a_held_run_is_flaky() {
        let runs = [
            with_status(CaseStatus::Failed),
            with_status(CaseStatus::NeedsHumanReview),
        ];
        assert_eq!(aggregate_status(&runs), CaseStatus::Flaky);
    }
}

#[cfg(test)]
mod score_source_tests {
    use super::merge_score_source;
    use crate::core::ScoreSource::*;

    #[test]
    fn judge_anywhere_dominates_mixed_sources() {
        assert_eq!(
            merge_score_source(Some(Deterministic), Some(LlmJudge)),
            Some(LlmJudge)
        );
        assert_eq!(
            merge_score_source(Some(LlmJudge), Some(Deterministic)),
            Some(LlmJudge)
        );
    }

    #[test]
    fn needs_human_review_yields_to_an_evaluated_source() {
        assert_eq!(
            merge_score_source(Some(NeedsHumanReview), Some(Deterministic)),
            Some(Deterministic)
        );
        assert_eq!(merge_score_source(None, Some(Golden)), Some(Golden));
        assert_eq!(
            merge_score_source(Some(Process), Some(Process)),
            Some(Process)
        );
    }
}
