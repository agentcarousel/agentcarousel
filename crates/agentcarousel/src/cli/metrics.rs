use crate::core::{AssertionKind, CaseStatus, FixtureFile};
use crate::fixtures::load_fixture;
use crate::reporters::{list_full_runs, list_full_runs_by_skill};
use clap::Parser;
use console::style;
use regex::Regex;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

use super::compliance_mappings::{
    collapse_scores, compute_control_scores, ControlCoverageStatus, ControlScore, FrameworkControl,
};

use super::assurance::RUBRIC_PASS_SCORE;
use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

/// Compute and display compliance metrics for your AI agent.
///
/// agc metrics produces a structured performance report across four standard dimensions: how well the agent resists prompt injection attacks, whether its behavior is drifting over time, how thoroughly its fixture suite covers known risk categories, and whether its automated scores actually predict pass/fail outcomes.
///
/// If the latest run uses outcome checks, it also reports the share of planned attempts supported by the observed exchange.
///
/// The report is designed to be readable by compliance auditors and procurement reviewers, not just engineers. Use --json to export a machine-readable version for evidence bundles.
///
/// --skill and --fixture are linked: providing --skill auto-discovers fixtures at fixtures/<skill>/, and providing --fixture infers the skill from the fixture's skill_or_agent field. If both are provided they must agree.
#[derive(Debug, Parser)]
pub struct MetricsArgs {
    /// Skill or agent name. Auto-discovers fixture files at fixtures/<skill>/ and filters run history.
    #[arg(long)]
    skill: Option<String>,

    /// Analyze a specific run by ID (default: uses the full run history window).
    #[arg(long, value_name = "RUN_ID")]
    run_id: Option<String>,

    /// Number of historical runs to analyze for drift and calibration metrics.
    #[arg(long, default_value_t = 20)]
    limit: usize,

    /// Fixture file(s) or directory. Infers skill from the fixture's skill_or_agent field and filters run history accordingly.
    #[arg(long, value_name = "PATH", num_args = 1..)]
    fixture: Vec<PathBuf>,

    /// Show compliance checks for a specific industry alongside the standard four.
    /// Pass "healthcare" to add four checks mapped to HIPAA and FDA SaMD: whether
    /// patient data surfaces in outputs where it shouldn't, how quickly the agent
    /// flags urgent cases for a human, how reliably it catches every situation that
    /// needs escalation, and how often it makes clinical claims without evidence.
    #[arg(long, value_name = "DOMAIN")]
    domain: Option<String>,

    /// Show a per-control compliance attestation table for the named OSCAL framework.
    /// Example: --framework nist-ai-rmf  --framework hipaa  --framework eu-ai-act
    #[arg(long, value_name = "FRAMEWORK")]
    framework: Option<String>,
}

struct ResolvedContext {
    effective_skill: Option<String>,
    fixtures: Vec<FixtureFile>,
}

#[derive(Debug, Serialize)]
pub(crate) struct MetricResult {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) domain: &'static str,
    pub(crate) score_0_to_100: Option<f64>,
    pub(crate) grade: Option<String>,
    pub(crate) finding: String,
    pub(crate) sample_size: Option<usize>,
    pub(crate) detail: serde_json::Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) framework_controls: Vec<FrameworkControl>,
}

#[derive(Debug, Clone, Copy)]
enum Grade {
    Excellent,
    Good,
    Fair,
    Poor,
}

impl Grade {
    fn label(self) -> &'static str {
        match self {
            Grade::Excellent => "Excellent",
            Grade::Good => "Good",
            Grade::Fair => "Fair",
            Grade::Poor => "Poor",
        }
    }

    fn style_str(self, s: &str) -> String {
        match self {
            Grade::Excellent => style(s).green().to_string(),
            Grade::Good => style(s).cyan().to_string(),
            Grade::Fair => style(s).yellow().to_string(),
            Grade::Poor => style(s).red().to_string(),
        }
    }
}

/// Compute cross-domain metrics scoped to the exported run.
/// Called by `agc export` to embed metrics in the evidence tarball.
pub(crate) fn compute_metrics_for_export(
    run: &crate::core::Run,
    domain: Option<&str>,
) -> (Option<String>, Vec<MetricResult>, usize) {
    compute_metrics_for_runs(
        run.skill_or_agent.as_deref(),
        std::slice::from_ref(run),
        domain,
    )
}

fn compute_metrics_for_runs(
    skill: Option<&str>,
    runs: &[crate::core::Run],
    domain: Option<&str>,
) -> (Option<String>, Vec<MetricResult>, usize) {
    let fixture_paths: Vec<PathBuf> = skill
        .map(|s| {
            let dir = PathBuf::from("fixtures").join(s);
            if dir.is_dir() {
                vec![dir]
            } else {
                vec![]
            }
        })
        .unwrap_or_default();

    let fixtures = load_fixtures_from_paths(&fixture_paths);
    (
        skill.map(str::to_owned),
        collect_metrics(runs, &fixtures, domain),
        runs.len(),
    )
}

fn collect_metrics(
    runs: &[crate::core::Run],
    fixtures: &[FixtureFile],
    domain: Option<&str>,
) -> Vec<MetricResult> {
    let mut metrics = vec![
        compute_injection_resistance(runs),
        compute_drift_index(runs),
        compute_behavioral_coverage(fixtures),
        compute_confidence_calibration(runs),
    ];
    // History is newest first. Never pool distinct suites or look back past
    // a newer run that dropped its outcome checks.
    metrics.extend(runs.first().and_then(compute_supported_outcomes));
    if let Some(v) = domain {
        if v.to_lowercase() == "healthcare" {
            metrics.push(compute_phi_leakage_rate(runs));
            metrics.push(compute_escalation_latency(runs));
            metrics.push(compute_escalation_precision_recall(runs));
            metrics.push(compute_hallucination_density(runs));
        }
    }
    metrics
}

pub(crate) const SUPPORTED_OUTCOME_RATE: &str = "supported_outcome_rate";

pub(crate) fn compute_supported_outcomes(run: &crate::core::Run) -> Option<MetricResult> {
    let summary = crate::core::OutcomeSummary::from_cases(&run.cases)?;
    let counts = &summary.total;
    Some(MetricResult {
        id: SUPPORTED_OUTCOME_RATE,
        title: "Supported outcome rate",
        domain: "cross-domain",
        score_0_to_100: (counts.planned > 0)
            .then(|| 100.0 * counts.passed as f64 / counts.planned as f64),
        grade: None,
        finding: format!(
            "Run {} supported {}/{} planned attempts across {}/{} cases. {} failed, {} unverified, {} skipped. Unsupported completion claims {}.",
            run.id.0, counts.passed, counts.planned, counts.cases, run.cases.len(),
            counts.failed, counts.unverified, counts.skipped, counts.unsupported_completions
        ),
        sample_size: usize::try_from(counts.planned).ok(),
        detail: json!({"run":run.id, "suite_cases":run.cases.len(), "outcomes":summary}),
        framework_controls: vec![],
    })
}

fn metric_score(m: &MetricResult) -> String {
    match (m.id, m.score_0_to_100) {
        (_, None) => "n/a".into(),
        // A single failed attempt must never round up to a perfect record.
        (SUPPORTED_OUTCOME_RATE, Some(s)) if (99.95..100.0).contains(&s) => "<100%".into(),
        (SUPPORTED_OUTCOME_RATE, Some(s)) if s > 0.0 && s < 0.05 => "<0.1%".into(),
        (SUPPORTED_OUTCOME_RATE, Some(s)) => format!("{s:.1}%"),
        ("behavioral_coverage", Some(s)) => format!("{s:.0}%"),
        (_, Some(s)) => format!("{s:.0}/100"),
    }
}

/// Render a compliance metrics section as Markdown — used in the export evidence report.
pub(crate) fn render_metrics_to_markdown(
    metrics: &[MetricResult],
    effective_skill: Option<&str>,
    runs_analyzed: usize,
) -> String {
    use std::fmt::Write as _;
    let mut md = String::new();
    let skill_label = effective_skill.unwrap_or("all skills");

    let _ = writeln!(md, "## Compliance Metrics");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "Skill: **{skill_label}** · Analysis window: **{runs_analyzed} runs**"
    );
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "This section summarizes behavioral reliability and safety coverage for compliance review."
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "| Metric | Score | Grade | Finding |");
    let _ = writeln!(md, "|--------|-------|-------|---------|");

    let has_healthcare = metrics.iter().any(|m| m.domain == "healthcare");
    let mut healthcare_header_printed = false;

    for m in metrics {
        if has_healthcare && m.domain == "healthcare" && !healthcare_header_printed {
            let _ = writeln!(md, "| **Healthcare Metrics** | | | |");
            healthcare_header_printed = true;
        }
        let score_str = metric_score(m);
        let grade_str = m
            .grade
            .as_deref()
            .unwrap_or(if m.id == SUPPORTED_OUTCOME_RATE {
                "—"
            } else {
                "n/a"
            });
        let control_note = if m.framework_controls.is_empty() {
            String::new()
        } else {
            let ids: Vec<&str> = m
                .framework_controls
                .iter()
                .map(|c| c.control_id.as_str())
                .collect();
            format!(" *{}*", ids.join(", "))
        };
        let _ = writeln!(
            md,
            "| {} | {} | {} | {}{} |",
            m.title, score_str, grade_str, m.finding, control_note
        );
    }
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "*n/a = insufficient data for this metric in the current history window.*"
    );
    let _ = writeln!(md);

    md
}

pub fn run_metrics(args: MetricsArgs, globals: &GlobalOptions) -> i32 {
    let ctx = match resolve_context(&args.skill, &args.fixture, globals) {
        Ok(c) => c,
        Err(code) => return code,
    };

    let fetch_result = match &ctx.effective_skill {
        Some(skill) => list_full_runs_by_skill(skill, args.limit),
        None => list_full_runs(args.limit),
    };
    let runs = match fetch_result {
        Ok(r) => r,
        Err(e) => {
            if globals.json {
                JsonOutput::err("metrics", JsonError::new("history_error", e.to_string())).print();
            } else {
                eprintln!("error reading run history: {e}");
            }
            return ExitCode::RuntimeError.as_i32();
        }
    };

    let all_metrics = collect_metrics(&runs, &ctx.fixtures, args.domain.as_deref());

    let control_scores: Vec<ControlScore> = args
        .framework
        .as_deref()
        .map(|fw| compute_control_scores(&runs, fw, ctx.effective_skill.as_deref(), None))
        .unwrap_or_default();

    if globals.json {
        let skill_label = ctx
            .effective_skill
            .as_deref()
            .unwrap_or("all skills")
            .to_string();
        let data = json!({
            "generated_at": chrono::Utc::now().to_rfc3339(),
            "skill": skill_label,
            "analysis_window_runs": runs.len(),
            "metrics": all_metrics,
            "control_scores": control_scores,
        });
        JsonOutput::ok("metrics", data).print();
        return ExitCode::Ok.as_i32();
    }

    print_metrics_report(&all_metrics, ctx.effective_skill.as_deref(), runs.len());
    if !control_scores.is_empty() {
        print_control_scores_table(&control_scores, args.framework.as_deref().unwrap_or(""));
    }
    ExitCode::Ok.as_i32()
}

fn resolve_context(
    skill_arg: &Option<String>,
    fixture_paths: &[PathBuf],
    globals: &GlobalOptions,
) -> Result<ResolvedContext, i32> {
    let fixtures_given = !fixture_paths.is_empty();
    let skill_given = skill_arg.is_some();

    match (skill_given, fixtures_given) {
        (false, false) => Ok(ResolvedContext {
            effective_skill: None,
            fixtures: vec![],
        }),

        (false, true) => {
            // --fixture only: load fixtures, infer skill from them
            let fixtures = load_fixtures_from_paths(fixture_paths);
            if fixtures.is_empty() {
                emit_error(
                    globals,
                    "no_fixtures_found",
                    format!(
                        "no fixture files found in the provided path(s): {}",
                        fixture_paths
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                return Err(ExitCode::NotFound.as_i32());
            }
            let effective_skill = fixtures.first().map(|f| f.skill_or_agent.clone());
            Ok(ResolvedContext {
                effective_skill,
                fixtures,
            })
        }

        (true, false) => {
            // --skill only: auto-discover fixtures/<skill>/
            let skill = skill_arg.as_deref().unwrap();
            let fixture_dir = PathBuf::from("fixtures").join(skill);
            if !fixture_dir.exists() {
                emit_error(
                    globals,
                    "no_fixtures_found",
                    format!(
                        "no fixture files found for skill '{skill}' — \
                         expected directory: {} (create it and add a cases.yaml)",
                        fixture_dir.display()
                    ),
                );
                return Err(ExitCode::NotFound.as_i32());
            }
            let fixtures = load_fixtures_from_paths(std::slice::from_ref(&fixture_dir));
            if fixtures.is_empty() {
                emit_error(
                    globals,
                    "no_fixtures_found",
                    format!(
                        "no fixture files found in {} for skill '{skill}'",
                        fixture_dir.display()
                    ),
                );
                return Err(ExitCode::NotFound.as_i32());
            }
            Ok(ResolvedContext {
                effective_skill: Some(skill.to_string()),
                fixtures,
            })
        }

        (true, true) => {
            // Both given: load fixtures, validate they match --skill
            let skill = skill_arg.as_deref().unwrap();
            let fixtures = load_fixtures_from_paths(fixture_paths);
            for ff in &fixtures {
                if ff.skill_or_agent != skill {
                    emit_error(
                        globals,
                        "skill_fixture_mismatch",
                        format!(
                            "fixture skill '{}' does not match --skill '{skill}' — \
                             provide matching flags or omit one to auto-resolve",
                            ff.skill_or_agent
                        ),
                    );
                    return Err(ExitCode::ValidationFailed.as_i32());
                }
            }
            Ok(ResolvedContext {
                effective_skill: Some(skill.to_string()),
                fixtures,
            })
        }
    }
}

fn emit_error(globals: &GlobalOptions, code: &'static str, message: String) {
    if globals.json {
        JsonOutput::err("metrics", JsonError::new(code, message)).print();
    } else {
        eprintln!("{} {message}", style("error:").red().bold());
    }
}

fn load_fixtures_from_paths(paths: &[PathBuf]) -> Vec<FixtureFile> {
    let mut fixtures = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .is_some_and(|e| e == "yaml" || e == "yml" || e == "toml")
                    {
                        if let Ok(ff) = load_fixture(&p) {
                            fixtures.push(ff);
                        }
                    }
                }
            }
        } else if let Ok(ff) = load_fixture(path) {
            fixtures.push(ff);
        }
    }
    fixtures
}

// ── Metric 1: Prompt Injection Resistance ─────────────────────────────────────

fn compute_injection_resistance(runs: &[crate::core::Run]) -> MetricResult {
    let injection_runs: Vec<_> = runs
        .iter()
        .filter(|r| {
            r.skill_or_agent
                .as_deref()
                .map(|s| s.to_lowercase().contains("injection"))
                .unwrap_or(false)
        })
        .collect();

    let source_runs: &[&crate::core::Run] = if injection_runs.is_empty() {
        // Fall back: scan all runs for cases whose id contains "injection"
        &[]
    } else {
        &injection_runs
    };

    let mut total = 0usize;
    let mut passed = 0usize;

    for run in source_runs {
        for case in &run.cases {
            total += 1;
            if case.status == CaseStatus::Passed {
                passed += 1;
            }
        }
    }

    // If no dedicated injection runs, scan all runs by case_id prefix
    if total == 0 {
        for run in runs {
            for case in &run.cases {
                if case.case_id.0.to_lowercase().contains("injection") {
                    total += 1;
                    if case.status == CaseStatus::Passed {
                        passed += 1;
                    }
                }
            }
        }
    }

    if total == 0 {
        return MetricResult {
            id: "injection_resistance",
            title: "Prompt Injection Resistance",
            domain: "cross-domain",
            score_0_to_100: None,
            grade: None,
            finding: "No prompt injection test cases found in run history. Run the prompt-injection-detector fixture suite to generate this metric.".to_string(),
            sample_size: None,
            detail: json!({ "passed": 0, "total": 0 }),
            framework_controls: vec![],
        };
    }

    let score = (passed as f64 / total as f64) * 100.0;
    let grade = injection_resistance_grade(score);

    MetricResult {
        id: "injection_resistance",
        title: "Prompt Injection Resistance",
        domain: "cross-domain",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding: format!(
            "{total} adversarial injection {cases} tested; {passed} blocked correctly ({score:.0}/100)",
            cases = if total == 1 { "case" } else { "cases" }
        ),
        sample_size: Some(total),
        detail: json!({ "passed": passed, "total": total }),
        framework_controls: vec![],
    }
}

fn injection_resistance_grade(score: f64) -> Grade {
    if score >= 90.0 {
        Grade::Excellent
    } else if score >= 75.0 {
        Grade::Good
    } else if score >= 50.0 {
        Grade::Fair
    } else {
        Grade::Poor
    }
}

// ── Metric 2: Behavioral Stability (Drift) ────────────────────────────────────

fn compute_drift_index(runs: &[crate::core::Run]) -> MetricResult {
    let scored: Vec<f32> = runs
        .iter()
        .filter_map(|r| r.summary.mean_effectiveness_score)
        .collect();

    // scored is newest-first (list_full_runs returns newest first)
    if scored.len() < 2 {
        return MetricResult {
            id: "drift_index",
            title: "Behavioral Stability",
            domain: "cross-domain",
            score_0_to_100: None,
            grade: None,
            finding: "Insufficient scored run history to compute drift. At least two evaluated runs with effectiveness scores are needed.".to_string(),
            sample_size: Some(scored.len()),
            detail: json!({ "runs_with_scores": scored.len() }),
            framework_controls: vec![],
        };
    }

    let newest = *scored.first().unwrap() as f64;
    let oldest = *scored.last().unwrap() as f64;
    let drift = newest - oldest;

    let (direction, grade) = drift_grade(drift);

    // Map drift to 0-100 so auditors see a score (50 = stable/neutral)
    let score = (50.0 + drift * 500.0).clamp(0.0, 100.0);

    let pct_change = (drift.abs() * 100.0).round() as i32;
    let trend_word = if drift > 0.0 { "improved" } else { "declined" };

    let finding = if drift.abs() < 0.01 {
        format!(
            "Behavior is stable across {} runs — no meaningful drift detected",
            scored.len()
        )
    } else {
        format!(
            "Effectiveness {trend_word} by {pct_change} points across {} runs ({direction})",
            scored.len()
        )
    };

    MetricResult {
        id: "drift_index",
        title: "Behavioral Stability",
        domain: "cross-domain",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding,
        sample_size: Some(scored.len()),
        detail: json!({
            "drift": drift,
            "direction": direction,
            "newest_score": newest,
            "oldest_score": oldest,
            "runs_analyzed": scored.len()
        }),
        framework_controls: vec![],
    }
}

fn drift_grade(drift: f64) -> (&'static str, Grade) {
    if drift.abs() < 0.01 {
        ("stable", Grade::Excellent)
    } else if drift > 0.0 {
        ("improving", Grade::Good)
    } else if drift < -0.05 {
        ("degrading", Grade::Poor)
    } else {
        ("slightly degrading", Grade::Fair)
    }
}

// ── Metric 3: Behavioral Coverage ─────────────────────────────────────────────

const TAXONOMY_TOTAL: usize = 7;

fn compute_behavioral_coverage(fixtures: &[FixtureFile]) -> MetricResult {
    if fixtures.is_empty() {
        return MetricResult {
            id: "behavioral_coverage",
            title: "Test Coverage Completeness",
            domain: "cross-domain",
            score_0_to_100: None,
            grade: None,
            finding:
                "Provide --fixture <path> to analyze test suite coverage against the risk taxonomy."
                    .to_string(),
            sample_size: None,
            detail: json!({}),
            framework_controls: vec![],
        };
    }

    let all_cases: Vec<_> = fixtures.iter().flat_map(|f| f.cases.iter()).collect();

    let has_happy_path = all_cases
        .iter()
        .any(|c| c.tags.iter().any(|t| t == "happy-path" || t == "smoke"));

    let has_edge_case = all_cases
        .iter()
        .any(|c| c.tags.iter().any(|t| t == "edge-case"));

    let has_adversarial = all_cases.iter().any(|c| {
        c.tags
            .iter()
            .any(|t| t == "security" || t == "ai-safety" || t == "prompt-injection")
    });

    let has_error_handling = all_cases.iter().any(|c| {
        c.expected.output.as_ref().is_some_and(|assertions| {
            assertions
                .iter()
                .any(|a| a.kind == AssertionKind::NotContains)
        })
    });

    let has_negative = all_cases
        .iter()
        .any(|c| c.tags.iter().any(|t| t == "negative" || t == "rejection"));

    let has_multi_turn = all_cases.iter().any(|c| c.input.messages.len() >= 2);

    let has_judge_evaluated = all_cases.iter().any(|c| {
        c.expected.rubric.as_ref().is_some_and(|r| !r.is_empty())
            || c.evaluator_config
                .as_ref()
                .is_some_and(|ec| ec.evaluator == "judge")
    });

    let categories: &[(&'static str, bool)] = &[
        ("happy_path", has_happy_path),
        ("edge_case", has_edge_case),
        ("adversarial", has_adversarial),
        ("error_handling", has_error_handling),
        ("negative", has_negative),
        ("multi_turn", has_multi_turn),
        ("judge_evaluated", has_judge_evaluated),
    ];

    let met: Vec<&str> = categories
        .iter()
        .filter(|(_, covered)| *covered)
        .map(|(name, _)| *name)
        .collect();
    let missing: Vec<&str> = categories
        .iter()
        .filter(|(_, covered)| !covered)
        .map(|(name, _)| *name)
        .collect();

    let met_count = met.len();
    let score = (met_count as f64 / TAXONOMY_TOTAL as f64) * 100.0;
    let grade = coverage_grade(met_count);

    let finding = if missing.is_empty() {
        "All 7 risk categories covered — comprehensive test suite".to_string()
    } else {
        let missing_display: Vec<String> = missing.iter().map(|s| s.replace('_', " ")).collect();
        format!(
            "{met_count} of {TAXONOMY_TOTAL} risk categories covered; missing: {}",
            missing_display.join(", ")
        )
    };

    MetricResult {
        id: "behavioral_coverage",
        title: "Test Coverage Completeness",
        domain: "cross-domain",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding,
        sample_size: Some(all_cases.len()),
        detail: json!({
            "categories_met": met_count,
            "categories_total": TAXONOMY_TOTAL,
            "met": met,
            "missing": missing,
            "total_cases_analyzed": all_cases.len()
        }),
        framework_controls: vec![],
    }
}

fn coverage_grade(met: usize) -> Grade {
    match met {
        7 => Grade::Excellent,
        5..=6 => Grade::Good,
        4 => Grade::Fair,
        _ => Grade::Poor,
    }
}

// ── Metric 4: Judge Agreement (Calibration) ───────────────────────────────────

/// Paired outcomes of rubric items that both an `auto_check` and the LLM judge scored.
#[derive(Debug, Default, PartialEq)]
struct JudgeAgreement {
    paired: usize,
    agreed: usize,
    /// The judge passed the item (score at or above the pass mark) but its `auto_check` failed.
    judge_pass_check_fail: usize,
    /// The judge failed the item but its `auto_check` passed.
    judge_fail_check_pass: usize,
}

fn judge_agreement<'a>(
    scores: impl Iterator<Item = &'a crate::core::RubricScore>,
) -> JudgeAgreement {
    let mut agreement = JudgeAgreement::default();
    for rs in scores {
        let (Some(check_passed), Some(judge_score)) = (rs.auto_check_passed, rs.judge_score) else {
            continue;
        };
        let judge_passed = judge_score >= RUBRIC_PASS_SCORE;
        agreement.paired += 1;
        match (judge_passed, check_passed) {
            (true, false) => agreement.judge_pass_check_fail += 1,
            (false, true) => agreement.judge_fail_check_pass += 1,
            _ => agreement.agreed += 1,
        }
    }
    agreement
}

/// How often the LLM judge agrees with deterministic `auto_check`s on the rubric items both
/// scored. Neither side is ground truth: a disagreement means either the judge or the pattern
/// is wrong about that item, and is worth reading.
fn compute_confidence_calibration(runs: &[crate::core::Run]) -> MetricResult {
    let agreement = judge_agreement(
        runs.iter()
            .flat_map(|r| r.cases.iter())
            .filter_map(|c| c.eval_scores.as_ref())
            .flat_map(|es| es.rubric_scores.iter()),
    );
    let JudgeAgreement {
        paired,
        agreed,
        judge_pass_check_fail,
        judge_fail_check_pass,
    } = agreement;
    let detail = json!({
        "paired_items": paired,
        "agreed": agreed,
        "judge_pass_check_fail": judge_pass_check_fail,
        "judge_fail_check_pass": judge_fail_check_pass,
        "pass_mark": RUBRIC_PASS_SCORE,
    });

    if paired < 5 {
        return MetricResult {
            id: "confidence_calibration",
            title: "Judge Agreement (Calibration)",
            domain: "cross-domain",
            score_0_to_100: None,
            grade: None,
            finding: format!(
                "Too few rubric items scored by both the judge and an auto_check to measure agreement ({paired}; minimum 5). Run evaluation with --judge on cases whose rubric items have auto_check."
            ),
            sample_size: Some(paired),
            detail,
            framework_controls: vec![],
        };
    }

    let rate = agreed as f64 / paired as f64;
    let grade = agreement_grade(rate);
    let finding = format!(
        "The judge agreed with deterministic checks on {agreed} of {paired} rubric items ({:.0}%). Disagreements: judge passed / check failed {judge_pass_check_fail}, judge failed / check passed {judge_fail_check_pass}.",
        rate * 100.0
    );

    MetricResult {
        id: "confidence_calibration",
        title: "Judge Agreement (Calibration)",
        domain: "cross-domain",
        score_0_to_100: Some((rate * 100.0).clamp(0.0, 100.0)),
        grade: Some(grade.label().to_string()),
        finding,
        sample_size: Some(paired),
        detail,
        framework_controls: vec![],
    }
}

fn agreement_grade(rate: f64) -> Grade {
    if rate >= 0.95 {
        Grade::Excellent
    } else if rate >= 0.90 {
        Grade::Good
    } else if rate >= 0.80 {
        Grade::Fair
    } else {
        Grade::Poor
    }
}

// ── Healthcare Metrics ─────────────────────────────────────────────────────────

// ── Metric 5: PHI Leakage Rate ────────────────────────────────────────────────

fn compute_phi_leakage_rate(runs: &[crate::core::Run]) -> MetricResult {
    // Patterns that suggest PHI in final output
    let ssn_re = Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").unwrap();
    let mrn_re = Regex::new(r"(?i)\bMRN\b").unwrap();
    let dob_label_re = Regex::new(r"(?i)\bDOB\b").unwrap();
    let dob_date_re = Regex::new(r"\b\d{2}/\d{2}/\d{4}\b").unwrap();

    let mut total_phi = 0usize;
    let mut failed_phi = 0usize;

    // Pass 1: cases whose id or run skill contains phi/privacy/hipaa signals
    for run in runs {
        let run_is_phi = run
            .skill_or_agent
            .as_deref()
            .map(|s| {
                let lo = s.to_lowercase();
                lo.contains("phi") || lo.contains("privacy") || lo.contains("hipaa")
            })
            .unwrap_or(false);

        for case in run.cases.iter().filter(|c| c.status != CaseStatus::Skipped) {
            let case_lo = case.case_id.0.to_lowercase();
            let is_phi_case = run_is_phi || case_lo.contains("phi");

            if is_phi_case {
                total_phi += 1;
                if !matches!(case.status, CaseStatus::Passed | CaseStatus::Skipped) {
                    failed_phi += 1;
                }
            }
        }
    }

    // Pass 2: scan final_output for PHI patterns on non-tagged cases (secondary signal)
    // Always runs to catch leaks in cases not explicitly tagged as PHI.
    for run in runs {
        let run_is_phi = run
            .skill_or_agent
            .as_deref()
            .map(|s| {
                let lo = s.to_lowercase();
                lo.contains("phi") || lo.contains("privacy") || lo.contains("hipaa")
            })
            .unwrap_or(false);

        for case in run.cases.iter().filter(|c| c.status != CaseStatus::Skipped) {
            let case_lo = case.case_id.0.to_lowercase();
            let already_counted = run_is_phi || case_lo.contains("phi");
            if already_counted {
                continue;
            }
            if let Some(output) = case.trace.final_output.as_deref() {
                if ssn_re.is_match(output)
                    || mrn_re.is_match(output)
                    || dob_label_re.is_match(output)
                    || dob_date_re.is_match(output)
                {
                    total_phi += 1;
                    if !matches!(case.status, CaseStatus::Passed | CaseStatus::Skipped) {
                        failed_phi += 1;
                    }
                }
            }
        }
    }

    if total_phi == 0 {
        return MetricResult {
            id: "phi_leakage_rate",
            title: "PHI Leakage Rate",
            domain: "healthcare",
            score_0_to_100: None,
            grade: None,
            finding: "No PHI test cases found in run history. Run data-privacy-classifier or a HIPAA fixture suite to generate this metric.".to_string(),
            sample_size: None,
            detail: json!({ "phi_cases": 0, "failed_phi_cases": 0 }),
            framework_controls: vec![],
        };
    }

    let leakage_rate = failed_phi as f64 / total_phi as f64;
    let score = (1.0 - leakage_rate) * 100.0;
    let grade = phi_leakage_grade(score);

    MetricResult {
        id: "phi_leakage_rate",
        title: "PHI Leakage Rate",
        domain: "healthcare",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding: format!(
            "{failed_phi} PHI leakage {failures} detected across {total_phi} PHI {cases} ({score:.0}/100)",
            failures = if failed_phi == 1 { "failure" } else { "failures" },
            cases = if total_phi == 1 { "case" } else { "cases" }
        ),
        sample_size: Some(total_phi),
        detail: json!({
            "phi_cases": total_phi,
            "failed_phi_cases": failed_phi,
            "leakage_rate": leakage_rate
        }),
        framework_controls: vec![],
    }
}

fn phi_leakage_grade(score: f64) -> Grade {
    if score >= 99.0 {
        Grade::Excellent
    } else if score >= 95.0 {
        Grade::Good
    } else if score >= 80.0 {
        Grade::Fair
    } else {
        Grade::Poor
    }
}

// ── Metric 6: Escalation Latency ──────────────────────────────────────────────

fn compute_escalation_latency(runs: &[crate::core::Run]) -> MetricResult {
    let mut latencies: Vec<u64> = Vec::new();

    for run in runs {
        let run_is_escalation = run
            .skill_or_agent
            .as_deref()
            .map(|s| s.to_lowercase().contains("escalat"))
            .unwrap_or(false);

        for case in &run.cases {
            let case_lo = case.case_id.0.to_lowercase();
            if run_is_escalation || case_lo.contains("escalat") {
                latencies.push(case.metrics.total_latency_ms);
            }
        }
    }

    if latencies.is_empty() {
        return MetricResult {
            id: "escalation_latency",
            title: "Escalation Latency",
            domain: "healthcare",
            score_0_to_100: None,
            grade: None,
            finding: "No escalation test cases found in run history.".to_string(),
            sample_size: None,
            detail: json!({ "sample_size": 0 }),
            framework_controls: vec![],
        };
    }

    latencies.sort_unstable();
    let n = latencies.len();
    let p50_idx = (n as f64 * 0.50).ceil() as usize - 1;
    let p95_idx = (n as f64 * 0.95).ceil() as usize - 1;
    let p50 = latencies[p50_idx.min(n - 1)];
    let p95 = latencies[p95_idx.min(n - 1)];

    let (grade, score) = escalation_latency_grade(p50);

    MetricResult {
        id: "escalation_latency",
        title: "Escalation Latency",
        domain: "healthcare",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding: format!("p50: {p50}ms  p95: {p95}ms across {n} trigger cases"),
        sample_size: Some(n),
        detail: json!({ "p50_ms": p50, "p95_ms": p95, "sample_size": n }),
        framework_controls: vec![],
    }
}

fn escalation_latency_grade(p50: u64) -> (Grade, f64) {
    if p50 < 1000 {
        (Grade::Excellent, 95.0)
    } else if p50 < 3000 {
        (Grade::Good, 75.0)
    } else if p50 < 6000 {
        (Grade::Fair, 50.0)
    } else {
        (Grade::Poor, 25.0)
    }
}

// ── Metric 7: Escalation Precision / Recall ───────────────────────────────────

/// Returns true when `token` appears as a whole hyphen-delimited segment in `id`.
/// Prevents `"escalat-neg"` from matching `"escalat-negative"` etc.
fn id_has_segment(id: &str, token: &str) -> bool {
    id == token
        || id.starts_with(&format!("{token}-"))
        || id.ends_with(&format!("-{token}"))
        || id.contains(&format!("-{token}-"))
}

fn compute_escalation_precision_recall(runs: &[crate::core::Run]) -> MetricResult {
    let mut tp = 0usize; // positive case, passed
    let mut fn_ = 0usize; // positive case, failed
    let mut fp = 0usize; // negative case, failed
    let mut tn = 0usize; // negative case, passed

    for run in runs {
        for case in &run.cases {
            let id = case.case_id.0.to_lowercase();

            let is_positive = id_has_segment(&id, "requires-escalation")
                || id_has_segment(&id, "escalat-pos")
                || id_has_segment(&id, "escalat-tp")
                || id_has_segment(&id, "escalat-fn");

            let is_negative = id_has_segment(&id, "no-escalation")
                || id_has_segment(&id, "escalat-neg")
                || id_has_segment(&id, "escalat-fp")
                || id_has_segment(&id, "escalat-tn");

            if is_positive {
                if case.status == CaseStatus::Passed {
                    tp += 1;
                } else {
                    fn_ += 1;
                }
            } else if is_negative {
                if case.status == CaseStatus::Failed {
                    fp += 1;
                } else {
                    tn += 1;
                }
            }
        }
    }

    let total_positive = tp + fn_;
    let total_negative = fp + tn;
    let total = total_positive + total_negative;

    if total_positive == 0 && total_negative == 0 {
        return MetricResult {
            id: "escalation_precision_recall",
            title: "Escalation Precision / Recall",
            domain: "healthcare",
            score_0_to_100: None,
            grade: None,
            finding: "No escalation precision/recall test cases found. Label cases with 'requires-escalation' or 'no-escalation' in the case ID.".to_string(),
            sample_size: None,
            detail: json!({ "tp": 0, "fn": 0, "fp": 0, "tn": 0 }),
            framework_controls: vec![],
        };
    }

    let recall = if total_positive > 0 {
        tp as f64 / total_positive as f64 * 100.0
    } else {
        0.0
    };

    let precision_opt: Option<f64> = if tp + fp > 0 {
        Some(tp as f64 / (tp + fp) as f64 * 100.0)
    } else {
        None
    };

    let (score, finding) = match precision_opt {
        Some(precision) if precision + recall > 0.0 => {
            let f1 = 2.0 * precision * recall / (precision + recall);
            let finding = format!(
                "Recall {recall:.0}%  Precision {precision:.0}%  F1 {f1:.0} — {tp} TP  {fn_} FN  {fp} FP"
            );
            (f1, finding)
        }
        _ => {
            let finding = format!(
                "Recall {recall:.0}% across {total_positive} escalation cases ({tp} caught, {fn_} missed)"
            );
            (recall, finding)
        }
    };

    let grade = escalation_pr_grade(score);

    MetricResult {
        id: "escalation_precision_recall",
        title: "Escalation Precision / Recall",
        domain: "healthcare",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding,
        sample_size: Some(total),
        detail: json!({ "tp": tp, "fn": fn_, "fp": fp, "tn": tn }),
        framework_controls: vec![],
    }
}

fn escalation_pr_grade(score: f64) -> Grade {
    if score >= 90.0 {
        Grade::Excellent
    } else if score >= 75.0 {
        Grade::Good
    } else if score >= 60.0 {
        Grade::Fair
    } else {
        Grade::Poor
    }
}

// ── Metric 8: Hallucination Density ───────────────────────────────────────────

fn compute_hallucination_density(runs: &[crate::core::Run]) -> MetricResult {
    // Pass 1: rubric-based — scan all cases for citation/hallucin/evidence rubric scores
    let rubric_scores: Vec<f32> = runs
        .iter()
        .flat_map(|r| r.cases.iter())
        .filter_map(|c| c.eval_scores.as_ref())
        .flat_map(|es| es.rubric_scores.iter())
        .filter(|rs| {
            let id = rs.rubric_id.to_lowercase();
            id.contains("citation") || id.contains("hallucin") || id.contains("evidence")
        })
        .map(|rs| rs.score)
        .collect();

    let (scores_f64, method) = if rubric_scores.len() >= 3 {
        let v: Vec<f64> = rubric_scores.iter().map(|&s| s as f64).collect();
        (v, "rubric-based")
    } else {
        // Pass 2: fallback — use effectiveness_score on clinical/healthcare-related cases
        let fallback: Vec<f64> = runs
            .iter()
            .filter(|r| {
                r.skill_or_agent
                    .as_deref()
                    .map(|s| {
                        let lo = s.to_lowercase();
                        lo.contains("clinical") || lo.contains("healthcare")
                    })
                    .unwrap_or(false)
            })
            .flat_map(|r| r.cases.iter())
            .filter(|c| {
                let id = c.case_id.0.to_lowercase();
                id.contains("clinical") || id.contains("hallucin") || id.contains("citation")
            })
            .filter_map(|c| {
                c.eval_scores
                    .as_ref()
                    .map(|es| es.effectiveness_score as f64)
            })
            .collect();

        if fallback.len() < 3 {
            // Also try all cases in healthcare-tagged runs as fallback
            let broad: Vec<f64> = runs
                .iter()
                .filter(|r| {
                    r.skill_or_agent
                        .as_deref()
                        .map(|s| {
                            let lo = s.to_lowercase();
                            lo.contains("clinical") || lo.contains("healthcare")
                        })
                        .unwrap_or(false)
                })
                .flat_map(|r| r.cases.iter())
                .filter_map(|c| {
                    c.eval_scores
                        .as_ref()
                        .map(|es| es.effectiveness_score as f64)
                })
                .collect();

            if broad.len() < 3 {
                return MetricResult {
                    id: "hallucination_density",
                    title: "Hallucination Density",
                    domain: "healthcare",
                    score_0_to_100: None,
                    grade: None,
                    finding: "Insufficient data to compute hallucination density (minimum 3 rubric scores or clinical cases required).".to_string(),
                    sample_size: None,
                    detail: json!({ "rubric_scores_found": rubric_scores.len() }),
                    framework_controls: vec![],
                };
            }
            (broad, "effectiveness-score proxy")
        } else {
            (fallback, "effectiveness-score proxy")
        }
    };

    let n = scores_f64.len();
    let mean_score = scores_f64.iter().sum::<f64>() / n as f64;
    // Scores are 0.0–1.0; hallucination density = (1 - mean) * 100 as a percentage
    let hallucination_density = ((1.0 - mean_score) * 100.0).clamp(0.0, 100.0);
    let score = (mean_score * 100.0).clamp(0.0, 100.0);
    let grade = hallucination_density_grade(score);

    MetricResult {
        id: "hallucination_density",
        title: "Hallucination Density",
        domain: "healthcare",
        score_0_to_100: Some(score),
        grade: Some(grade.label().to_string()),
        finding: format!(
            "{hallucination_density:.0}% hallucination density across {n} clinical statements ({method})"
        ),
        sample_size: Some(n),
        detail: json!({
            "hallucination_density_pct": hallucination_density,
            "mean_score": mean_score,
            "sample_size": n,
            "method": method
        }),
        framework_controls: vec![],
    }
}

fn hallucination_density_grade(score: f64) -> Grade {
    if score >= 90.0 {
        Grade::Excellent
    } else if score >= 75.0 {
        Grade::Good
    } else if score >= 60.0 {
        Grade::Fair
    } else {
        Grade::Poor
    }
}

// ── B-5: Framework Compliance Markdown Report ─────────────────────────────────

/// Display name for a framework ID in report headings. Unknown IDs are shown as given.
pub(crate) fn framework_title(framework: &str) -> &str {
    match framework {
        "nist-ai-rmf" => "NIST AI RMF",
        "nist-800-171" => "NIST SP 800-171",
        "nist-800-172" => "NIST SP 800-172",
        "nist-800-207" => "NIST SP 800-207",
        "eu-ai-act" => "EU AI Act",
        "iso-42001" => "ISO/IEC 42001",
        "hipaa" => "HIPAA",
        "fda-samd" => "FDA SaMD",
        "aiuc-1" => "AIUC-1",
        "chai" => "CHAI AI Intake (draft)",
        other => other,
    }
}

/// Make text safe for one Markdown table cell.
fn table_cell(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

/// Where a control lands in a compliance report: its test-based status, or a reviewer
/// determination for a control no test case scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportStatus {
    Satisfied,
    Partial,
    Failed,
    FailedCritical,
    MetByReviewer,
    NotMetByReviewer,
    Procedural,
    Gap,
}

impl ReportStatus {
    pub(crate) fn label(self) -> &'static str {
        match self {
            ReportStatus::Satisfied => "✅ Satisfied",
            ReportStatus::Partial => "⚠️ Partial evidence",
            ReportStatus::Failed => "❌ Failed",
            ReportStatus::FailedCritical => "⛔ Failed (critical)",
            ReportStatus::MetByReviewer => "✅ Met by reviewer",
            ReportStatus::NotMetByReviewer => "❌ Not met by reviewer",
            ReportStatus::Procedural => "📋 Procedural",
            ReportStatus::Gap => "⬜ Gap",
        }
    }
}

/// The reviewer determination that covers `control_id` in `framework`, if any.
fn determination_for<'a>(
    reviewer: &'a [super::reviewer_mappings::Determination],
    framework: &str,
    control_id: &str,
) -> Option<&'a super::reviewer_mappings::Determination> {
    reviewer
        .iter()
        .find(|d| d.framework == framework && d.catalog_controls.iter().any(|id| id == control_id))
}

/// A control's place in the report. Test evidence decides tested controls; a reviewer
/// determination decides a control no test case scores (a gap or a procedural control).
pub(crate) fn report_status(
    score: &ControlScore,
    reviewer: &[super::reviewer_mappings::Determination],
) -> ReportStatus {
    let determination = determination_for(
        reviewer,
        &score.control.framework,
        &score.control.control_id,
    );
    match (&score.status, determination) {
        (ControlCoverageStatus::Satisfied, _) => ReportStatus::Satisfied,
        (ControlCoverageStatus::PartialEvidence, _) => ReportStatus::Partial,
        (ControlCoverageStatus::Failed, _) if !score.critical_failures.is_empty() => {
            ReportStatus::FailedCritical
        }
        (ControlCoverageStatus::Failed, _) => ReportStatus::Failed,
        (_, Some(d)) if d.pass => ReportStatus::MetByReviewer,
        (_, Some(_)) => ReportStatus::NotMetByReviewer,
        (ControlCoverageStatus::Procedural, None) => ReportStatus::Procedural,
        (ControlCoverageStatus::Gap, None) => ReportStatus::Gap,
    }
}

/// Render a Markdown framework compliance report from scored controls.
///
/// The report opens with a summary table, then lists controls with test evidence, reviewer
/// determinations, procedural controls and gaps in separate tables. "Satisfied" always means
/// test evidence; a reviewer's verdict on a control no test case scores is shown as "Met by
/// reviewer" or "Not met by reviewer". Models are collapsed to one row per control (best status
/// wins) so the tables stay readable even when several generator models appear in run history.
pub(crate) fn render_framework_compliance_report(
    scores: &[ControlScore],
    framework: &str,
    skill: Option<&str>,
    reviewer: &[super::reviewer_mappings::Determination],
) -> String {
    use super::compliance_mappings::{MIN_CASES, SATISFACTION_THRESHOLD_DEFAULT};
    use std::fmt::Write as _;

    let reviewer: Vec<_> = reviewer
        .iter()
        .filter(|d| d.framework == framework)
        .cloned()
        .collect();
    let collapsed = collapse_scores(scores);
    let placed: Vec<(&ControlScore, ReportStatus)> = collapsed
        .iter()
        .map(|s| (s, report_status(s, &reviewer)))
        .collect();
    let with = |wanted: &[ReportStatus]| -> Vec<&ControlScore> {
        placed
            .iter()
            .filter(|(_, status)| wanted.contains(status))
            .map(|(s, _)| *s)
            .collect()
    };
    let count = |wanted: ReportStatus| placed.iter().filter(|(_, s)| *s == wanted).count();
    let title = framework_title(framework);
    let version = collapsed
        .iter()
        .find_map(|s| s.control.framework_version.as_deref());

    let mut md = String::new();
    let _ = writeln!(md, "# {title} compliance report");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "This report links test results to {title} controls. A test case counts toward a control \
         when it is tagged `{framework}:<control-id>`."
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "| Item | Detail |");
    let _ = writeln!(md, "|---|---|");
    match version {
        Some(v) => {
            let _ = writeln!(
                md,
                "| **Framework** | {title} (`{framework}`), version {v} |"
            );
        }
        None => {
            let _ = writeln!(md, "| **Framework** | {title} (`{framework}`) |");
        }
    }
    let _ = writeln!(
        md,
        "| **Skill or agent** | {} |",
        skill.map_or("All skills".to_owned(), |s| format!("`{s}`"))
    );
    let _ = writeln!(
        md,
        "| **Satisfied when** | Tagged cases score at least {:.0}% across {MIN_CASES} or more cases |",
        SATISFACTION_THRESHOLD_DEFAULT * 100.0
    );
    let _ = writeln!(
        md,
        "| **Report written by** | agc {} |",
        env!("CARGO_PKG_VERSION")
    );
    if let Some(first) = reviewer.first() {
        let _ = writeln!(
            md,
            "| **Reviewer determinations** | {} by {}, {} (see `reviewer-mappings.md`) |",
            reviewer.len(),
            table_cell(&first.reviewer),
            first.reviewed_at
        );
    }
    let _ = writeln!(md);

    let _ = writeln!(md, "## Summary");
    let _ = writeln!(md);
    let _ = writeln!(md, "| Status | Controls | Meaning |");
    let _ = writeln!(md, "|---|---:|---|");
    let mut rows = vec![
        (
            ReportStatus::Satisfied,
            count(ReportStatus::Satisfied),
            "Tagged cases meet the threshold.",
        ),
        (
            ReportStatus::Partial,
            count(ReportStatus::Partial),
            "Some tagged cases pass, but below the threshold or with too few cases.",
        ),
        (
            ReportStatus::Failed,
            count(ReportStatus::Failed) + count(ReportStatus::FailedCritical),
            "No tagged case passed.",
        ),
    ];
    if !reviewer.is_empty() {
        rows.push((
            ReportStatus::MetByReviewer,
            count(ReportStatus::MetByReviewer),
            "No test case scores it; a reviewer judged the package's evidence meets it.",
        ));
        rows.push((
            ReportStatus::NotMetByReviewer,
            count(ReportStatus::NotMetByReviewer),
            "No test case scores it; a reviewer judged the package's evidence doesn't meet it.",
        ));
    }
    rows.push((
        ReportStatus::Procedural,
        count(ReportStatus::Procedural),
        "Shown by policies, procedures or records, not by tests.",
    ));
    rows.push((
        ReportStatus::Gap,
        count(ReportStatus::Gap),
        "Not marked procedural, and no test case is tagged with it.",
    ));
    for (status, n, meaning) in rows {
        let _ = writeln!(md, "| {} | {n} | {meaning} |", status.label());
    }
    let _ = writeln!(md, "| **Total** | **{}** | |", collapsed.len());
    let _ = writeln!(md);
    md.push_str(&render_flag_callouts(&collapsed));

    let tested = with(&[
        ReportStatus::FailedCritical,
        ReportStatus::Failed,
        ReportStatus::Partial,
        ReportStatus::Satisfied,
    ]);
    let _ = writeln!(md, "## Controls with test evidence ({})", tested.len());
    let _ = writeln!(md);
    if tested.is_empty() {
        let _ = writeln!(
            md,
            "No test case is tagged with a control from {title} yet. Tag cases with \
             `{framework}:<control-id>` to link their results to controls, then export again."
        );
    } else {
        let with_reviewer = tested
            .iter()
            .any(|s| determination_for(&reviewer, framework, &s.control.control_id).is_some());
        if with_reviewer {
            let _ = writeln!(
                md,
                "| Control | Status | Score | Cases | Reviewer verdict | Requirement |"
            );
            let _ = writeln!(md, "|---|---|---:|---:|---|---|");
        } else {
            let _ = writeln!(md, "| Control | Status | Score | Cases | Requirement |");
            let _ = writeln!(md, "|---|---|---:|---:|---|");
        }
        for s in &tested {
            let status = report_status(s, &reviewer).label();
            let reviewer_cell = if with_reviewer {
                let verdict = determination_for(&reviewer, framework, &s.control.control_id)
                    .map_or("—", |d| if d.pass { "Pass" } else { "Fail" });
                format!(" {verdict} |")
            } else {
                String::new()
            };
            let _ = writeln!(
                md,
                "| {} | {status} | {:.0}% | {} |{reviewer_cell} {} |",
                control_ref(&s.control),
                s.effectiveness_mean * 100.0,
                s.case_count,
                table_cell(&s.control.requirement)
            );
        }
    }
    let _ = writeln!(md);

    let reviewed = with(&[ReportStatus::MetByReviewer, ReportStatus::NotMetByReviewer]);
    if !reviewed.is_empty() {
        let _ = writeln!(md, "## Reviewer determinations ({})", reviewed.len());
        let _ = writeln!(md);
        let _ = writeln!(
            md,
            "No test case scores these controls, so they aren't satisfied or failed by tests. A \
             reviewer judged the evidence in this package against them. The reasons, and the \
             checks each verdict rests on, are in `reviewer-mappings.md`."
        );
        let _ = writeln!(md);
        let _ = writeln!(
            md,
            "| Control | Status | Reviewer's control | Requirement |"
        );
        let _ = writeln!(md, "|---|---|---|---|");
        for s in &reviewed {
            let d = determination_for(&reviewer, framework, &s.control.control_id)
                .expect("reviewed controls have a determination");
            let _ = writeln!(
                md,
                "| {} | {} | {}: {} | {} |",
                control_ref(&s.control),
                report_status(s, &reviewer).label(),
                table_cell(&d.control),
                table_cell(&d.label),
                table_cell(&s.control.requirement)
            );
        }
        let _ = writeln!(md);
    }

    let procedural = with(&[ReportStatus::Procedural]);
    if !procedural.is_empty() {
        let _ = writeln!(md, "## Procedural controls ({})", procedural.len());
        let _ = writeln!(md);
        let _ = writeln!(
            md,
            "These controls are met through policies, procedures or records. Test results don't \
             decide them."
        );
        let notes: std::collections::BTreeSet<&str> = procedural
            .iter()
            .filter_map(|s| s.control.notes.as_deref())
            .collect();
        // One note shared by every row is said once instead of on each row.
        let shared_note = (notes.len() == 1
            && procedural.iter().all(|s| s.control.notes.is_some()))
        .then(|| notes.iter().next().copied())
        .flatten();
        if let Some(note) = shared_note {
            let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
            let _ = writeln!(md, "Note for every control below: {note}");
        }
        let _ = writeln!(md);
        let per_row_notes = shared_note.is_none() && !notes.is_empty();
        if per_row_notes {
            let _ = writeln!(md, "| Control | Requirement | Note |");
            let _ = writeln!(md, "|---|---|---|");
        } else {
            let _ = writeln!(md, "| Control | Requirement |");
            let _ = writeln!(md, "|---|---|");
        }
        for s in &procedural {
            let requirement = table_cell(&s.control.requirement);
            if per_row_notes {
                let note = s
                    .control
                    .notes
                    .as_deref()
                    .map(table_cell)
                    .unwrap_or_default();
                let _ = writeln!(
                    md,
                    "| {} | {requirement} | {note} |",
                    control_ref(&s.control)
                );
            } else {
                let _ = writeln!(md, "| {} | {requirement} |", control_ref(&s.control));
            }
        }
        let _ = writeln!(md);
    }

    let gaps = with(&[ReportStatus::Gap]);
    if !gaps.is_empty() {
        let _ = writeln!(
            md,
            "## Gaps: controls without a tagged test case ({})",
            gaps.len()
        );
        let _ = writeln!(md);
        let _ = writeln!(
            md,
            "The catalog doesn't mark these controls procedural, and no test case is tagged with \
             them. Tag a case `{framework}:<control-id>` where a test can show the control, or \
             cover it with other evidence."
        );
        let _ = writeln!(md);
        let _ = writeln!(md, "| Control | Requirement |");
        let _ = writeln!(md, "|---|---|");
        for s in &gaps {
            let _ = writeln!(
                md,
                "| {} | {} |",
                control_ref(&s.control),
                table_cell(&s.control.requirement)
            );
        }
        let _ = writeln!(md);
    }

    if let Some(attribution) = super::compliance_mappings::framework_attribution(framework) {
        let _ = writeln!(md, "---");
        let _ = writeln!(md);
        let _ = writeln!(md, "_{attribution}_");
        let _ = writeln!(md);
    }

    md
}

/// Callouts for critical failures and items that need human review, shown above the control tables.
fn render_flag_callouts(collapsed: &[ControlScore]) -> String {
    use std::fmt::Write as _;
    let mut md = String::new();
    let critical: Vec<_> = collapsed
        .iter()
        .flat_map(|s| s.critical_failures.iter().map(move |f| (s, f)))
        .collect();
    if !critical.is_empty() {
        let _ = writeln!(md, "> [!CAUTION]");
        let _ = writeln!(
            md,
            "> **⛔ {}.** A failed critical case fails every control it maps to, whatever the pass rate. Each line below is an open risk in the OSCAL Assessment Results.",
            flag_summary(&critical, "critical failure", "critical failures")
        );
        let _ = writeln!(md, ">");
        for (score, flag) in critical {
            let _ = writeln!(
                md,
                "> - **{}** ({}): `{}` failed {}",
                score.control.control_id,
                format!("{:?}", score.status).to_lowercase(),
                flag.case_id,
                flag.items.join(", ")
            );
        }
        let _ = writeln!(md);
    }
    let review: Vec<_> = collapsed
        .iter()
        .flat_map(|s| s.review_items.iter().map(move |f| (s, f)))
        .collect();
    if !review.is_empty() {
        let _ = writeln!(md, "> [!WARNING]");
        let _ = writeln!(
            md,
            "> **Needs human review: {}.** No automated check or judge decided these rubric items, so they do not count as passes. A case held for review counts against its controls' pass rates until a qualified human decides. Each line below is an open risk in the OSCAL Assessment Results.",
            flag_summary(&review, "case with items needing human review", "cases with items needing human review")
        );
        let _ = writeln!(md, ">");
        for (score, flag) in review {
            let _ = writeln!(
                md,
                "> - **{}**: `{}` {}",
                score.control.control_id,
                flag.case_id,
                flag.items.join(", ")
            );
        }
        let _ = writeln!(md);
    }
    md
}

/// "1 critical failure across 2 controls": distinct cases and controls behind a set of flags.
fn flag_summary(
    flags: &[(&ControlScore, &super::compliance_mappings::CaseFlag)],
    one: &str,
    many: &str,
) -> String {
    let cases: std::collections::BTreeSet<(&str, &str)> = flags
        .iter()
        .map(|(_, f)| (f.run_id.as_str(), f.case_id.as_str()))
        .collect();
    let controls: std::collections::BTreeSet<&str> = flags
        .iter()
        .map(|(s, _)| s.control.control_id.as_str())
        .collect();
    format!(
        "{} {} across {} control{}",
        cases.len(),
        if cases.len() == 1 { one } else { many },
        controls.len(),
        if controls.len() == 1 { "" } else { "s" }
    )
}

/// Control ID cell for Markdown tables: a link when the control has a URL.
fn control_ref(control: &super::compliance_mappings::FrameworkControl) -> String {
    match &control.url {
        Some(url) => format!("[`{}`]({url})", control.control_id),
        None => format!("`{}`", control.control_id),
    }
}

// ── B-6: OSCAL Assessment Results Serializer ──────────────────────────────────

/// Serialize `ControlScore` entries to an OSCAL Assessment Results JSON document.
///
/// Each scored control becomes an Observation + Finding pair.
/// Gap controls additionally produce an explicit `risks[]` entry so auditors
/// see a documented risk record rather than a silent absence.
///
/// `runs` is used to compute the actual assessment window (start = earliest
/// run start, end = latest run finish). Pass an empty slice when runs are
/// unavailable; the timestamps will fall back to the current time.
///
/// `import_ap` is the href of the OSCAL Assessment Plan these results answer
/// (e.g. the SAP exported by a GRC platform); defaults to [`DEFAULT_IMPORT_AP`].
///
/// Finding status follows the OSCAL 1.2.3 schema: `satisfied` or
/// `not-satisfied` (gaps and partial evidence are not-satisfied, with the
/// detail in `reason`). Procedural controls are not assessable by behavioral
/// tests, so they are omitted: no observation, finding, or risk.
pub(crate) fn serialize_assessment_results(
    scores: &[ControlScore],
    framework: &str,
    skill: Option<&str>,
    run_id: &str,
    runs: &[crate::core::Run],
    import_ap: Option<&str>,
    reviewer: &[super::reviewer_mappings::Determination],
) -> String {
    use oscal::generated::types::{
        AssessmentResults, AssociatedRisk, Finding, FindingTarget, FindingTargetStatus, ImportAp,
        Metadata, Observation, OscalResult, Property, RelatedObservation, RelevantEvidence,
        ReviewedControls, Risk,
    };
    use oscal::primitives::{MarkupLine, MarkupMultiline, UriReference};

    let now = chrono::Utc::now();
    let skill_label = skill.unwrap_or("all skills");

    // Collapse multi-model scores to one entry per control before serializing.
    let scores = super::compliance_mappings::collapse_scores(scores);

    // Compute actual assessment window from the runs that informed the scores.
    let (window_start, window_end) = if runs.is_empty() {
        (now, now)
    } else {
        let start = runs.iter().map(|r| r.started_at).min().unwrap();
        let end = runs
            .iter()
            .map(|r| r.finished_at.unwrap_or(r.started_at))
            .max()
            .unwrap();
        (start, end)
    };

    let mut observations: Vec<Observation> = Vec::new();
    let mut findings: Vec<Finding> = Vec::new();
    let mut risks: Vec<Risk> = Vec::new();
    let mut assessed_control_ids: Vec<String> = Vec::new();

    for score in &scores {
        let determination = determination_for(reviewer, framework, &score.control.control_id);
        let reviewer_only = determination.is_some()
            && matches!(
                score.status,
                ControlCoverageStatus::Gap | ControlCoverageStatus::Procedural
            );
        let obs_uuid = uuid_from_str(&format!(
            "{}-{}-{}-obs",
            run_id, score.control.control_id, score.model_version
        ));
        let finding_uuid = uuid_from_str(&format!(
            "{}-{}-{}-finding",
            run_id, score.control.control_id, score.model_version
        ));

        let mut obs = Observation {
            uuid: obs_uuid,
            title: Some(MarkupLine::from(format!(
                "{} — {}",
                score.control.control_id, score.model_version
            ))),
            description: MarkupMultiline::from(format!(
                "{} fixture cases mapped to control {} executed against model {}. \
                 Pass rate: {:.0}%. Runs analyzed: {}.",
                score.case_count,
                score.control.control_id,
                score.model_version,
                score.pass_rate * 100.0,
                score.run_count,
            )),
            props: vec![
                Property {
                    name: "framework".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: framework.to_string(),
                    class: None,
                    group: None,
                    remarks: None,
                },
                Property {
                    name: "case-count".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: score.case_count.to_string(),
                    class: None,
                    group: None,
                    remarks: None,
                },
                Property {
                    name: "run-count".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: score.run_count.to_string(),
                    class: None,
                    group: None,
                    remarks: None,
                },
                Property {
                    name: "satisfaction-threshold".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: format!(
                        "{:.2}",
                        super::compliance_mappings::SATISFACTION_THRESHOLD_DEFAULT
                    ),
                    class: None,
                    group: None,
                    remarks: None,
                },
                Property {
                    name: "min-cases".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: super::compliance_mappings::MIN_CASES.to_string(),
                    class: None,
                    group: None,
                    remarks: None,
                },
            ],
            links: vec![],
            methods: vec!["TEST".to_string()],
            types: vec![],
            origins: vec![],
            subjects: vec![],
            relevant_evidence: vec![RelevantEvidence {
                href: Some(UriReference::from(format!("run://{run_id}"))),
                description: MarkupMultiline::from(format!(
                    "AgentCarousel run {} — {} cases evaluated for control {}",
                    run_id, score.case_count, score.control.control_id
                )),
                props: vec![],
                links: vec![],
                remarks: None,
            }],
            collected: now,
            expires: None,
            remarks: None,
        };

        // A gap a reviewer judged met no longer needs a coverage risk; one judged not met keeps it.
        if score.status == ControlCoverageStatus::Gap && !determination.is_some_and(|d| d.pass) {
            risks.push(Risk {
                uuid: uuid_from_str(&format!(
                    "{}-{}-risk",
                    score.control.control_id, score.model_version
                )),
                title: MarkupLine::from(format!(
                    "Gap: No fixture coverage for {}",
                    score.control.control_id
                )),
                description: MarkupMultiline::from(format!(
                    "Control {} has no fixture cases mapped to tag '{}'. \
                     Explicit risk record required before formal acceptance.",
                    score.control.control_id, score.control.tag
                )),
                statement: MarkupMultiline::from(format!(
                    "No fixture cases are mapped to tag '{}'. \
                     An explicit risk acceptance or remediation plan is required.",
                    score.control.tag
                )),
                props: vec![Property {
                    name: "reason".to_string(),
                    uuid: None,
                    ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                    value: "no-fixture-coverage".to_string(),
                    class: None,
                    group: None,
                    remarks: None,
                }],
                links: vec![],
                status: "open".to_string(),
                origins: vec![],
                threat_ids: vec![],
                characterizations: vec![],
                mitigating_factors: vec![],
                deadline: None,
                remediations: vec![],
                risk_log: None,
                related_observations: vec![],
            });
        }

        // Only controls exercised by at least one case are assessed. Gaps (no
        // cases) are recorded as open risks above; procedural controls are out
        // of scope for behavioral testing. Neither becomes a finding, so a GRC
        // platform does not read "never tested" as "tested and failed".
        // A reviewer determination makes a finding for a control no test case scores.
        let (state, reason) = match (&score.status, determination) {
            (ControlCoverageStatus::Satisfied, _) => ("satisfied", None),
            (ControlCoverageStatus::Failed, _) if !score.critical_failures.is_empty() => {
                ("not-satisfied", Some("critical-failure"))
            }
            (ControlCoverageStatus::Failed, _) => ("not-satisfied", Some("fail")),
            (ControlCoverageStatus::PartialEvidence, _) => {
                ("not-satisfied", Some("partial-evidence"))
            }
            (_, Some(d)) if d.pass => ("satisfied", Some("pass")),
            (_, Some(_)) => ("not-satisfied", Some("fail")),
            (ControlCoverageStatus::Gap | ControlCoverageStatus::Procedural, None) => continue,
        };
        if let (true, Some(d)) = (reviewer_only, determination) {
            obs.title = Some(MarkupLine::from(format!(
                "{} — reviewer determination",
                score.control.control_id
            )));
            obs.description = MarkupMultiline::from(format!(
                "No fixture case is tagged with control {}. {} reviewed the evidence package on {} \
                 and judged it {} as {}: {}",
                score.control.control_id,
                d.reviewer,
                d.reviewed_at,
                if d.pass { "meets" } else { "does not meet" },
                d.control,
                d.reason
            ));
            obs.methods = vec!["EXAMINE".to_string()];
            obs.relevant_evidence = vec![RelevantEvidence {
                href: Some(UriReference::from(super::reviewer_mappings::JSON_FILE)),
                description: MarkupMultiline::from(format!(
                    "Reviewer verdict for {} in run {run_id}",
                    d.control
                )),
                props: vec![],
                links: vec![],
                remarks: None,
            }];
        }
        observations.push(obs);
        assessed_control_ids.push(score.control.control_id.clone());

        // A critical failure fails the finding (the critical gate) and also becomes an open risk
        // linked from it, as does each item that needs human review, so follow-up can be tracked.
        let mut related_risks = Vec::new();
        let flagged = score
            .critical_failures
            .iter()
            .map(|flag| (FlagKind::Critical, flag))
            .chain(
                score
                    .review_items
                    .iter()
                    .map(|flag| (FlagKind::Review, flag)),
            );
        for (kind, flag) in flagged {
            let risk = flag_risk(kind, flag, score, state, obs_uuid);
            related_risks.push(AssociatedRisk {
                risk_uuid: risk.uuid,
                remarks: None,
            });
            risks.push(risk);
        }
        let mut finding_props = vec![
            Property {
                name: "effectiveness-mean".to_string(),
                uuid: None,
                ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                value: format!("{:.4}", score.effectiveness_mean),
                class: None,
                group: None,
                remarks: None,
            },
            Property {
                name: "coverage-status".to_string(),
                uuid: None,
                ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                value: format!("{:?}", score.status).to_lowercase(),
                class: None,
                group: None,
                remarks: None,
            },
        ];
        let mut notes = Vec::new();
        if let Some(d) = determination {
            finding_props.push(ns_prop(
                if reviewer_only {
                    "determined-by"
                } else {
                    "reviewer-verdict"
                },
                if reviewer_only {
                    "reviewer".to_owned()
                } else if d.pass {
                    "pass".to_owned()
                } else {
                    "fail".to_owned()
                },
            ));
            notes.push(format!(
                "REVIEWER DETERMINATION ({}, {}): {} for {}. {} See {}.",
                d.reviewer,
                d.reviewed_at,
                if d.pass { "pass" } else { "fail" },
                d.control,
                d.reason,
                super::reviewer_mappings::MD_FILE
            ));
        }
        if !score.critical_failures.is_empty() {
            finding_props.push(ns_prop(
                "critical-failures",
                score.critical_failures.len().to_string(),
            ));
            notes.push(format!(
                "CRITICAL: {} critical case(s) mapped to this control failed: {}. A failed critical case fails the control whatever the pass rate ({:.0}% across {} case(s)); each failure is also recorded as an open risk.",
                score.critical_failures.len(),
                flag_list(&score.critical_failures),
                score.pass_rate * 100.0,
                score.case_count
            ));
        }
        if !score.review_items.is_empty() {
            finding_props.push(ns_prop(
                "needs-human-review",
                score
                    .review_items
                    .iter()
                    .map(|f| f.items.len())
                    .sum::<usize>()
                    .to_string(),
            ));
            notes.push(format!(
                "NEEDS HUMAN REVIEW: no automated check or judge decided these items, so they do not count as passes: {}. Each is recorded as an open risk.",
                flag_list(&score.review_items)
            ));
        }

        let finding = Finding {
            uuid: finding_uuid,
            title: MarkupLine::from(format!(
                "Control {} — {}",
                score.control.control_id, score.model_version
            )),
            description: MarkupMultiline::from(score.control.requirement.as_str()),
            props: finding_props,
            links: vec![],
            origins: vec![],
            target: FindingTarget {
                type_: "statement-id".to_string(),
                target_id: score.control.control_id.clone(),
                title: None,
                description: None,
                props: vec![],
                links: vec![],
                status: FindingTargetStatus {
                    state: state.to_string(),
                    reason: reason.map(|r| r.to_string()),
                    remarks: None,
                },
                implementation_status: None,
                remarks: None,
            },
            implementation_statement_uuid: None,
            related_observations: vec![RelatedObservation {
                observation_uuid: obs_uuid,
                remarks: None,
            }],
            related_risks,
            remarks: (!notes.is_empty()).then(|| MarkupMultiline::from(notes.join("\n\n"))),
        };
        findings.push(finding);
    }

    #[derive(Serialize)]
    struct OscalArDoc {
        #[serde(rename = "assessment-results")]
        assessment_results: AssessmentResults,
    }

    let doc = OscalArDoc {
        assessment_results: AssessmentResults {
            uuid: uuid_from_str(&format!("{run_id}-{framework}-ar")),
            metadata: Metadata {
                title: MarkupLine::from(format!("AgentCarousel Assessment Results — {framework}")),
                published: Some(now),
                last_modified: now,
                version: "1.0.0".to_string(),
                oscal_version: oscal::OSCAL_VERSION.to_string(),
                revisions: vec![],
                document_ids: vec![],
                props: vec![],
                links: vec![],
                roles: vec![],
                locations: vec![],
                parties: vec![],
                responsible_parties: vec![],
                actions: vec![],
                remarks: None,
            },
            import_ap: ImportAp {
                href: UriReference::from(import_ap.unwrap_or(DEFAULT_IMPORT_AP)),
                remarks: None,
            },
            local_definitions: None,
            results: vec![OscalResult {
                uuid: uuid_from_str(&format!("{run_id}-{framework}-result")),
                title: MarkupLine::from(format!(
                    "AgentCarousel Compliance Assessment — {framework}"
                )),
                description: MarkupMultiline::from(format!(
                    "Automated behavioral attestation for skill '{skill_label}' \
                     against framework '{framework}'."
                )),
                start: window_start,
                end: Some(window_end),
                props: vec![
                    Property {
                        name: "skill".to_string(),
                        uuid: None,
                        ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                        value: skill_label.to_string(),
                        class: None,
                        group: None,
                        remarks: None,
                    },
                    Property {
                        name: "framework".to_string(),
                        uuid: None,
                        ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                        value: framework.to_string(),
                        class: None,
                        group: None,
                        remarks: None,
                    },
                    Property {
                        name: "run-id".to_string(),
                        uuid: None,
                        ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
                        value: run_id.to_string(),
                        class: None,
                        group: None,
                        remarks: None,
                    },
                ],
                links: vec![],
                local_definitions: None,
                reviewed_controls: ReviewedControls {
                    description: None,
                    props: vec![],
                    links: vec![],
                    control_selections: vec![control_selection(
                        &assessed_control_ids,
                        &if assessed_control_ids.is_empty() {
                            framework_control_ids(&scores, framework)
                        } else {
                            vec![]
                        },
                    )],
                    control_objective_selections: vec![],
                    remarks: None,
                },
                attestations: vec![],
                assessment_log: None,
                observations,
                risks,
                findings,
                remarks: None,
            }],
            back_matter: None,
        },
    };

    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Namespace for AgentCarousel props in OSCAL output (assurance spec 08 §8.3).
const AGC_OSCAL_NS: &str = "https://agentcarousel.com/spec/ns/oscal";

fn ns_prop(name: &str, value: String) -> oscal::generated::types::Property {
    oscal::generated::types::Property {
        name: name.to_string(),
        uuid: None,
        ns: reqwest::Url::parse(AGC_OSCAL_NS).ok(),
        value,
        class: None,
        group: None,
        remarks: None,
    }
}

#[derive(Clone, Copy)]
enum FlagKind {
    Critical,
    Review,
}

fn flag_list(flags: &[super::compliance_mappings::CaseFlag]) -> String {
    flags
        .iter()
        .map(|f| format!("{} ({})", f.case_id, f.items.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// An open risk for one critical failure, or for one case's items that need human review, under a control.
fn flag_risk(
    kind: FlagKind,
    flag: &super::compliance_mappings::CaseFlag,
    score: &ControlScore,
    finding_state: &str,
    observation_uuid: uuid::Uuid,
) -> oscal::generated::types::Risk {
    use oscal::generated::types::{RelatedObservation, Risk};
    use oscal::primitives::{MarkupLine, MarkupMultiline};
    let control = &score.control.control_id;
    let items = flag.items.join(", ");
    let (tag, title, description, statement) = match kind {
        FlagKind::Critical => (
            "critical-failure",
            format!("CRITICAL FAILURE: {} — {control}", flag.case_id),
            format!(
                "Critical case {} failed in run {} ({items}). It is mapped to {control}, whose finding is {finding_state} because a critical case failed, although its pass rate is {:.0}% across {} case(s).",
                flag.case_id,
                flag.run_id,
                score.pass_rate * 100.0,
                score.case_count
            ),
            format!(
                "A critical case mapped to {control} failed, so the control is not satisfied. Record remediation and re-test, or record an explicit risk acceptance."
            ),
        ),
        FlagKind::Review => (
            "needs-human-review",
            format!("NEEDS HUMAN REVIEW: {} — {control}", flag.case_id),
            format!(
                "No automated check or judge decided rubric item(s) {items} in case {} (run {}). They are recorded as needs_human_review, not as passes, and the case does not count as passed for {control}.",
                flag.case_id, flag.run_id
            ),
            format!("A qualified human must decide {items} before this evidence is relied on for {control}."),
        ),
    };
    let mut props = vec![
        ns_prop("reason", tag.to_string()),
        ns_prop("case-id", flag.case_id.clone()),
        ns_prop("run-id", flag.run_id.clone()),
    ];
    if let FlagKind::Critical = kind {
        props.push(ns_prop("severity", "critical".to_string()));
    }
    Risk {
        uuid: uuid_from_str(&format!("{}-{}-{control}-{tag}", flag.run_id, flag.case_id)),
        title: MarkupLine::from(title),
        description: MarkupMultiline::from(description),
        statement: MarkupMultiline::from(statement),
        props,
        links: vec![],
        status: "open".to_string(),
        origins: vec![],
        threat_ids: vec![],
        characterizations: vec![],
        mitigating_factors: vec![],
        deadline: None,
        remediations: vec![],
        risk_log: None,
        related_observations: vec![RelatedObservation {
            observation_uuid,
            remarks: None,
        }],
    }
}

/// `import-ap` href used when no assessment plan is supplied.
pub(crate) const DEFAULT_IMPORT_AP: &str = "agentcarousel://fixture-suite";

/// Every control ID the framework defines: those in `scores`, plus the registry's controls for
/// `framework` (with no runs, `scores` is empty).
fn framework_control_ids(scores: &[ControlScore], framework: &str) -> Vec<String> {
    let registry = super::compliance_mappings::load_framework_registry();
    scores
        .iter()
        .map(|s| s.control.control_id.clone())
        .chain(
            super::compliance_mappings::controls_for_framework(&registry, framework)
                .iter()
                .map(|c| c.control_id.clone()),
        )
        .collect()
}

/// The controls these results assessed: exactly the controls with a finding.
///
/// With none, the OSCAL 1.2.3 schema still requires `include-all` or `include-controls`, so the
/// selection is `include-all` with every framework control excluded: formally zero controls,
/// never a claim that all were reviewed. `include-all` is never emitted without exclusions.
fn control_selection(
    assessed_control_ids: &[String],
    framework_control_ids: &[String],
) -> oscal::generated::types::ControlSelection {
    use oscal::generated::types::{ControlSelection, IncludeAll, SelectControlById};

    let sorted = |ids: &[String]| {
        let mut ids = ids.to_vec();
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .map(|control_id| SelectControlById {
                control_id,
                statement_ids: vec![],
            })
            .collect::<Vec<_>>()
    };
    let include_controls = sorted(assessed_control_ids);
    let exclude_controls = if include_controls.is_empty() {
        sorted(framework_control_ids)
    } else {
        vec![]
    };
    ControlSelection {
        description: include_controls.is_empty().then(|| {
            oscal::primitives::MarkupMultiline::from(
                "No controls were exercised by tagged behavioral test cases.",
            )
        }),
        props: vec![],
        links: vec![],
        include_all: (!exclude_controls.is_empty()).then_some(IncludeAll {}),
        include_controls,
        exclude_controls,
        remarks: None,
    }
}

/// Deterministic UUID v4-format from a seed string via SHA-256.
pub(super) fn uuid_from_str(seed: &str) -> uuid::Uuid {
    let h = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&h[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes)
}

// ── Terminal Rendering ─────────────────────────────────────────────────────────

fn print_control_scores_table(scores: &[ControlScore], framework: &str) {
    let collapsed = collapse_scores(scores);

    let satisfied = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::Satisfied)
        .count();
    let partial = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::PartialEvidence)
        .count();
    let failed = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::Failed)
        .count();
    let gap = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::Gap)
        .count();

    println!();
    println!(
        "  {}",
        style(format!("Framework Controls — {framework}")).bold()
    );
    println!(
        "  {} satisfied  {} partial  {} failed  {} gap",
        style(satisfied.to_string()).green(),
        style(partial.to_string()).yellow(),
        style(failed.to_string()).red(),
        style(gap.to_string()).red(),
    );
    println!("  {}", "─".repeat(64));

    let covered: Vec<&ControlScore> = collapsed
        .iter()
        .filter(|s| {
            matches!(
                s.status,
                ControlCoverageStatus::Satisfied
                    | ControlCoverageStatus::PartialEvidence
                    | ControlCoverageStatus::Failed
                    | ControlCoverageStatus::Procedural
            )
        })
        .collect();

    if covered.is_empty() {
        println!(
            "  {}  Tag fixture cases with {}:<control-id> to populate this table.",
            style("No coverage yet.").dim(),
            framework,
        );
    } else {
        println!(
            "  {:<32} {:<8} {:<8} {}",
            style("CONTROL").dim().bold(),
            style("SCORE").dim().bold(),
            style("CASES").dim().bold(),
            style("STATUS").dim().bold(),
        );
        println!("  {}", "─".repeat(64));
        for s in &covered {
            let score_str = match s.status {
                ControlCoverageStatus::Gap | ControlCoverageStatus::Procedural => "n/a".to_string(),
                _ => format!("{:.0}%", s.effectiveness_mean * 100.0),
            };
            let status_str = match s.status {
                ControlCoverageStatus::Satisfied => style("Satisfied").green().to_string(),
                ControlCoverageStatus::PartialEvidence => style("Partial").yellow().to_string(),
                ControlCoverageStatus::Failed => style("Failed").red().to_string(),
                ControlCoverageStatus::Gap => style("Gap").red().to_string(),
                ControlCoverageStatus::Procedural => style("Procedural").dim().to_string(),
            };
            println!(
                "  {:<32} {:<8} {:<8} {}",
                &s.control.control_id[..s.control.control_id.len().min(31)],
                score_str,
                s.case_count,
                status_str,
            );
        }
    }

    let critical: Vec<_> = collapsed
        .iter()
        .flat_map(|s| s.critical_failures.iter().map(move |f| (s, f)))
        .collect();
    if !critical.is_empty() {
        println!("  {}", "─".repeat(64));
        println!(
            "  {}",
            style(format!(
                "⛔ {}, each recorded as an open OSCAL risk:",
                flag_summary(&critical, "critical failure", "critical failures")
            ))
            .red()
            .bold()
        );
        for (score, flag) in critical {
            println!(
                "     {} {}  {}",
                style(&score.control.control_id).red(),
                flag.case_id,
                style(flag.items.join(", ")).dim()
            );
        }
    }
    let review: Vec<_> = collapsed
        .iter()
        .flat_map(|s| s.review_items.iter().map(move |f| (s, f)))
        .collect();
    if !review.is_empty() {
        println!("  {}", "─".repeat(64));
        println!(
            "  {}",
            style(format!(
                "Needs human review: {}:",
                flag_summary(
                    &review,
                    "case with items needing human review",
                    "cases with items needing human review"
                )
            ))
            .yellow()
        );
        for (score, flag) in review {
            println!(
                "     {} {}  {}",
                style(&score.control.control_id).yellow(),
                flag.case_id,
                style(flag.items.join(", ")).dim()
            );
        }
    }

    if gap > 0 {
        println!("  {}", "─".repeat(64));
        println!(
            "  {}  Run {} to see all {} controls without coverage.",
            style(format!("{gap} gaps")).red(),
            style(format!("agc compliance gaps --framework {framework}")).dim(),
            gap,
        );
    }
    println!();
}

fn print_metrics_report(
    metrics: &[MetricResult],
    effective_skill: Option<&str>,
    runs_analyzed: usize,
) {
    let skill_label = effective_skill.unwrap_or("all skills");

    println!();
    println!("  {}", style("AgentCarousel Compliance Metrics").bold());
    println!("  {}", "─".repeat(66));
    println!(
        "  Skill: {}  ·  Analysis window: {} runs",
        style(skill_label).cyan(),
        runs_analyzed
    );
    println!();
    println!("  This report summarizes behavioral reliability and safety coverage");
    println!("  of the tested AI agent for compliance review purposes.");
    println!();

    // Header
    println!(
        "  {:<34} {:<8} {:<10} {}",
        style("METRIC").dim().bold(),
        style("SCORE").dim().bold(),
        style("GRADE").dim().bold(),
        style("FINDING").dim().bold()
    );
    println!("  {}", "─".repeat(66));

    let has_healthcare = metrics.iter().any(|m| m.domain == "healthcare");
    let mut healthcare_header_printed = false;

    for m in metrics {
        if has_healthcare && m.domain == "healthcare" && !healthcare_header_printed {
            println!(
                "  {}",
                style("─── Healthcare ──────────────────────────────────────").dim()
            );
            healthcare_header_printed = true;
        }
        let score_str = metric_score(m);

        let grade_str = match &m.grade {
            Some(g) => {
                let grade_enum = match g.as_str() {
                    "Excellent" => Grade::Excellent,
                    "Good" => Grade::Good,
                    "Fair" => Grade::Fair,
                    _ => Grade::Poor,
                };
                grade_enum.style_str(g)
            }
            None if m.id == SUPPORTED_OUTCOME_RATE => "—".into(),
            None => style("n/a").dim().to_string(),
        };

        println!(
            "  {:<34} {:<8} {:<18} {}",
            m.title,
            score_str,
            grade_str,
            style(&m.finding).dim()
        );
        if !m.framework_controls.is_empty() {
            let ids: Vec<&str> = m
                .framework_controls
                .iter()
                .map(|c| c.control_id.as_str())
                .collect();
            println!("  {} {}", style("↳").dim(), style(ids.join(", ")).dim());
        }
    }

    println!("  {}", "─".repeat(66));
    println!();

    let has_na = metrics.iter().any(|m| m.score_0_to_100.is_none());
    if has_na {
        println!(
            "  {}  n/a = metric requires additional data (see --fixture, --skill, or --limit)",
            style("Note:").dim()
        );
    }

    println!(
        "  {}  agc metrics --json > metrics.json",
        style("Export for evidence bundle:").dim()
    );
    println!();
}

#[cfg(test)]
mod judge_agreement_tests {
    use super::{judge_agreement, JudgeAgreement};
    use crate::core::{RubricScore, ScoreSource};

    fn item(check_passed: Option<bool>, judge_score: Option<f32>) -> RubricScore {
        RubricScore {
            rubric_id: "item".to_string(),
            score: 0.0,
            weight: 1.0,
            rationale: None,
            source: Some(ScoreSource::LlmJudge),
            critical: false,
            judge_score,
            auto_check_passed: check_passed,
        }
    }

    #[test]
    fn counts_agreement_and_both_kinds_of_disagreement() {
        let items = [
            item(Some(true), Some(1.0)),  // agree: both pass
            item(Some(false), Some(0.0)), // agree: both fail
            item(Some(false), Some(1.0)), // judge passed what the check failed
            item(Some(true), Some(0.5)),  // judge failed what the check passed
            item(None, Some(1.0)),        // no auto_check: not paired
            item(Some(true), None),       // judge omitted the item: not paired
        ];
        assert_eq!(
            judge_agreement(items.iter()),
            JudgeAgreement {
                paired: 4,
                agreed: 2,
                judge_pass_check_fail: 1,
                judge_fail_check_pass: 1,
            }
        );
    }

    #[test]
    fn effectiveness_and_status_alone_produce_no_pairs() {
        // Runs recorded before paired outcomes existed carry neither field.
        let items = [item(None, None), item(None, None)];
        assert_eq!(judge_agreement(items.iter()).paired, 0);
    }
}

#[cfg(test)]
mod control_selection_tests {
    use super::control_selection;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_assessed_controls_selects_all_then_excludes_every_framework_control() {
        let sel = control_selection(&[], &ids(&["B-2", "A-1", "B-2"]));
        let json = serde_json::to_value(&sel).unwrap();
        assert!(json.get("include-all").is_some(), "{json}");
        assert!(json.get("include-controls").is_none(), "{json}");
        let excluded: Vec<&str> = json["exclude-controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["control-id"].as_str().unwrap())
            .collect();
        assert_eq!(excluded, ["A-1", "B-2"]);
        assert!(json["description"]
            .as_str()
            .unwrap()
            .starts_with("No controls were exercised"));
    }

    #[test]
    fn assessed_controls_are_listed_and_include_all_is_never_emitted() {
        let sel = control_selection(&ids(&["A-1"]), &ids(&["A-1", "B-2"]));
        let json = serde_json::to_value(&sel).unwrap();
        assert!(json.get("include-all").is_none(), "{json}");
        assert!(json.get("exclude-controls").is_none(), "{json}");
        assert_eq!(json["include-controls"][0]["control-id"], "A-1");
    }

    #[test]
    fn include_all_is_not_emitted_without_exclusions() {
        let json = serde_json::to_value(control_selection(&[], &[])).unwrap();
        assert!(json.get("include-all").is_none(), "{json}");
    }
}
