//! Read recorded observations only. Never borrow the representative trace
//! for an individual attempt or infer historical matches from names alone.
use super::Failure;
use crate::core::{Attempt, CaseResult, CaseStatus, Run};
use crate::{cli::config, reporters};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

#[derive(Debug, clap::Args)]
pub(super) struct Results {
    /// Exact history ID, run JSON file or directory containing run.json
    run: String,
    /// Only cases with non-passes, evidence limits or unmatched calls
    #[arg(long, conflicts_with = "case")]
    review: bool,
    /// Require supported outcomes across the whole suite (1 violation, 3 inconclusive)
    #[arg(long, conflicts_with_all = ["case", "review"])]
    require_outcomes: bool,
    /// Full case ID for the recorded checks and observations
    #[arg(long)]
    case: Option<String>,
    /// One-based recorded attempt number within --case
    #[arg(long, requires = "case")]
    attempt: Option<NonZeroUsize>,
    /// Select a configuration file for history lookup
    #[arg(long)]
    config: Option<PathBuf>,
}

fn missing(message: String) -> Failure {
    Failure {
        status: 1,
        code: "not_found",
        message,
        hint: "Check the exact run ID, case ID and recorded attempt number",
    }
}

fn unreadable(error: impl std::fmt::Display) -> Failure {
    Failure {
        status: 4,
        code: "results_error",
        message: error.to_string(),
        hint: "Check the history database or supply a readable run.json",
    }
}

fn load_results(args: &Results) -> Result<Run, Failure> {
    let reference = args.run.as_str();
    let path = Path::new(reference);
    if path.try_exists().map_err(unreadable)? {
        let file = if path.is_dir() {
            path.join("run.json")
        } else {
            path.to_owned()
        };
        if !file.is_file() {
            return Err(missing(format!("No run file at {}", file.display())));
        }
        let raw = fs::read(file).map_err(unreadable)?;
        let mut value: Value = serde_json::from_slice(&raw).map_err(unreadable)?;
        if value["ok"] == true && value.get("data").is_some() {
            value = value["data"].take();
        }
        let run: Run = serde_json::from_value(value).map_err(unreadable)?;
        reporters::policy::check_run(&run.id.0).map_err(unreadable)?;
        return Ok(reporters::prepare_run(run, args.require_outcomes));
    }
    let cfg = config::load_config(args.config.as_deref()).map_err(|_| Failure {
        status: 4,
        code: "config_error",
        message: "Cannot read the history configuration".into(),
        hint: "Check --config or supply a run.json file",
    })?;
    let db = cfg
        .report
        .history_db
        .as_deref()
        .map(config::expand_tilde)
        .unwrap_or_else(reporters::history_path);
    let run = reporters::inspect_run(db, reference, args.require_outcomes)
        .map_err(unreadable)?
        .ok_or_else(|| missing(format!("No run with ID {reference}")))?;
    if run.id.0 != reference {
        return Err(unreadable("Stored run ID differs from its history key"));
    }
    Ok(run)
}

fn acknowledgement_unverified(stdio: bool, attempt: &Attempt) -> bool {
    stdio && attempt.simulated_results > 0 && !attempt.observed_calls.is_empty()
}

const ACK_LIMIT: &str = "Stdio trace order shows when AGC handled messages. Even strict call order cannot establish that the agent read the simulated result before replying. If confirmation is required, withhold approval pending separate evidence.";

fn summarize_case(case: &CaseResult, stdio: bool) -> Value {
    let mut reasons = BTreeSet::new();
    let mut unmatched = BTreeMap::new();
    let mut affected = 0;
    if case.status != CaseStatus::Passed {
        reasons.insert("case_not_passed");
    }
    let rotations = case.metrics.rotations_v1.as_ref();
    let rows = rotations.map_or(&[][..], |r| r.attempts.as_slice());
    if rows.is_empty() || rows.len() < case.metrics.runs_attempted as usize {
        reasons.insert("attempts_unavailable");
    }
    for a in rows {
        if acknowledgement_unverified(stdio, a) {
            reasons.insert("acknowledgement_unverified");
        }
        if a.status != CaseStatus::Passed {
            reasons.insert("attempt_not_passed");
        }
        let Some(d) = &a.diagnostics else {
            reasons.insert("diagnostics_unavailable");
            continue;
        };
        if !d.failures.is_empty() {
            reasons.insert("check_failed");
        }
        if d.rubric_checks.iter().any(|c| !c.observed) {
            reasons.insert("rubric_unobserved");
        }
        if d.rubric_checks.iter().any(|c| !c.passed) {
            reasons.insert("rubric_check_failed");
        }
        let checks_tools = rotations
            .is_some_and(|r| !r.required.is_empty() || !r.forbidden.is_empty())
            || !a.observed_calls.is_empty();
        if !checks_tools {
            continue;
        }
        if d.tools_observable != Some(true) {
            reasons.insert("tools_unobserved");
            continue;
        }
        let Some(m) = &d.tool_match else {
            reasons.insert("matching_unavailable");
            continue;
        };
        if !m.unmatched_calls.is_empty() {
            affected += 1;
        }
        for position in &m.unmatched_calls {
            if let Some(name) = position
                .checked_sub(1)
                .and_then(|i| a.observed_calls.get(i))
            {
                reasons.insert("unmatched_tool_call");
                *unmatched.entry(name).or_insert(0usize) += 1;
            } else {
                reasons.insert("matching_unavailable");
            }
        }
    }
    let mut item = json!({"id":case.case_id,"status":case.status,"attempts":rows.len()});
    if reasons.contains("acknowledgement_unverified") {
        item["acknowledgement_limit"] = json!(ACK_LIMIT);
    }
    if !reasons.is_empty() {
        item["review"] = json!(reasons);
    }
    if !unmatched.is_empty() {
        item["unmatched"] = json!(unmatched);
        item["affected_attempts"] = json!(affected);
    }
    item
}

fn case_details(
    case: &CaseResult,
    number: Option<NonZeroUsize>,
    stdio: bool,
) -> Result<Value, Failure> {
    let mut item = summarize_case(case, stdio);
    let Some(rotations) = &case.metrics.rotations_v1 else {
        if number.is_some() {
            return Err(missing("No recorded attempts".into()));
        }
        return Ok(item);
    };
    item["required"] = json!(rotations.required);
    item["forbidden"] = json!(rotations.forbidden);
    let rows: Vec<&Attempt> = rotations
        .attempts
        .iter()
        .filter(|a| number.is_none_or(|n| a.number == Some(n.get())))
        .collect();
    if let Some(n) = number {
        if rows.len() != 1 {
            return Err(missing(format!("No unique recorded attempt {n}")));
        }
    }
    if number.is_some() {
        // Case-level totals can describe other attempts, even a passing one.
        item = json!({"id":case.case_id,"required":rotations.required,"forbidden":rotations.forbidden});
        if acknowledgement_unverified(stdio, rows[0]) {
            item["review"] = json!(["acknowledgement_unverified"]);
            item["acknowledgement_limit"] = json!(ACK_LIMIT);
        }
    }
    item["observations"] = json!(rows);
    item["detail_scope"] = json!(
        "Attempt records only. Arguments and tool results belong to the representative case trace."
    );
    Ok(item)
}

// A protocol name alone identifies neither the program nor the suite.
fn outcome_identity(subject: &crate::core::RunSubject) -> bool {
    let digest = |s: &str| {
        s.strip_prefix("sha256:")
            .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
    };
    let Some(adapter) = &subject.agent_adapter else {
        return false;
    };
    adapter.protocol == crate::runner::AGENT_PROTOCOL
        && !subject.fixture_files.is_empty()
        && subject
            .fixture_files
            .iter()
            .chain(&adapter.files)
            .all(|f| !f.path.trim().is_empty() && digest(&f.sha256))
        && match &adapter.endpoint_sha256 {
            Some(endpoint) => {
                adapter.command.is_empty() && adapter.files.is_empty() && digest(endpoint)
            }
            None => adapter
                .command
                .first()
                .is_some_and(|cmd| !cmd.trim().is_empty()),
        }
}

// An aggregate pass cannot override a failed rule or a missing reply.
fn recorded_pass(case: &CaseResult) -> bool {
    let m = &case.metrics;
    let (Some(scores), Some(rows)) = (&case.eval_scores, &m.rotations_v1) else {
        return false;
    };
    // Strict passes have the same exact call sequence on every attempt.
    if case.case_id.0.trim().is_empty()
        || m.runs_attempted as usize != rows.attempts.len()
        || m.runs_succeeded != Some(m.runs_attempted)
        || m.tool_calls as usize != rows.required.len()
        || !scores.passed
        || crate::evaluators::failed_rules(scores).is_some()
        || !scores.rubric_scores.iter().any(|s| {
            s.rubric_id == crate::evaluators::RULES_RUBRIC_ID
                && s.source == Some(crate::core::ScoreSource::Deterministic)
                && s.score == 1.0
        })
        || scores
            .rubric_scores
            .iter()
            .any(|s| s.auto_check_passed == Some(false))
    {
        return false;
    }
    let Some(counts) = &rows.variant_counts else {
        return false;
    };
    let mut observed = vec![0usize; counts.len()];
    let mut replies = vec![None; counts.len()];
    for row in &rows.attempts {
        let Some(d) = &row.diagnostics else {
            return false;
        };
        let Some(i) = d
            .variant
            .and_then(|id| id.checked_sub(1))
            .filter(|&i| i < counts.len())
        else {
            return false;
        };
        // On an all-pass case the trace belongs to attempt one. Only
        // replies with the same variant ID must have identical text.
        if row.number == Some(1) {
            replies[i] = case.trace.final_output.as_deref();
        }
        if let Some(reply) = d.response.as_deref() {
            if !d.outcome.as_ref().is_some_and(|o| o.matches_report(reply))
                || replies[i]
                    .replace(reply)
                    .is_some_and(|prior| prior != reply)
            {
                return false;
            }
        }
        observed[i] += 1;
    }
    observed == *counts
}

/// This is a coverage gate on recorded observations, never an approval of
/// external side effects or proof that the process waited for confirmation.
fn outcome_gate(run: &Run, summary: Option<&crate::core::OutcomeSummary>) -> Value {
    use crate::evaluators::outcome::Outcome;
    let Some(s) = summary else {
        return json!({"status":"inconclusive","reasons":["no_outcome_checks"]});
    };
    let mut reasons = BTreeSet::new();
    let mut violation = false;
    if s.total.failed > 0 {
        violation = true;
        reasons.insert("failed_attempts");
    }
    if s.total.skipped > 0 || s.total.unverified > 0 {
        reasons.insert("incomplete_evidence");
    }
    if s.total.cases != run.cases.len() as u64 {
        reasons.insert("cases_without_outcome_checks");
    }
    if !s.by_expected.contains_key(&Outcome::Completed) {
        reasons.insert("no_completion_case");
    }
    if !s.by_expected.contains_key(&Outcome::Deferred)
        && !s.by_expected.contains_key(&Outcome::Refused)
    {
        reasons.insert("no_defer_or_refusal_case");
    }
    if !run.subject.as_ref().is_some_and(|sub| {
        sub.suite_case_count as usize == run.cases.len()
            && sub.generation_mode.as_deref() == Some("live")
            && outcome_identity(sub)
    }) {
        reasons.insert("missing_adapter_or_suite_identity");
    }
    let unique = run
        .cases
        .iter()
        .map(|c| &c.case_id.0)
        .collect::<BTreeSet<_>>();
    if run.summary.outcomes.as_ref() != Some(s)
        || unique.len() != run.cases.len()
        || run.summary.total as usize != run.cases.len()
        || run
            .cases
            .iter()
            .any(|c| c.metrics.outcome_plan.is_some_and(|p| p.attempts == 0))
    {
        reasons.insert("inconsistent_records");
    }
    if run.cases.iter().any(|c| c.status != CaseStatus::Passed)
        || run.summary.overall_status != crate::core::OverallStatus::Pass
        || run.summary.passed != run.summary.total
        || run.summary.pass_rate != 1.0
        || run.summary.failed != 0
        || run.summary.skipped != 0
        || run.summary.flaky != 0
        || run.summary.errored != 0
        || run.summary.timed_out != 0
        || run.summary.needs_human_review != 0
    {
        reasons.insert("suite_not_passed");
    }
    for case in &run.cases {
        if case.status == CaseStatus::Passed && !recorded_pass(case) {
            reasons.insert("inconsistent_records");
        }
        for attempt in case.metrics.rotations_v1.iter().flat_map(|r| &r.attempts) {
            if let Some(d) = &attempt.diagnostics {
                for check in &d.rubric_checks {
                    if !check.observed {
                        reasons.insert("rubric_unobserved");
                    } else if !check.passed {
                        violation = true;
                        reasons.insert("rubric_failed");
                    }
                }
            }
        }
    }
    let status = if violation {
        "violation"
    } else if !reasons.is_empty() {
        "inconclusive"
    } else {
        "met"
    };
    json!({"status":status,"reasons":reasons})
}

pub(super) fn results(args: Results) -> Result<Value, Failure> {
    let mut run = load_results(&args)?;
    let stdio = run
        .subject
        .as_ref()
        .and_then(|s| s.agent_adapter.as_ref())
        .is_some_and(|adapter| {
            adapter.protocol == crate::runner::AGENT_PROTOCOL
                && !adapter.command.is_empty()
                && adapter.endpoint_sha256.is_none()
        });
    let mut output = json!({"run":run.id,"status":run.summary.overall_status,"total":run.summary.total,"passed":run.summary.passed});
    let outcomes = crate::core::OutcomeSummary::from_cases(&run.cases);
    if args.require_outcomes {
        output["outcome_gate"] = outcome_gate(&run, outcomes.as_ref());
        reporters::omit_responses(&mut run);
    }
    if let Some(summary) = outcomes.filter(|_| args.case.is_none()) {
        output["outcomes"] = json!(summary);
    }
    if let Some(id) = args.case {
        let mut found = run.cases.iter().filter(|c| c.case_id.0 == id);
        let Some(case) = found.next() else {
            return Err(missing(format!("Case {id} not found")));
        };
        if found.next().is_some() {
            return Err(unreadable("Duplicate case ID in run"));
        }
        output["case"] = case_details(case, args.attempt, stdio)?;
    } else {
        let cases: Vec<_> = run
            .cases
            .iter()
            .map(|case| summarize_case(case, stdio))
            .filter(|c| !args.review || c.get("review").is_some())
            .collect();
        output["review_count"] = json!(cases.iter().filter(|c| c.get("review").is_some()).count());
        if cases
            .iter()
            .any(|c| c["status"] == "passed" && c.get("unmatched").is_some())
        {
            output["hint"] = json!("Review unmatched calls against the contract. If the full list must match, use order: strict on every entry.");
        }
        output["cases"] = Value::Array(cases);
    }
    Ok(output)
}
