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
    /// Only cases with non-passes, missing evidence or unmatched calls
    #[arg(long, conflicts_with = "case")]
    review: bool,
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

fn load_results(reference: &str, config_path: Option<&Path>) -> Result<Run, Failure> {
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
        let run = serde_json::from_value(value).map_err(unreadable)?;
        return Ok(reporters::prepare_run(run, false));
    }
    let cfg = config::load_config(config_path).map_err(|_| Failure {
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
    let run = reporters::inspect_run(db, reference)
        .map_err(unreadable)?
        .ok_or_else(|| missing(format!("No run with ID {reference}")))?;
    if run.id.0 != reference {
        return Err(unreadable("Stored run ID differs from its history key"));
    }
    Ok(run)
}

fn summarize_case(case: &CaseResult) -> Value {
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
    if !reasons.is_empty() {
        item["review"] = json!(reasons);
    }
    if !unmatched.is_empty() {
        item["unmatched"] = json!(unmatched);
        item["affected_attempts"] = json!(affected);
    }
    item
}

fn case_details(case: &CaseResult, number: Option<NonZeroUsize>) -> Result<Value, Failure> {
    let mut item = summarize_case(case);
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
    }
    item["observations"] = json!(rows);
    item["detail_scope"] = json!(
        "Attempt records only. Arguments and tool results belong to the representative case trace."
    );
    Ok(item)
}

pub(super) fn results(args: Results) -> Result<Value, Failure> {
    let run = load_results(&args.run, args.config.as_deref())?;
    let mut output = json!({"run":run.id,"status":run.summary.overall_status,"total":run.summary.total,"passed":run.summary.passed});
    if let Some(id) = args.case {
        let mut found = run.cases.iter().filter(|c| c.case_id.0 == id);
        let Some(case) = found.next() else {
            return Err(missing(format!("Case {id} not found")));
        };
        if found.next().is_some() {
            return Err(unreadable("Duplicate case ID in run"));
        }
        output["case"] = case_details(case, args.attempt)?;
    } else {
        let cases: Vec<_> = run
            .cases
            .iter()
            .map(summarize_case)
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
