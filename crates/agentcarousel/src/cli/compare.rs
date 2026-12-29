use crate::core::{CaseResult, CaseStatus};
use crate::reporters::{fetch_run, find_previous_run, find_tagged_run, list_runs, tag_run};
use clap::{Parser, Subcommand};
use console::style;
use serde::Serialize;

use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

const DEFAULT_THRESHOLD: f32 = 0.05;

/// Check whether a new run is better or worse than a saved baseline.
///
/// agc compare looks at pass rate, effectiveness scores, and per-case status changes between two runs and reports any regressions. Use it as a CI gate to catch quality drops before they reach production.
///
/// Use `agc compare tag` to save a run as a named baseline, then compare future runs against it.
#[derive(Debug, Parser)]
#[command(
    after_help = "Exit Codes\n  0  no regression detected (or improvement)\n  1  regression exceeds threshold\n  2  invalid comparison\n  4  runtime error (disk, database)\n  5  run not found in history"
)]
pub struct CompareArgs {
    #[command(subcommand)]
    command: Option<CompareCommand>,

    /// The current run id to compare (omit to use latest run).
    #[arg(value_name = "RUN_ID")]
    run_id: Option<String>,

    /// Use the latest run in history as the current run.
    #[arg(short = 'l', long, conflicts_with = "run_id")]
    latest: bool,

    /// Baseline run id or named tag to compare against.
    #[arg(long)]
    baseline: Option<String>,

    /// Maximum allowed drop in pass rate or effectiveness, overall or for
    /// a matched case. A value of 0.05 allows five percentage points.
    #[arg(long, default_value_t = DEFAULT_THRESHOLD)]
    threshold: f32,

    /// With at least five matched scores, the overall effectiveness drop
    /// also requires a Mann-Whitney U p-value below this level.
    /// Pass rates and individual cases are checked independently.
    #[arg(long, default_value_t = 0.05_f32)]
    significance: f32,
}

#[derive(Debug, Subcommand)]
enum CompareCommand {
    /// Tag a run as a named baseline for future comparisons.
    Tag {
        /// Run id to tag.
        run_id: String,
        /// Name to store (e.g. `prod-baseline`).
        #[arg(long)]
        name: String,
    },
}

#[derive(Debug, Serialize)]
pub struct CompareResult {
    pub baseline_run_id: String,
    pub current_run_id: String,
    pub skill_or_agent: Option<String>,
    pub regression: bool,
    pub overall_effectiveness_delta: Option<f32>,
    pub pass_rate_delta: f32,
    pub threshold: f32,
    pub significance: f32,
    /// Per-case effectiveness scores from the baseline run (matched cases only).
    pub samples_baseline: Vec<f64>,
    /// Per-case effectiveness scores from the current run (matched cases only).
    pub samples_current: Vec<f64>,
    /// Mann-Whitney U p-value. `None` when fewer than 5 matched scored cases.
    pub p_value: Option<f64>,
    /// Whether the effectiveness delta is statistically significant at `significance` level.
    pub significant: Option<bool>,
    pub comparability_warnings: Vec<String>,
    pub cases: Vec<CaseCompare>,
}

#[derive(Debug, Serialize)]
pub struct CaseCompare {
    pub case_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behavior_change: Option<String>,
    pub baseline_effectiveness: Option<f32>,
    pub current_effectiveness: Option<f32>,
    pub delta: Option<f32>,
    pub pass_rate_delta: Option<f32>,
    pub regression: bool,
}

pub fn run_compare(args: CompareArgs, globals: &GlobalOptions) -> i32 {
    if let Some(CompareCommand::Tag { run_id, name }) = args.command {
        return run_tag(&run_id, &name, globals);
    }
    run_compare_runs(args, globals)
}

fn run_tag(run_id: &str, name: &str, globals: &GlobalOptions) -> i32 {
    {
        // Local SQLite tag
        match tag_run(name, run_id)
            .map_err(|err| err.to_string())
            .and_then(|_| {
                if name == "stable" {
                    super::workflow::pin_stable(run_id)?;
                }
                Ok(())
            }) {
            Ok(()) => {
                if globals.json {
                    JsonOutput::ok(
                        "compare tag",
                        serde_json::json!({ "name": name, "run_id": run_id }),
                    )
                    .print();
                } else {
                    println!("tagged run {run_id} as '{name}'");
                }
                ExitCode::Ok.as_i32()
            }
            Err(err) => {
                if globals.json {
                    JsonOutput::err(
                        "compare tag",
                        JsonError::new("runtime_error", err.to_string()),
                    )
                    .print();
                } else {
                    eprintln!("error: {err}");
                }
                ExitCode::RuntimeError.as_i32()
            }
        }
    }
}

fn run_compare_runs(args: CompareArgs, globals: &GlobalOptions) -> i32 {
    let current = match resolve_current_run(args.run_id.as_deref(), args.latest, globals) {
        Ok(r) => r,
        Err(code) => return code,
    };

    let baseline = match resolve_baseline(&args.baseline, &current, globals) {
        Ok(r) => r,
        Err(code) => return code,
    };

    let result = match build_compare_result(&baseline, &current, args.threshold, args.significance)
    {
        Ok(result) => result,
        Err(message) => {
            emit_error(
                globals,
                "compare",
                "validation_failed",
                &message,
                vec![],
                String::new(),
            );
            return ExitCode::ValidationFailed.as_i32();
        }
    };
    let regression = result.regression;

    if globals.json {
        JsonOutput::ok("compare", &result).print();
    } else {
        print_compare_terminal(&result);
    }

    if regression {
        ExitCode::Failed.as_i32()
    } else {
        ExitCode::Ok.as_i32()
    }
}

fn resolve_current_run(
    run_id: Option<&str>,
    latest: bool,
    globals: &GlobalOptions,
) -> Result<crate::core::Run, i32> {
    if let Some(id) = run_id {
        fetch_run(id).map_err(|err| {
            emit_error(
                globals,
                "compare",
                "run_not_found",
                &format!("Run '{id}' not found in history database."),
                vec!["Run 'agc report list' to see available run IDs.".to_string()],
                err.to_string(),
            );
            ExitCode::NotFound.as_i32()
        })
    } else if latest {
        let listings = list_runs(1).map_err(|err| {
            emit_error(
                globals,
                "compare",
                "runtime_error",
                &err.to_string(),
                vec![],
                err.to_string(),
            );
            ExitCode::RuntimeError.as_i32()
        })?;
        let id = listings.into_iter().next().ok_or_else(|| {
            emit_error(
                globals,
                "compare",
                "no_runs",
                "No runs in history database.",
                vec!["Run 'agc eval' first.".to_string()],
                String::new(),
            );
            ExitCode::NotFound.as_i32()
        })?;
        fetch_run(&id.id).map_err(|err| {
            emit_error(
                globals,
                "compare",
                "runtime_error",
                &err.to_string(),
                vec![],
                err.to_string(),
            );
            ExitCode::RuntimeError.as_i32()
        })
    } else {
        emit_error(
            globals,
            "compare",
            "invalid_args",
            "Specify a RUN_ID or pass -l/--latest.",
            vec!["Example: agc compare -l --baseline <run-id>".to_string()],
            String::new(),
        );
        Err(ExitCode::ValidationFailed.as_i32())
    }
}

fn resolve_baseline(
    baseline_arg: &Option<String>,
    current: &crate::core::Run,
    globals: &GlobalOptions,
) -> Result<crate::core::Run, i32> {
    // Resolution order: explicit --baseline, named tag, auto (previous run for same skill)
    let baseline_id: Option<String> = if let Some(ref spec) = baseline_arg {
        if fetch_run(spec).is_ok() {
            Some(spec.clone())
        } else {
            find_tagged_run(spec).ok().flatten().or(Some(spec.clone()))
        }
    } else {
        None
    };

    if let Some(id) = baseline_id {
        return fetch_run(&id).map_err(|err| {
            emit_error(
                globals,
                "compare",
                "run_not_found",
                &format!("Baseline run '{id}' not found in history database."),
                vec!["Run 'agc report list' to see available run IDs.".to_string()],
                err.to_string(),
            );
            ExitCode::NotFound.as_i32()
        });
    }

    // Auto-baseline: most recent prior run for same skill
    let skill = match current.skill_or_agent.as_deref() {
        Some(s) => s,
        None => {
            emit_error(
                globals,
                "compare",
                "no_baseline",
                "Cannot auto-select baseline: current run has no skill_or_agent. Pass --baseline <run-id>.",
                vec![],
                String::new(),
            );
            return Err(ExitCode::NotFound.as_i32());
        }
    };

    match find_previous_run(skill, &current.id.0) {
        Ok(Some(run)) => Ok(run),
        Ok(None) => {
            emit_error(
                globals,
                "compare",
                "no_baseline",
                &format!("No previous run found for skill '{skill}'. Pass --baseline <run-id>."),
                vec!["Run 'agc report list' to see available runs.".to_string()],
                String::new(),
            );
            Err(ExitCode::NotFound.as_i32())
        }
        Err(err) => {
            emit_error(
                globals,
                "compare",
                "runtime_error",
                &err.to_string(),
                vec![],
                err.to_string(),
            );
            Err(ExitCode::RuntimeError.as_i32())
        }
    }
}

pub(super) fn build_compare_result(
    baseline: &crate::core::Run,
    current: &crate::core::Run,
    threshold: f32,
    significance: f32,
) -> Result<CompareResult, String> {
    use std::collections::{HashMap, HashSet};

    // Saved runs may predate uniqueness checks. Never pair rows by input order.
    for run in [baseline, current] {
        let mut ids = HashSet::new();
        for case in &run.cases {
            if !ids.insert(&case.case_id.0) {
                return Err(format!(
                    "Duplicate case ID '{}' in run '{}'. Each case ID must be unique.",
                    case.case_id.0, run.id.0
                ));
            }
        }
    }

    let baseline_cases: HashMap<&str, &CaseResult> = baseline
        .cases
        .iter()
        .map(|c| (c.case_id.0.as_str(), c))
        .collect();

    let mut cases = Vec::new();
    let mut samples_baseline: Vec<f64> = Vec::new();
    let mut samples_current: Vec<f64> = Vec::new();
    // The runner omits flaky and skipped cases from both summary denominators.
    let contributes =
        |case: &CaseResult| !matches!(case.status, CaseStatus::Skipped | CaseStatus::Flaky);
    let mut same_coverage = baseline.cases.len() == current.cases.len();

    for case in &current.cases {
        let before = baseline_cases.get(case.case_id.0.as_str()).copied();
        same_coverage &= before.is_some_and(|b| contributes(b) == contributes(case));
        let baseline_eff = before
            .and_then(|b| b.eval_scores.as_ref())
            .map(|s| s.effectiveness_score);
        let current_eff = case.eval_scores.as_ref().map(|s| s.effectiveness_score);
        let delta = match (baseline_eff, current_eff) {
            (Some(b), Some(c)) => Some(c - b),
            _ => None,
        };
        let (pass_rate_delta, behavior_change) = before
            .map(|b| compare_attempts(b, case))
            .unwrap_or_default();
        let regression = delta.is_some_and(|d| d < -threshold)
            || pass_rate_delta.is_some_and(|d| d < -threshold);
        if let (Some(b), Some(c)) = (baseline_eff, current_eff) {
            samples_baseline.push(b as f64);
            samples_current.push(c as f64);
        }
        cases.push(CaseCompare {
            behavior_change,
            case_id: case.case_id.0.clone(),
            baseline_effectiveness: baseline_eff,
            current_effectiveness: current_eff,
            delta,
            pass_rate_delta,
            regression,
        });
    }

    let pass_rate_delta = current.summary.pass_rate - baseline.summary.pass_rate;

    let baseline_eff = baseline.summary.mean_effectiveness_score;
    let current_eff = current.summary.mean_effectiveness_score;
    let overall_effectiveness_delta = match (baseline_eff, current_eff) {
        (Some(b), Some(c)) => Some(c - b),
        _ => None,
    };

    let p_value = stats::mann_whitney_u_pvalue(&samples_baseline, &samples_current);
    let significant = p_value.map(|p| p < significance as f64);

    let effectiveness_regression =
        overall_effectiveness_delta.is_some_and(|d| d < -threshold) && significant != Some(false);
    // Filtering a passing case out of a run can lower the summary pass rate
    // without any observed change in the cases that actually ran.
    let mut comparability_warnings = comparability(baseline, current);
    if !same_coverage {
        comparability_warnings
            .push("Different cases contribute to the overall pass rates. These rates are for reference only.".into());
    }
    let regression = effectiveness_regression
        || (same_coverage && pass_rate_delta < -threshold)
        || cases.iter().any(|c| c.regression);

    Ok(CompareResult {
        comparability_warnings,
        baseline_run_id: baseline.id.0.clone(),
        current_run_id: current.id.0.clone(),
        skill_or_agent: current.skill_or_agent.clone(),
        regression,
        overall_effectiveness_delta,
        pass_rate_delta,
        threshold,
        significance,
        samples_baseline,
        samples_current,
        p_value,
        significant,
        cases,
    })
}

fn pass_counts(case: &CaseResult) -> Option<(usize, usize)> {
    use CaseStatus::*;
    if case.status == Skipped {
        return None;
    }
    let metrics = &case.metrics;
    if let Some(r) = metrics
        .rotations_v1
        .as_ref()
        .filter(|r| !r.attempts.is_empty())
    {
        return Some((r.count(Passed), r.attempts.len()));
    }
    match (metrics.runs_succeeded, metrics.runs_attempted) {
        // Plain tests can store just one verdict. Flaky alone gives no fraction.
        (0, 0) if case.status != Flaky => Some((usize::from(case.status == Passed), 1)),
        (passed, total) if total > 0 && passed <= total => Some((passed as usize, total as usize)),
        _ => None,
    }
}

fn compare_attempts(before: &CaseResult, after: &CaseResult) -> (Option<f32>, Option<String>) {
    use CaseStatus::*;
    let Some(((pa, na), (pb, nb))) = pass_counts(before).zip(pass_counts(after)) else {
        return (None, None);
    };
    let delta = (pb as f64 / nb as f64 - pa as f64 / na as f64) as f32;
    let details = before
        .metrics
        .rotations_v1
        .as_ref()
        .zip(after.metrics.rotations_v1.as_ref())
        .filter(|(a, b)| !a.attempts.is_empty() && !b.attempts.is_empty());
    let label = if details.is_some_and(|(a, b)| !a.variable() && b.variable()) {
        "newly inconsistent"
    } else if details.is_some_and(|(a, b)| a.count(Failed) == 0 && b.count(Failed) > 0) {
        "newly failing"
    } else if details.is_some_and(|(a, b)| {
        a.count(Error) != b.count(Error) || a.count(TimedOut) != b.count(TimedOut)
    }) {
        "execution errors or timeouts changed"
    } else if delta > 0.0 {
        "improved pass rate"
    } else if delta < 0.0 {
        "lower pass rate"
    } else if na != nb || before.status != after.status {
        "outcome or attempt count changed"
    } else {
        return (Some(delta), None);
    };
    (
        Some(delta),
        Some(format!("{label} ({pa}/{na} → {pb}/{nb} passed)")),
    )
}

fn comparability(a: &crate::core::Run, b: &crate::core::Run) -> Vec<String> {
    let mut warnings = Vec::new();
    let left = a.subject.as_ref();
    let right = b.subject.as_ref();
    if left.map(|s| &s.fixture_files) != right.map(|s| &s.fixture_files) {
        warnings.push("Fixture fingerprints differ. Repeat with the same fixtures.".into());
    }
    if left.map(|s| (&s.agent, &s.system_prompt)) != right.map(|s| (&s.agent, &s.system_prompt)) {
        warnings.push("Agent identity or prompt changed.".into());
    }
    if a.summary.generator_model != b.summary.generator_model
        || a.summary.judge_model != b.summary.judge_model
        || left.map(|s| &s.judge) != right.map(|s| &s.judge)
    {
        warnings.push("Reported model or judge settings changed.".into());
    }
    let x = a.summary.integration.as_ref();
    let y = b.summary.integration.as_ref();
    if x.map(|i| &i.application_sha256) != y.map(|i| &i.application_sha256) {
        warnings.push("Application fingerprint changed.".into());
    }
    if x.map(|i| &i.integration_sha256) != y.map(|i| &i.integration_sha256)
        || left.map(|s| (&s.agent_adapter, &s.generation_mode))
            != right.map(|s| (&s.agent_adapter, &s.generation_mode))
    {
        warnings.push("Execution settings changed. Check tool observation capabilities.".into());
    }
    warnings
}

fn print_compare_terminal(result: &CompareResult) {
    let skill = result.skill_or_agent.as_deref().unwrap_or("unknown");
    println!(
        "\n  Comparing run {} → {}  ({})\n",
        &result.baseline_run_id[..result.baseline_run_id.len().min(8)],
        &result.current_run_id[..result.current_run_id.len().min(8)],
        skill,
    );

    for warning in &result.comparability_warnings {
        println!("  Comparison warning: {warning}");
    }
    for case in &result.cases {
        if let Some(change) = &case.behavior_change {
            println!("  {} · {change}", case.case_id);
        }
    }
    if let Some(delta) = result.overall_effectiveness_delta {
        let arrow = if delta < 0.0 { "▼" } else { "▲" };
        let sig_note = match result.p_value {
            Some(p) if result.significant == Some(true) => {
                format!("  p={p:.3} ★ significant")
            }
            Some(p) => format!("  p={p:.3} (not significant)"),
            None => "  (N<5, no significance test)".to_string(),
        };
        println!("  Overall effectiveness   {delta:+.2}   {arrow}{sig_note}");
    }

    let arrow = if result.pass_rate_delta < 0.0 {
        "▼"
    } else {
        "▲"
    };
    println!(
        "  Pass rate               {:+.1} pp   {}",
        result.pass_rate_delta * 100.0,
        arrow,
    );

    let regressions: Vec<&CaseCompare> = result.cases.iter().filter(|c| c.regression).collect();
    if !regressions.is_empty() {
        println!("\n  Regressions:");
        println!("  ┌───────────────────────────────┬────────┬────────┬─────────┬─────────────┐");
        println!("  │ Case                          │ Before │ After  │ Δ score │ Δ pass rate │");
        println!("  ├───────────────────────────────┼────────┼────────┼─────────┼─────────────┤");
        for c in &regressions {
            let before = c
                .baseline_effectiveness
                .map_or("  —   ".to_string(), |v| format!(" {v:.2} "));
            let after = c
                .current_effectiveness
                .map_or("  —   ".to_string(), |v| format!(" {v:.2} "));
            let delta = c.delta.map_or("  —  ".to_string(), |v| format!("{v:+.2}"));
            let rate = c
                .pass_rate_delta
                .map_or_else(|| "—".into(), |v| format!("{:+.1} pp", v * 100.0));
            let short_id: String = c.case_id.chars().take(29).collect();
            println!("  │ {short_id:<29} │{before:^8}│{after:^8}│{delta:^9}│{rate:^13}│");
        }
        println!("  └───────────────────────────────┴────────┴────────┴─────────┴─────────────┘");
    }

    println!();
    if result.regression {
        println!(
            "  {}",
            style(format!(
                "Exit 1 — regression exceeds threshold ({:.2})",
                result.threshold
            ))
            .red()
        );
    } else {
        println!("  {}", style("No regression detected").green());
    }
    println!();
}

mod stats {
    /// Mann-Whitney U test (two-tailed). Returns `None` when either sample has
    /// fewer than 5 observations — not enough data for a meaningful result.
    pub(super) fn mann_whitney_u_pvalue(a: &[f64], b: &[f64]) -> Option<f64> {
        if a.len() < 5 || b.len() < 5 {
            return None;
        }
        let n_a = a.len() as f64;
        let n_b = b.len() as f64;
        let mut u = 0.0_f64;
        for &ai in a {
            for &bj in b {
                if ai > bj {
                    u += 1.0;
                } else if (ai - bj).abs() < f64::EPSILON {
                    u += 0.5;
                }
            }
        }
        let mean_u = n_a * n_b / 2.0;
        let var_u = n_a * n_b * (n_a + n_b + 1.0) / 12.0;
        if var_u <= 0.0 {
            return None;
        }
        let z = (u - mean_u) / var_u.sqrt();
        Some(2.0 * normal_sf(z.abs()))
    }

    fn normal_sf(z: f64) -> f64 {
        0.5 * erfc(z / std::f64::consts::SQRT_2)
    }

    /// Complementary error function — Abramowitz & Stegun 7.1.26, max error < 1.5e-7.
    fn erfc(x: f64) -> f64 {
        if x < 0.0 {
            return 2.0 - erfc(-x);
        }
        let t = 1.0 / (1.0 + 0.3275911 * x);
        let poly = t
            * (0.254_829_592
                + t * (-0.284_496_736
                    + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
        poly * (-x * x).exp()
    }

    #[cfg(test)]
    mod tests {
        use super::mann_whitney_u_pvalue;

        #[test]
        fn identical_samples_give_high_pvalue() {
            let a = vec![0.8, 0.9, 0.7, 0.85, 0.8];
            let p = mann_whitney_u_pvalue(&a, &a).unwrap();
            assert!(
                p > 0.5,
                "identical distributions should not be significant: p={p}"
            );
        }

        #[test]
        fn clearly_different_samples_give_low_pvalue() {
            let a = vec![0.1, 0.15, 0.12, 0.11, 0.13];
            let b = vec![0.9, 0.92, 0.88, 0.91, 0.95];
            let p = mann_whitney_u_pvalue(&a, &b).unwrap();
            assert!(
                p < 0.05,
                "clearly different distributions should be significant: p={p}"
            );
        }

        #[test]
        fn returns_none_when_too_few_samples() {
            let a = vec![0.8, 0.9, 0.7, 0.85];
            let b = vec![0.8, 0.9, 0.7, 0.85, 0.8];
            assert!(mann_whitney_u_pvalue(&a, &b).is_none());
        }
    }
}

fn emit_error(
    globals: &GlobalOptions,
    command: &'static str,
    code: &'static str,
    message: &str,
    suggestions: Vec<String>,
    _detail: String,
) {
    if globals.json {
        JsonOutput::err(
            command,
            JsonError::new(code, message).with_suggestions(suggestions),
        )
        .print();
    } else {
        eprintln!("error: {message}");
        for s in &suggestions {
            eprintln!("  hint: {s}");
        }
    }
}
