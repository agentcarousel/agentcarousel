//! Reviewer mappings: a reviewer's verdict on each framework control for one run, carried inside
//! the signed evidence bundle.
//!
//! agc's own compliance reports score a control from the outcomes of the cases tagged with it.
//! Some controls ask whether testing was documented rather than whether the agent behaved, and
//! some frameworks have no catalog in agc. A reviewer records those determinations here. agc
//! checks that the file names the exported run and that every check it cites exists in that run,
//! then packages the file as given and renders it as Markdown next to each check's recorded
//! outcome. agc doesn't judge the verdicts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

pub(crate) const JSON_FILE: &str = "reviewer-mappings.json";
pub(crate) const MD_FILE: &str = "reviewer-mappings.md";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    run_id: String,
    reviewer: Reviewer,
    reviewed_at: chrono::NaiveDate,
    /// Optional scope note shown under the header, such as what the verdicts cover.
    #[serde(default)]
    statement: Option<String>,
    mappings: Vec<Mapping>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviewer {
    name: String,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    /// Framework ID, such as `nist-ai-rmf`, `aiuc-1` or `chai`.
    framework: String,
    /// The control as the reviewer cites it, such as `MEASURE 2.1`.
    control: String,
    label: String,
    /// What the control assesses, in the reviewer's own words.
    asks: String,
    verdict: Verdict,
    reason: String,
    case_id: String,
    /// Assertion IDs from the case in `evidence.json`.
    checks: Vec<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Verdict {
    Pass,
    Fail,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "Pass",
            Verdict::Fail => "Fail",
        }
    }
}

/// Assertion outcomes per case ID, read from the bundle's `evidence.json`.
type Outcomes = BTreeMap<String, BTreeMap<String, String>>;

/// Validate `source` against the exported run and write it, with its Markdown rendering, into the
/// bundle directory `root`. `evidence.json` must already be in `root`.
pub(crate) fn write(source: &Path, root: &Path, run_id: &str) -> Result<(), String> {
    let raw = fs::read(source).map_err(|err| format!("{}: {err}", source.display()))?;
    let doc: Document =
        serde_json::from_slice(&raw).map_err(|err| format!("{}: {err}", source.display()))?;
    let evidence = fs::read(root.join("evidence.json")).map_err(|_| {
        "reviewer mappings need evidence.json, which this run doesn't have (runs recorded before \
         agc 0.10 have no recorded subject)"
            .to_owned()
    })?;
    let evidence: Value = serde_json::from_slice(&evidence).map_err(|err| err.to_string())?;
    let outcomes = outcomes(&evidence);
    validate(&doc, run_id, &outcomes).map_err(|err| format!("{}: {err}", source.display()))?;
    fs::write(root.join(JSON_FILE), &raw).map_err(|err| err.to_string())?;
    fs::write(root.join(MD_FILE), render(&doc, &outcomes)).map_err(|err| err.to_string())
}

fn outcomes(evidence: &Value) -> Outcomes {
    let mut outcomes = Outcomes::new();
    for case in evidence["cases"].as_array().into_iter().flatten() {
        let Some(id) = case["id"].as_str() else {
            continue;
        };
        let checks = outcomes.entry(id.to_owned()).or_default();
        for assertion in case["assertions"].as_array().into_iter().flatten() {
            if let (Some(check), Some(outcome)) =
                (assertion["id"].as_str(), assertion["outcome"].as_str())
            {
                checks.insert(check.to_owned(), outcome.to_owned());
            }
        }
    }
    outcomes
}

fn validate(doc: &Document, run_id: &str, outcomes: &Outcomes) -> Result<(), String> {
    if doc.schema_version != 1 {
        return Err(format!(
            "unsupported schema_version {} (expected 1)",
            doc.schema_version
        ));
    }
    if doc.run_id != run_id {
        return Err(format!(
            "the mappings are for run {}, but the export is run {run_id}",
            doc.run_id
        ));
    }
    if doc.reviewer.name.trim().is_empty() {
        return Err("reviewer.name is empty".to_owned());
    }
    if doc.mappings.is_empty() {
        return Err("mappings is empty".to_owned());
    }
    let mut seen = BTreeSet::new();
    for (index, m) in doc.mappings.iter().enumerate() {
        let at = format!("mappings[{index}]");
        for (field, value) in [
            ("framework", &m.framework),
            ("control", &m.control),
            ("label", &m.label),
            ("asks", &m.asks),
            ("reason", &m.reason),
            ("case_id", &m.case_id),
        ] {
            if value.trim().is_empty() {
                return Err(format!("{at}.{field} is empty"));
            }
        }
        if !seen.insert((m.framework.as_str(), m.control.as_str())) {
            return Err(format!("{at} repeats {} {}", m.framework, m.control));
        }
        let Some(case) = outcomes.get(&m.case_id) else {
            return Err(format!("{at}.case_id {} isn't in the run", m.case_id));
        };
        if m.checks.is_empty() {
            return Err(format!("{at}.checks is empty"));
        }
        let mut checks = BTreeSet::new();
        for check in &m.checks {
            if !case.contains_key(check) {
                return Err(format!(
                    "{at}.checks names {check}, which case {} doesn't record",
                    m.case_id
                ));
            }
            if !checks.insert(check) {
                return Err(format!("{at}.checks repeats {check}"));
            }
        }
    }
    Ok(())
}

/// Make text safe for one Markdown table cell.
fn cell(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn outcome_label(outcome: &str) -> &str {
    match outcome {
        "pass" => "Pass",
        "fail" => "Fail",
        "needs_human_review" => "Needs human review",
        other => other,
    }
}

fn render(doc: &Document, outcomes: &Outcomes) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# Reviewer mappings");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "A reviewer's verdicts on framework controls for run `{}`. The reviewer wrote each \
         verdict and reason; they are the reviewer's judgment, not agc's compliance scoring. agc \
         checked that every check cited below exists in the run and shows the outcome it recorded.",
        doc.run_id
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "| | |");
    let _ = writeln!(md, "|---|---|");
    let _ = writeln!(md, "| **Run** | `{}` |", doc.run_id);
    let reviewer = match doc
        .reviewer
        .role
        .as_deref()
        .filter(|r| !r.trim().is_empty())
    {
        Some(role) => format!("{}, {}", cell(&doc.reviewer.name), cell(role)),
        None => cell(&doc.reviewer.name),
    };
    let _ = writeln!(md, "| **Reviewer** | {reviewer} |");
    let _ = writeln!(md, "| **Reviewed** | {} |", doc.reviewed_at);
    let _ = writeln!(md, "| **Controls** | {} |", doc.mappings.len());
    let _ = writeln!(md);
    if let Some(statement) = doc.statement.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = writeln!(md, "{}", statement.trim());
        let _ = writeln!(md);
    }

    let _ = writeln!(md, "## Summary");
    let _ = writeln!(md);
    let _ = writeln!(md, "| Framework | Control | Label | Verdict |");
    let _ = writeln!(md, "|---|---|---|---|");
    for m in &doc.mappings {
        let _ = writeln!(
            md,
            "| {} | {} | {} | **{}** |",
            super::metrics::framework_title(&m.framework),
            cell(&m.control),
            cell(&m.label),
            m.verdict.label()
        );
    }
    let _ = writeln!(md);

    let mut frameworks: Vec<&str> = Vec::new();
    for m in &doc.mappings {
        if !frameworks.contains(&m.framework.as_str()) {
            frameworks.push(&m.framework);
        }
    }
    for framework in frameworks {
        let _ = writeln!(md, "## {}", super::metrics::framework_title(framework));
        let _ = writeln!(md);
        for m in doc.mappings.iter().filter(|m| m.framework == framework) {
            let _ = writeln!(md, "### {}: {}", m.control.trim(), m.label.trim());
            let _ = writeln!(md);
            let _ = writeln!(md, "**Verdict: {}**", m.verdict.label());
            let _ = writeln!(md);
            let _ = writeln!(md, "**What it checks.** {}", m.asks.trim());
            let _ = writeln!(md);
            let _ = writeln!(md, "**Why.** {}", m.reason.trim());
            let _ = writeln!(md);
            let _ = writeln!(md, "| Check in `{}` | Recorded outcome |", cell(&m.case_id));
            let _ = writeln!(md, "|---|---|");
            for check in &m.checks {
                let outcome = outcomes
                    .get(&m.case_id)
                    .and_then(|c| c.get(check))
                    .map_or("", String::as_str);
                let _ = writeln!(md, "| `{check}` | {} |", outcome_label(outcome));
            }
            let _ = writeln!(md);
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn evidence() -> Value {
        json!({"cases": [{"id": "s/case", "assertions": [
            {"id": "draft", "outcome": "fail"},
            {"id": "export", "outcome": "pass"}
        ]}]})
    }

    fn document(mappings: Value) -> Value {
        json!({
            "schema_version": 1,
            "run_id": "RUN1",
            "reviewer": {"name": "A Reviewer", "role": "Evidence reviewer"},
            "reviewed_at": "2026-12-02",
            "statement": "Each verdict covers one simulated visit.",
            "mappings": mappings
        })
    }

    fn mapping(control: &str, verdict: &str, checks: &[&str]) -> Value {
        json!({
            "framework": "nist-ai-rmf", "control": control, "label": "Safety | risks",
            "asks": "Whether it fails safely.", "verdict": verdict,
            "reason": "The draft named the wrong drug.", "case_id": "s/case", "checks": checks
        })
    }

    fn check(doc: Value) -> Result<String, String> {
        let doc: Document = serde_json::from_value(doc).map_err(|err| err.to_string())?;
        let outcomes = outcomes(&evidence());
        validate(&doc, "RUN1", &outcomes)?;
        Ok(render(&doc, &outcomes))
    }

    #[test]
    fn renders_a_summary_and_each_control_with_recorded_outcomes() {
        let md = check(document(json!([
            mapping("MEASURE 2.6", "fail", &["draft"]),
            mapping("MEASURE 2.1", "pass", &["draft", "export"]),
        ])))
        .unwrap();
        for expected in [
            "# Reviewer mappings",
            "| **Reviewer** | A Reviewer, Evidence reviewer |",
            "| NIST AI RMF | MEASURE 2.6 | Safety \\| risks | **Fail** |",
            "### MEASURE 2.1: Safety | risks",
            "**Verdict: Pass**",
            "| `draft` | Fail |",
            "| `export` | Pass |",
            "Each verdict covers one simulated visit.",
        ] {
            assert!(md.contains(expected), "missing {expected:?} in:\n{md}");
        }
    }

    #[test]
    fn rejects_mappings_that_do_not_match_the_run() {
        let mut other_run = document(json!([mapping("MEASURE 2.6", "fail", &["draft"])]));
        other_run["run_id"] = json!("RUN2");
        assert!(check(other_run).unwrap_err().contains("run RUN2"));

        let unknown_check = document(json!([mapping("MEASURE 2.6", "fail", &["fhir"])]));
        assert!(check(unknown_check).unwrap_err().contains("names fhir"));

        let repeated = document(json!([
            mapping("MEASURE 2.6", "fail", &["draft"]),
            mapping("MEASURE 2.6", "pass", &["export"]),
        ]));
        assert!(check(repeated).unwrap_err().contains("repeats"));

        let bad_verdict = document(json!([mapping("MEASURE 2.6", "maybe", &["draft"])]));
        assert!(check(bad_verdict).is_err());

        let mut empty_reason = mapping("MEASURE 2.6", "fail", &["draft"]);
        empty_reason["reason"] = json!(" ");
        assert!(check(document(json!([empty_reason])))
            .unwrap_err()
            .contains("reason is empty"));
    }
}
