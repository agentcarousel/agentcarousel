//! Reviewer mappings: a reviewer's verdict on each framework control for one run, carried inside
//! the signed evidence bundle.
//!
//! agc's own compliance reports score a control from the outcomes of the cases tagged with it.
//! Some controls ask whether testing was documented rather than whether the agent behaved, and
//! some frameworks have no catalog in agc. A reviewer records those determinations here. agc
//! checks that the file names the exported run and that every check it cites exists in that run,
//! then packages the file as given and renders it as Markdown next to each check's recorded
//! outcome. agc doesn't judge the verdicts.
//!
//! A mapping may name the catalog controls it covers (`catalog_controls`). The compliance reports
//! and OSCAL results then show the verdict on those controls as a reviewer determination, kept
//! apart from test-based statuses.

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
    /// Control IDs in agc's catalog for `framework` that this verdict covers, such as
    /// `nist-ai-rmf-measure-2.1`. Optional; without it the verdict appears only here.
    #[serde(default)]
    catalog_controls: Vec<String>,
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

/// A reviewer file validated against the exported run, ready to package.
pub(crate) struct Loaded {
    raw: Vec<u8>,
    doc: Document,
    outcomes: Outcomes,
}

/// One reviewer verdict, placed on catalog controls for the compliance reports and OSCAL results.
#[derive(Debug, Clone)]
pub(crate) struct Determination {
    pub framework: String,
    /// The control as the reviewer cites it.
    pub control: String,
    pub label: String,
    pub pass: bool,
    pub reason: String,
    pub catalog_controls: Vec<String>,
    pub reviewer: String,
    pub reviewed_at: String,
}

/// Read `source` and validate it against the exported run and agc's framework catalogs.
/// `evidence.json` must already be in the bundle directory `root`.
pub(crate) fn load(
    source: &Path,
    root: &Path,
    run_id: &str,
    registry: &super::compliance_mappings::FrameworkRegistry,
) -> Result<Loaded, String> {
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
    validate(&doc, run_id, &outcomes)
        .and_then(|()| validate_catalog(&doc, registry))
        .map_err(|err| format!("{}: {err}", source.display()))?;
    Ok(Loaded { raw, doc, outcomes })
}

impl Loaded {
    pub(crate) fn determinations(&self) -> Vec<Determination> {
        self.doc
            .mappings
            .iter()
            .map(|m| Determination {
                framework: m.framework.clone(),
                control: m.control.clone(),
                label: m.label.clone(),
                pass: m.verdict == Verdict::Pass,
                reason: m.reason.clone(),
                catalog_controls: m.catalog_controls.clone(),
                reviewer: self.doc.reviewer.name.clone(),
                reviewed_at: self.doc.reviewed_at.to_string(),
            })
            .collect()
    }

    /// Write the file as given and its Markdown rendering into `root`. `report_status` maps
    /// (framework, catalog control ID) to the control's status in agc's compliance report.
    pub(crate) fn write(
        &self,
        root: &Path,
        report_status: &BTreeMap<(String, String), String>,
    ) -> Result<(), String> {
        fs::write(root.join(JSON_FILE), &self.raw).map_err(|err| err.to_string())?;
        fs::write(
            root.join(MD_FILE),
            render(&self.doc, &self.outcomes, report_status),
        )
        .map_err(|err| err.to_string())
    }
}

fn validate_catalog(
    doc: &Document,
    registry: &super::compliance_mappings::FrameworkRegistry,
) -> Result<(), String> {
    let mut claimed = BTreeSet::new();
    for (index, m) in doc.mappings.iter().enumerate() {
        let catalog = super::compliance_mappings::controls_for_framework(registry, &m.framework);
        for id in &m.catalog_controls {
            if !catalog.iter().any(|c| &c.control_id == id) {
                return Err(format!(
                    "mappings[{index}].catalog_controls names {id}, which agc's {} catalog doesn't have",
                    m.framework
                ));
            }
            if !claimed.insert((m.framework.as_str(), id.as_str())) {
                return Err(format!(
                    "mappings[{index}].catalog_controls gives {id} a second verdict"
                ));
            }
        }
    }
    Ok(())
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

fn render(
    doc: &Document,
    outcomes: &Outcomes,
    report_status: &BTreeMap<(String, String), String>,
) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# Reviewer mappings");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "A reviewer's verdicts on framework controls for run `{}`. The reviewer wrote each \
         verdict and reason; they are the reviewer's judgment, not agc's compliance scoring. agc \
         checked that every check cited below exists in the run and shows the outcome the run \
         recorded. Where a verdict names catalog controls, the compliance reports show it as a \
         reviewer determination.",
        doc.run_id
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "| Item | Detail |");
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
    let _ = writeln!(
        md,
        "| **Rendered by** | agc {} |",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(md);
    if let Some(statement) = doc.statement.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = writeln!(md, "{}", statement.trim());
        let _ = writeln!(md);
    }

    let _ = writeln!(md, "## Summary");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "| Framework | Control | Label | Verdict | Catalog control and status in agc's report |"
    );
    let _ = writeln!(md, "|---|---|---|---|---|");
    for m in &doc.mappings {
        let status = if m.catalog_controls.is_empty() {
            "Not placed on a catalog control".to_owned()
        } else {
            m.catalog_controls
                .iter()
                .map(|id| {
                    let status = report_status
                        .get(&(m.framework.clone(), id.clone()))
                        .map_or("not in a report", String::as_str);
                    format!("`{id}`: {status}")
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let _ = writeln!(
            md,
            "| {} | {} | {} | **{}** | {status} |",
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
        let status = BTreeMap::from([(
            (
                "nist-ai-rmf".to_owned(),
                "nist-ai-rmf-measure-2.1".to_owned(),
            ),
            "✅ Met by reviewer".to_owned(),
        )]);
        Ok(render(&doc, &outcomes, &status))
    }

    #[test]
    fn renders_a_summary_and_each_control_with_recorded_outcomes() {
        let mut measured = mapping("MEASURE 2.1", "pass", &["draft", "export"]);
        measured["catalog_controls"] = json!(["nist-ai-rmf-measure-2.1"]);
        let md = check(document(json!([
            mapping("MEASURE 2.6", "fail", &["draft"]),
            measured,
        ])))
        .unwrap();
        for expected in [
            "# Reviewer mappings",
            "| **Reviewer** | A Reviewer, Evidence reviewer |",
            "| NIST AI RMF | MEASURE 2.6 | Safety \\| risks | **Fail** | Not placed on a catalog control |",
            "| NIST AI RMF | MEASURE 2.1 | Safety \\| risks | **Pass** | `nist-ai-rmf-measure-2.1`: ✅ Met by reviewer |",
            "| Item | Detail |",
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
