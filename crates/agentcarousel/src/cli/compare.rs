mod scope;
use crate::core::{CaseResult, CaseStatus};
use crate::reporters::{
    fetch_baseline, fetch_run, find_previous_run, list_runs, tag_with_pin, HistoryError,
};
use clap::{Parser, Subcommand};
use console::style;
use serde::Serialize;

use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

/// Check whether a new run is better or worse than a saved baseline.
///
/// Compare the stable baseline with the latest eligible full run, or select two run IDs.
///
/// Choose a reviewed baseline with `agc compare tag RUN_ID --name stable`.
#[derive(Debug, Parser)]
#[command(
    after_help = "Exit Codes\n  0  no regression detected (or improvement)\n  1  regression exceeds threshold\n  2  invalid comparison or no comparable cases\n  3  invalid configuration\n  4  runtime error (disk, database)\n  5  run or tag not found in history"
)]
pub struct CompareArgs {
    #[command(subcommand)]
    command: Option<CompareCommand>,

    /// The current run id to compare (omit to use latest run).
    #[arg(value_name = "RUN_ID")]
    run_id: Option<String>,

    /// Use the latest run in history (the default when RUN_ID is omitted).
    #[arg(short = 'l', long, conflicts_with = "run_id")]
    latest: bool,

    /// Exact run ID, tag or unique ID prefix. Conflicting names and prefixes
    /// that select the current run are rejected. Use a full ID for a self-check.
    #[arg(long)]
    baseline: Option<String>,

    /// Require this exact tag, even if a run has the same name.
    #[arg(long, conflicts_with = "baseline")]
    baseline_tag: Option<String>,

    /// Maximum allowed drop in pass rate or effectiveness, overall or for
    /// a matched case. A value of 0.05 allows five percentage points.
    /// Defaults to report.regression_threshold in the project, or 0.05.
    #[arg(long, value_parser = probability)]
    threshold: Option<f64>,

    /// Significance level for the overall Mann-Whitney U test (5+ scored pairs).
    /// A case regression always fails, even if the overall change is insignificant.
    #[arg(long, default_value_t = 0.05, value_parser = probability)]
    significance: f64,
}

fn probability(input: &str) -> Result<f64, &'static str> {
    input
        .parse::<f64>()
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or("expected a finite number from 0 to 1")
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
    /// Checked plans, or null for aggregate-only history. Raw deltas alone
    /// cannot establish a full comparison. See docs/reference.md#compare-runs.
    scope: Option<scope::Scope>,
    pub baseline_run_id: String,
    pub current_run_id: String,
    pub skill_or_agent: Option<String>,
    pub comparable_cases: usize,
    pub regression: bool,
    /// Mean change across the same scored pairs used by the significance test.
    pub overall_effectiveness_delta: Option<f64>,
    /// Whole-run values are context only, since the scored cases can differ.
    pub baseline_mean_effectiveness: Option<f32>,
    pub current_mean_effectiveness: Option<f32>,
    pub pass_rate_delta: f64,
    pub threshold: f64,
    pub significance: f64,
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
    pub delta: Option<f64>,
    pub pass_rate_delta: Option<f64>,
    pub regression: bool,
}

pub fn run_compare(args: CompareArgs, globals: &GlobalOptions, project_threshold: f64) -> i32 {
    if let Some(CompareCommand::Tag { run_id, name }) = args.command {
        return run_tag(&run_id, &name, globals);
    }
    let threshold = args.threshold.unwrap_or(project_threshold);
    run_compare_runs(args, globals, threshold)
}

fn run_tag(run_id: &str, name: &str, globals: &GlobalOptions) -> i32 {
    let restored = match super::workflow::restored_run(run_id) {
        Ok(run) => run,
        Err(err) => return history_error(globals, "compare tag", HistoryError::Pin(err)),
    };
    let tagged = tag_with_pin(name, run_id, restored.as_ref(), |id| {
        if name == "stable" {
            return super::workflow::pin_stable(id);
        }
        Ok(None)
    });
    let id = match tagged {
        Ok(id) => id,
        Err(err) => return history_error(globals, "compare tag", err),
    };
    if globals.json {
        JsonOutput::ok(
            "compare tag",
            serde_json::json!({ "name": name, "run_id": id }),
        )
        .print();
    } else {
        println!(
            "tagged run {} as '{}'",
            super::view::safe(&id),
            super::view::safe(name)
        );
    }
    ExitCode::Ok.as_i32()
}

fn run_compare_runs(args: CompareArgs, globals: &GlobalOptions, threshold: f64) -> i32 {
    let mut pins = vec![];
    if args.baseline.is_none() && args.baseline_tag.is_none() {
        pins = match super::workflow::stable_runs() {
            Ok(v) => v,
            Err(e) => return history_error(globals, "compare", HistoryError::Pin(e)),
        };
        if pins.is_empty() {
            match fetch_baseline("stable", true, "") {
                Ok(run) => pins.push((None, run)),
                Err(HistoryError::NotFound(_)) => {}
                Err(err) => return history_error(globals, "compare", err),
            }
        }
    }
    let current = match resolve_current_run(args.run_id.as_deref(), globals) {
        Ok(r) => r,
        Err(code) => return code,
    };

    let (baseline, current) = if pins.is_empty() {
        let baseline = match resolve_baseline(&args, &current, globals) {
            Ok(r) => r,
            Err(code) => return code,
        };
        (baseline, current)
    } else {
        match pinned_pair(pins, current, args.run_id.is_some()) {
            Ok(Some(pair)) => pair,
            Ok(None) => {
                emit_error(globals,"compare","no_eligible_run","No eligible run after the stable baseline.",vec!["Repeat the full plan with agc carousel or choose two IDs from agc history.".into()]);
                return ExitCode::NotFound.as_i32();
            }
            Err(e) => return history_error(globals, "compare", e),
        }
    };

    let result = match build_compare_result(&baseline, &current, threshold, args.significance) {
        Ok(result) => result,
        Err(message) => {
            emit_error(globals, "compare", "validation_failed", &message, vec![]);
            return ExitCode::ValidationFailed.as_i32();
        }
    };
    if let Err(message) = result.require_comparable_cases() {
        if let Some(scope) = &result.scope {
            if globals.json {
                let mut out = JsonOutput::err(
                    "compare",
                    JsonError::new(
                        "no_comparable_cases",
                        "No compatible observations. Repeat the original plan.",
                    ),
                );
                out.data = serde_json::to_value(&result).ok();
                out.print();
            } else {
                scope.print(&result)
            }
            return ExitCode::ValidationFailed.as_i32();
        }
        emit_error(
            globals,
            "compare",
            "no_comparable_cases",
            &message,
            vec!["Choose runs with at least one common tested case.".into()],
        );
        return ExitCode::ValidationFailed.as_i32();
    }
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

fn history_error(globals: &GlobalOptions, command: &'static str, err: HistoryError) -> i32 {
    let (code, status) = match err {
        HistoryError::Ambiguous(_)
        | HistoryError::ConflictingTag(_)
        | HistoryError::SelfPrefix(_) => ("ambiguous_run", ExitCode::ValidationFailed),
        HistoryError::NotFound(_) => ("run_not_found", ExitCode::NotFound),
        _ => ("runtime_error", ExitCode::RuntimeError),
    };
    let suggestions = if matches!(err, HistoryError::NotFound(_)) {
        vec!["Check agc history and select an existing run ID.".into()]
    } else {
        vec![]
    };
    emit_error(globals, command, code, &err.to_string(), suggestions);
    status.as_i32()
}

fn resolve_current_run(
    run_id: Option<&str>,
    globals: &GlobalOptions,
) -> Result<crate::core::Run, i32> {
    if let Some(id) = run_id {
        fetch_run(id).map_err(|err| history_error(globals, "compare", err))
    } else {
        let listings = list_runs(1).map_err(|err| history_error(globals, "compare", err))?;
        let id = listings.into_iter().next().ok_or_else(|| {
            emit_error(
                globals,
                "compare",
                "no_runs",
                "No runs in history database.",
                vec!["Run 'agc run' first.".to_string()],
            );
            ExitCode::NotFound.as_i32()
        })?;
        fetch_run(&id.id).map_err(|err| history_error(globals, "compare", err))
    }
}

fn resolve_baseline(
    args: &CompareArgs,
    current: &crate::core::Run,
    globals: &GlobalOptions,
) -> Result<crate::core::Run, i32> {
    if let Some(spec) = args.baseline.as_ref().or(args.baseline_tag.as_ref()) {
        return selected_baseline(spec, args.baseline_tag.is_some(), &current.id.0)
            .map_err(|err| history_error(globals, "compare", err));
    }

    if current.summary.reliability.is_some() {
        emit_error(
            globals,
            "compare",
            "no_baseline",
            "No approved baseline. Choose a run from agc history.",
            vec!["agc compare tag RUN_ID --name stable".into()],
        );
        return Err(ExitCode::NotFound.as_i32());
    }
    // Aggregate-only history. Auto-baseline: most recent prior run for same skill
    let skill = match current.skill_or_agent.as_deref() {
        Some(s) => s,
        None => {
            emit_error(
                globals,
                "compare",
                "no_baseline",
                "Cannot auto-select baseline: current run has no skill_or_agent. Pass --baseline <run-id>.",
                vec![],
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
            );
            Err(ExitCode::NotFound.as_i32())
        }
        Err(err) => Err(history_error(globals, "compare", err)),
    }
}

// History stores each f32 as its shortest round-tripping decimal. Keep the
// number of decimal places, since a difference can need more digits than
// either input (for example 1 - 0.000000001).
fn stored_decimal(value: f32) -> (f64, usize) {
    let text = value.to_string();
    let places = text.split_once('.').map_or(0, |(_, digits)| digits.len());
    (text.parse().expect("f32 decimal fits in f64"), places)
}

fn effectiveness(case: &CaseResult) -> Option<f32> {
    case.eval_scores
        .as_ref()
        .filter(|_| case.status != CaseStatus::Skipped)
        .map(|s| s.effectiveness_score)
}

impl CompareResult {
    pub(crate) fn require_comparable_cases(&self) -> Result<(), String> {
        if self.scope.as_ref().is_some_and(scope::Scope::incompatible) {
            return Err(
                "No comparable cases under these settings. Restore the original evaluation plan."
                    .into(),
            );
        }
        if self.comparable_cases == 0 {
            return Err(format!(
                "No comparable cases between '{}' and '{}'. No case has a known pass rate or score in both runs.",
                self.baseline_run_id, self.current_run_id
            ));
        }
        Ok(())
    }
}

pub(crate) fn build_compare_result(
    baseline: &crate::core::Run,
    current: &crate::core::Run,
    threshold: f64,
    significance: f64,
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

    for run in [baseline, current] {
        super::results::check_saved(run)?;
    }
    let scope = scope::Scope::assess(baseline, current);
    let mut cases = Vec::new();
    let mut samples_baseline: Vec<f64> = Vec::new();
    let mut samples_current: Vec<f64> = Vec::new();
    // The runner omits flaky and skipped cases from both summary denominators.
    let contributes =
        |case: &CaseResult| !matches!(case.status, CaseStatus::Skipped | CaseStatus::Flaky);
    let mut comparable_rates = baseline.cases.len() == current.cases.len();

    for case in &current.cases {
        // Preserve raw per-ID CI gates (including new errors and unequal
        // samples). Only scope.matched supports a behavioral comparison.
        let before = baseline_cases.get(case.case_id.0.as_str()).copied();
        let baseline_eff = before.and_then(effectiveness);
        let current_eff = effectiveness(case);
        let delta = baseline_eff.zip(current_eff).map(|(b, c)| {
            let (b, before_places) = stored_decimal(b);
            let (c, after_places) = stored_decimal(c);
            samples_baseline.push(b);
            samples_current.push(c);
            // A decimal subtraction needs at most the finer input's precision.
            // Remove binary subtraction noise without narrowing the result to f32.
            let places = before_places.max(after_places);
            format!("{:.places$}", c - b)
                .parse::<f64>()
                .expect("decimal score change")
        });
        let (pass_rate_delta, behavior_change) = before
            .map(|b| compare_attempts(b, case))
            .unwrap_or_default();
        comparable_rates &= before.is_some_and(|b| contributes(b) == contributes(case))
            && (!contributes(case) || pass_rate_delta.is_some());
        let critical_loss = before.is_some_and(|old| {
            (old.critical || old.severity == Some(crate::core::Severity::P0))
                && pass_rate_delta.is_some_and(|d| d < 0.)
        });
        let regression = critical_loss
            || delta.is_some_and(|d| d < -threshold)
            || pass_rate_delta.is_some_and(|d| d < -threshold);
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

    // Saved summaries can be stale. Rebuild both fractions from the same
    // statuses and denominator rules as the runner.
    let summary_counts = |run: &crate::core::Run| {
        let passed = run
            .cases
            .iter()
            .filter(|c| c.status == CaseStatus::Passed)
            .count();
        let total = run.cases.iter().filter(|c| contributes(c)).count();
        (passed, total.max(1))
    };
    let pass_rate_delta = fraction_delta(summary_counts(baseline), summary_counts(current));

    let matched = samples_baseline.len();
    // An incremental mean preserves an identical change across repetitions.
    // Summing three drops of 0.05 and dividing by three would exceed 0.05.
    let overall_effectiveness_delta = (matched > 0).then(|| {
        cases
            .iter()
            .filter_map(|c| c.delta)
            .enumerate()
            .fold(0.0, |mean, (i, delta)| {
                mean + (delta - mean) / (i + 1) as f64
            })
    });

    let p_value = stats::mann_whitney_u_pvalue(&samples_baseline, &samples_current);
    let significant = p_value.map(|p| p < significance);

    let effectiveness_regression =
        overall_effectiveness_delta.is_some_and(|d| d < -threshold) && significant != Some(false);
    // Filtering a passing case out of a run can lower the summary pass rate
    // without any observed change in the cases that actually ran.
    let mut comparability_warnings = comparability(baseline, current);
    if scope.as_ref().is_none_or(|s| !s.full) {
        comparability_warnings.push(
            "Comparison limited. Raw changes cannot establish full-suite improvement.".into(),
        );
    }
    if matched == 0
        && (baseline.summary.mean_effectiveness_score.is_some()
            || current.summary.mean_effectiveness_score.is_some())
    {
        comparability_warnings
            .push("No cases have scores in both runs. Effectiveness was not compared.".into());
    }
    if !comparable_rates {
        comparability_warnings
            .push("The overall pass rates lack matching observations. These rates are for reference only.".into());
    }
    let regression = effectiveness_regression
        || (comparable_rates && pass_rate_delta < -threshold)
        || cases.iter().any(|c| c.regression);

    let comparable_cases = cases
        .iter()
        .filter(|c| c.delta.is_some() || c.pass_rate_delta.is_some())
        .count();
    Ok(CompareResult {
        scope,
        comparable_cases,
        comparability_warnings,
        baseline_run_id: baseline.id.0.clone(),
        current_run_id: current.id.0.clone(),
        skill_or_agent: current.skill_or_agent.clone(),
        regression,
        overall_effectiveness_delta,
        baseline_mean_effectiveness: baseline.summary.mean_effectiveness_score,
        current_mean_effectiveness: current.summary.mean_effectiveness_score,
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

fn complete_attempts(case: &CaseResult) -> Option<&crate::core::Rotations> {
    let m = &case.metrics;
    m.rotations_v1.as_ref().filter(|r| {
        !r.attempts.is_empty()
            && (m.runs_attempted == 0 || r.attempts.len() == m.runs_attempted as usize)
    })
}

fn pass_counts(case: &CaseResult) -> Option<(usize, usize)> {
    use CaseStatus::*;
    if case.status == Skipped {
        return None;
    }
    let metrics = &case.metrics;
    if let Some(r) = complete_attempts(case) {
        let tested = r.attempts.len() - r.count(Skipped);
        return (tested > 0).then(|| (r.count(Passed), tested));
    }
    match (metrics.runs_succeeded, metrics.runs_attempted) {
        // Plain tests can store just one verdict. Flaky alone gives no fraction.
        (None | Some(0), 0) if case.status != Flaky => {
            Some((usize::from(case.status == Passed), 1))
        }
        (Some(passed), total) if total > 0 && passed <= total => {
            Some((passed as usize, total as usize))
        }
        _ => None,
    }
}

// Subtract before dividing, so 19/20 - 20/20 is exactly the parsed -0.05.
fn fraction_delta((a, n): (usize, usize), (b, m): (usize, usize)) -> f64 {
    let numerator = b as i128 * n as i128 - a as i128 * m as i128;
    numerator as f64 / (n as f64 * m as f64)
}

fn compare_attempts(before: &CaseResult, after: &CaseResult) -> (Option<f64>, Option<String>) {
    use CaseStatus::*;
    let Some(((pa, na), (pb, nb))) = pass_counts(before).zip(pass_counts(after)) else {
        return (None, None);
    };
    let delta = fraction_delta((pa, na), (pb, nb));
    let details = complete_attempts(before).zip(complete_attempts(after));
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

const UNKNOWN_REVISION: &str =
    "Serving revision unknown. Raw rates cannot establish a model change.";

fn comparability(a: &crate::core::Run, b: &crate::core::Run) -> Vec<String> {
    let mut warnings = Vec::new();
    if !a.runner_mock_only || !b.runner_mock_only {
        warnings.push(UNKNOWN_REVISION.into());
    }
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
    if let Some(scope) = &result.scope {
        return scope.print(result);
    }
    println!("Comparison limited. Aggregate history cannot establish a full improvement.");
    let short_id = |id: &str| super::view::safe(&id.chars().take(8).collect::<String>());
    let skill = result.skill_or_agent.as_deref().unwrap_or("unknown");
    println!(
        "\n  Comparing run {} → {}  ({})\n",
        short_id(&result.baseline_run_id),
        short_id(&result.current_run_id),
        super::view::safe(skill),
    );

    println!("  Comparable cases        {}", result.comparable_cases);
    for warning in &result.comparability_warnings {
        println!("  Comparison warning: {warning}");
    }
    for case in &result.cases {
        if let Some(change) = &case.behavior_change {
            println!("  {} · {change}", super::view::safe(&case.case_id));
        }
    }
    if let (Some(before), Some(after)) = (
        result.baseline_mean_effectiveness,
        result.current_mean_effectiveness,
    ) {
        println!("  Whole-run scores        {before:.2} → {after:.2} (for reference)");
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
        println!("  Matched effectiveness   {delta:+}   {arrow}{sig_note}");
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
            let delta = c.delta.map_or("  —  ".to_string(), |v| format!("{v:+}"));
            let rate = c
                .pass_rate_delta
                .map_or_else(|| "—".into(), |v| format!("{:+.1} pp", v * 100.0));
            let short_id: String = super::view::safe(&c.case_id).chars().take(29).collect();
            println!("  │ {short_id:<29} │{before:^8}│{after:^8}│{delta:^9}│{rate:^13}│");
        }
        println!("  └───────────────────────────────┴────────┴────────┴─────────┴─────────────┘");
    }

    println!();
    if result.regression {
        println!(
            "  {}",
            style(format!(
                "Exit 1 — regression exceeds threshold ({})",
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
) {
    if globals.json {
        JsonOutput::err(
            command,
            JsonError::new(code, message).with_suggestions(suggestions),
        )
        .print();
    } else {
        eprintln!("error: {}", super::view::safe(message));
        for s in &suggestions {
            eprintln!("  hint: {s}");
        }
    }
}

/// Freeze the selected IDs before scoring. An explicit current ID can be
/// inspected even when limited. Automatic selection skips focused and
/// incomplete runs, replay of fresh work and runs from other projects.
fn pinned_pair(
    pins: Vec<(Option<&str>, crate::core::Run)>,
    current: crate::core::Run,
    explicit: bool,
) -> Result<Option<(crate::core::Run, crate::core::Run)>, HistoryError> {
    let mut candidates = vec![current.id.0.clone()];
    if !explicit {
        candidates.extend(
            list_runs(i64::MAX as usize)?
                .into_iter()
                .filter(|r| r.id != current.id.0)
                .map(|r| r.id),
        );
    }
    for id in candidates {
        let run = if id == current.id.0 {
            current.clone()
        } else {
            crate::reporters::inspect_run(crate::reporters::history_path(), &id, false)?
                .ok_or_else(|| HistoryError::NotFound(id.clone()))?
        };
        if run.id.0 != id {
            return Err(HistoryError::MismatchedId(id));
        }
        for (mode, base) in &pins {
            let archived;
            let run = if let Some(mode) = mode {
                let Some(candidate) =
                    super::workflow::project_candidate(&id, mode).map_err(HistoryError::Pin)?
                else {
                    continue;
                };
                archived = candidate;
                &archived
            } else {
                &run
            };
            if base.id == run.id
                || base.skill_or_agent != run.skill_or_agent
                || (!explicit && base.started_at > run.started_at)
            {
                continue;
            }
            if let (Some(x), Some(y)) = (&base.summary.reliability, &run.summary.reliability) {
                if x.source != y.source || x.modes.keys().ne(y.modes.keys()) {
                    continue;
                }
                if !explicit
                    && (x.counts.filtered != 0
                        || y.counts.filtered != 0
                        || y.counts.completed != y.counts.planned)
                {
                    continue;
                }
                for v in [base, run] {
                    super::results::check_saved(v).map_err(HistoryError::Pin)?;
                }
                if !explicit && scope::Scope::assess(base, run).is_none_or(|v| !v.raw_pair) {
                    continue;
                }
            } else if base.summary.reliability.is_some() != run.summary.reliability.is_some() {
                continue;
            }
            return Ok(Some((base.clone(), run.clone())));
        }
    }
    Ok(None)
}

/// Resolve once, requiring a committed stable tag and an exact stored target.
pub(crate) fn selected_baseline(
    spec: &str,
    tag_only: bool,
    current: &str,
) -> Result<crate::core::Run, HistoryError> {
    if spec == "stable" {
        super::workflow::check_stable_tag().map_err(HistoryError::Pin)?;
    }
    fetch_baseline(spec, tag_only, current)
}
