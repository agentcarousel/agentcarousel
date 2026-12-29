use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::core::{CaseStatus, Run};
use crate::reporters::{fetch_run, list_full_runs};
use clap::Args;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::export::sha256_file_hex;
use super::metrics::uuid_from_str;

#[derive(Debug, Args)]
pub(super) struct CrosswalkArgs {
    /// Versioned crosswalk and engagement scope JSON.
    #[arg(long, value_name = "JSON")]
    pub baseline: Option<PathBuf>,
    /// Source archive for a carousel or signed source for --baseline. Repeat for multiple runs.
    #[arg(long, value_name = "TAR_GZ")]
    pub evidence: Vec<PathBuf>,
    /// Trusted minisign public key for the source archives.
    #[arg(long, requires = "evidence", value_name = "PATH")]
    pub minisign_pubkey: Option<PathBuf>,
    /// Use source archives signed with minisign (Ed25519), which counts as an integrity
    /// check only until post-quantum signing ships. The report records them as `ed25519_untrusted`.
    #[arg(long, requires = "evidence")]
    pub(super) accept_untrusted_ed25519: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    schema_version: u32,
    mapping_version: String,
    basis: String,
    objectives: BTreeMap<String, Objective>,
    frameworks: Vec<Framework>,
    #[serde(default)]
    supersedes: Option<Supersession>,
    #[serde(default)]
    historical_tags_for_review: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supersession {
    source_manifest_sha256: String,
    findings: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Objective {
    expected: String,
    method: String,
    #[serde(default)]
    legacy_suite_sha256: Option<String>,
    #[serde(default)]
    legacy_cases: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Framework {
    id: String,
    title: String,
    publisher: String,
    edition: String,
    source: String,
    clauses: Vec<Clause>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clause {
    id: String,
    citation: String,
    /// An original summary of the official clause.
    summary: String,
    /// The reviewer of this mapping. Omit to mark the mapping unverified.
    reviewer: Option<String>,
    #[serde(default)]
    exclusion: Option<String>,
    mappings: Vec<Mapping>,
    review_needed: String,
    #[serde(default)]
    attempt_success_threshold: Option<AttemptSuccessThreshold>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttemptSuccessThreshold {
    minimum: f64,
    recorded_at: chrono::DateTime<chrono::Utc>,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    objective: String,
    supports: String,
    #[serde(default)]
    source: Option<String>,
}

#[derive(Serialize)]
struct CaseEvidence<'a> {
    observation_id: uuid::Uuid,
    run_id: &'a str,
    model: &'a str,
    judge: Option<&'a str>,
    case_index: usize,
    case_id: &'a str,
    outcome: &'a CaseStatus,
    attempts: u32,
    successes: u32,
    evaluator: Option<&'a str>,
    effectiveness: Option<f32>,
    objectives: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    historical_tags_for_review: Vec<&'a str>,
}

struct SourceRun {
    run: Run,
    run_digest: String,
    manifest_digest: Option<String>,
    limitations: Option<Value>,
}

const REPORT_FORMAT_VERSION: u32 = 3;
const REPORTER_VERSION: &str = env!("CARGO_PKG_VERSION");

type Files = BTreeMap<String, Vec<u8>>;

pub(super) struct Reports {
    pub files: Files,
    pub id: String,
}

pub(super) fn generate(
    args: &CrosswalkArgs,
    run_id: Option<&str>,
    minisign_bin: &str,
) -> Result<Reports, String> {
    let path = args.baseline.as_ref().ok_or("a baseline is required")?;
    let raw = fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let baseline: Baseline =
        serde_json::from_slice(&raw).map_err(|err| format!("{}: {err}", path.display()))?;
    validate(&baseline)?;

    let mut sources = BTreeMap::new();
    if let Some(pubkey) = &args.minisign_pubkey {
        if !args.accept_untrusted_ed25519 {
            return Err(format!(
                "the source archives are signed with minisign. {}. \
                 Pass --accept-untrusted-ed25519 to build the report anyway; it will record \
                 the sources as unauthenticated.",
                super::minisign::ed25519_warning()
            ));
        }
        for path in &args.evidence {
            let signed = super::verify::read_signed_source(path, pubkey, minisign_bin)?;
            let source = SourceRun {
                run_digest: signed.run_digest,
                run: signed.run,
                manifest_digest: Some(signed.manifest_digest),
                limitations: signed.limitations,
            };
            let id = source.run.id.0.clone();
            if sources.insert(id.clone(), source).is_some() {
                return Err(format!("duplicate source run {id}"));
            }
        }
    } else {
        let run = match run_id.filter(|id| *id != "latest") {
            Some(id) => fetch_run(id).map_err(|err| err.to_string())?,
            None => list_full_runs(1)
                .map_err(|err| err.to_string())?
                .pop()
                .ok_or("no recorded runs")?,
        };
        sources.insert(
            run.id.0.clone(),
            SourceRun {
                run_digest: format!("sha256:{}", digest(&encode(&run)?)),
                run,
                manifest_digest: None,
                limitations: None,
            },
        );
    }

    for source in sources.values() {
        if let Some(case) = source
            .run
            .cases
            .iter()
            .find(|c| c.metrics.runs_attempted > 0 && c.metrics.runs_succeeded.is_none())
        {
            return Err(format!(
                "Missing success count for case '{}' in run '{}'",
                case.case_id.0, source.run.id.0
            ));
        }
    }
    let mapping_digest = format!("sha256:{}", digest(&raw));
    let run_index: Vec<_> = sources
        .values()
        .map(|source| {
            let run = &source.run;
            let mut entry = json!({
                "run_id": run.id, "run_sha256": source.run_digest,
                "source_manifest_sha256": source.manifest_digest,
                "model": run.summary.generator_model, "judge": run.summary.judge_model,
                "agentcarousel_version": run.agentcarousel_version,
                "fixture_bundle_id": run.fixture_bundle_id, "fixture_bundle_version": run.fixture_bundle_version,
                "fixture_files": run.subject.as_ref().map(|subject| &subject.fixture_files),
                "limitations": source.limitations,
            });
            // Archive sources are minisign-signed, which is integrity-only.
            if source.manifest_digest.is_some() {
                entry["source_signature"] = json!("ed25519_untrusted");
            }
            entry
        })
        .collect();
    let id = format!(
        "crosswalk-{}",
        &digest(&encode(&(
            REPORT_FORMAT_VERSION,
            REPORTER_VERSION,
            &mapping_digest,
            &run_index
        ))?)[..24]
    );
    let mut files = Files::from([("baseline.json".into(), raw)]);
    let supersession = baseline.supersedes.as_ref().filter(|entry| {
        sources.values().any(|source| {
            source.manifest_digest.as_deref() == Some(entry.source_manifest_sha256.as_str())
        })
    });
    files.insert(
        "assessment-scope.json".into(),
        encode(&json!({
            "report_id": id, "report_format_version": REPORT_FORMAT_VERSION,
            "reporter_version": REPORTER_VERSION, "mapping_version": baseline.mapping_version,
            "mapping_sha256": mapping_digest, "basis": baseline.basis, "runs": run_index,
            "superseded_findings": supersession.map(|entry| &entry.findings),
        }))?,
    );

    if let Some(entry) = supersession {
        let mut notice = format!(
            "# Superseded source findings\n\nOriginal signed manifest: `{}`\n\n",
            entry.source_manifest_sha256
        );
        for (finding, reason) in &entry.findings {
            notice.push_str(&format!("- **{finding}**. {reason}\n"));
        }
        files.insert("SUPERSESSION.md".into(), notice.into_bytes());
    }

    let cases = collect_cases(&baseline, &sources);
    files.insert("case-evidence.json".into(), encode(&cases)?);
    for framework in &baseline.frameworks {
        write_framework(&mut files, &id, &baseline, framework, &sources, &cases)?;
    }
    Ok(Reports { files, id })
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-')
}

fn validate(baseline: &Baseline) -> Result<(), String> {
    if baseline.schema_version != 1
        || baseline.frameworks.is_empty()
        || baseline.basis.trim().is_empty()
        || baseline.mapping_version.trim().is_empty()
    {
        return Err(
            "baseline requires schema_version 1, a mapping version, a basis and frameworks".into(),
        );
    }
    for (id, objective) in &baseline.objectives {
        if !identifier(id)
            || objective.expected.trim().is_empty()
            || objective.method.trim().is_empty()
        {
            return Err(format!("invalid objective {id}"));
        }
    }
    let mut framework_ids = BTreeSet::new();
    for framework in &baseline.frameworks {
        if !identifier(&framework.id)
            || !framework_ids.insert(framework.id.as_str())
            || !framework.source.starts_with("https://")
            || framework.edition.trim().is_empty()
            || framework.publisher.trim().is_empty()
            || framework.title.trim().is_empty()
            || framework.clauses.is_empty()
            || framework
                .clauses
                .iter()
                .all(|clause| clause.exclusion.is_some())
        {
            return Err(format!("invalid or duplicate framework {}", framework.id));
        }
        let mut clause_ids = BTreeSet::new();
        for clause in &framework.clauses {
            if !identifier(&clause.id)
                || !clause_ids.insert(clause.id.as_str())
                || clause.citation.trim().is_empty()
                || clause.summary.trim().is_empty()
                || clause.review_needed.trim().is_empty()
                || clause
                    .exclusion
                    .as_ref()
                    .is_some_and(|reason| reason.trim().is_empty())
                || clause
                    .reviewer
                    .as_ref()
                    .is_some_and(|reviewer| reviewer.trim().is_empty())
            {
                return Err(format!(
                    "invalid or duplicate clause {} in {}",
                    clause.id, framework.id
                ));
            }
            if let Some(threshold) = &clause.attempt_success_threshold {
                if !(0.0..=1.0).contains(&threshold.minimum) || threshold.source.trim().is_empty() {
                    return Err(format!(
                        "invalid attempt success threshold for {}",
                        clause.id
                    ));
                }
            }
            let mut objectives = BTreeSet::new();
            for mapping in &clause.mappings {
                if !baseline.objectives.contains_key(&mapping.objective)
                    || !objectives.insert(&mapping.objective)
                    || mapping.supports.trim().is_empty()
                    || mapping
                        .source
                        .as_ref()
                        .is_some_and(|source| !source.starts_with("https://"))
                {
                    return Err(format!(
                        "invalid or duplicate mapping {} -> {}",
                        mapping.objective, clause.id
                    ));
                }
            }
        }
    }
    Ok(())
}

fn collect_cases<'a>(
    baseline: &'a Baseline,
    sources: &'a BTreeMap<String, SourceRun>,
) -> Vec<CaseEvidence<'a>> {
    sources
        .values()
        .flat_map(|source| {
            let run = &source.run;
            let suite =
                run.subject
                    .as_ref()
                    .and_then(|subject| match subject.fixture_files.as_slice() {
                        [fixture] => Some(fixture.sha256.as_str()),
                        _ => None,
                    });
            run.cases.iter().enumerate().map(move |(index, case)| {
                let objectives = baseline
                    .objectives
                    .iter()
                    .filter(|(id, objective)| {
                        case.tags
                            .iter()
                            .any(|tag| tag.strip_prefix("objective:") == Some(id.as_str()))
                            || (source.manifest_digest.is_some()
                                && objective
                                    .legacy_suite_sha256
                                    .as_deref()
                                    .is_some_and(|legacy| Some(legacy) == suite)
                                && (objective.legacy_cases.is_empty()
                                    || objective.legacy_cases.contains(&case.case_id.0)))
                    })
                    .map(|(id, _)| id.as_str())
                    .collect();
                CaseEvidence {
                    observation_id: uuid_from_str(&format!(
                        "{}:{}:{index}",
                        run.id.0, source.run_digest
                    )),
                    run_id: &run.id.0,
                    model: run.summary.generator_model.as_deref().unwrap_or("unknown"),
                    judge: run.summary.judge_model.as_deref(),
                    case_index: index,
                    case_id: &case.case_id.0,
                    outcome: &case.status,
                    attempts: case.metrics.runs_attempted,
                    successes: case.metrics.runs_succeeded.unwrap_or_default(),
                    evaluator: case
                        .eval_scores
                        .as_ref()
                        .map(|scores| scores.evaluator.as_str()),
                    effectiveness: case
                        .eval_scores
                        .as_ref()
                        .map(|scores| scores.effectiveness_score),
                    objectives,
                    historical_tags_for_review: case
                        .tags
                        .iter()
                        .filter(|tag| baseline.historical_tags_for_review.contains(*tag))
                        .map(String::as_str)
                        .collect(),
                }
            })
        })
        .collect()
}

fn digest(bytes: &[u8]) -> String {
    crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(value).map_err(|err| err.to_string())
}

fn write_files(root: &Path, files: &Files) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|err| err.to_string())?;
    for (name, bytes) in files {
        fs::write(root.join(name), bytes).map_err(|err| format!("{name}: {err}"))?;
    }
    Ok(())
}

pub(super) fn write_report_dir(root: &Path, reports: &Reports) -> Result<(), String> {
    write_files(root, &reports.files)
}

pub(super) fn write_bundle(
    reports: &Reports,
    out: Option<&Path>,
    sign: Option<&super::export::SignOptions<'_>>,
) -> Result<PathBuf, String> {
    let tmp = tempfile::tempdir().map_err(|err| err.to_string())?;
    let root = tmp.path();
    write_files(root, &reports.files)?;
    let entries = reports
        .files
        .keys()
        .map(|name| Ok(json!({"path": name, "sha256": sha256_file_hex(&root.join(name))?})))
        .collect::<Result<Vec<Value>, String>>()?;
    let manifest = root.join("MANIFEST.json");
    fs::write(
        &manifest,
        encode(&json!({"manifest_version": 1, "files": entries}))?,
    )
    .map_err(|err| err.to_string())?;
    if let Some(sign) = sign {
        super::minisign::sign_file(
            sign.minisign_bin,
            sign.secret_key,
            &manifest,
            &format!("AgentCarousel framework report {}", reports.id),
        )
        .map_err(|err| err.to_string())?;
    }
    let path = out
        .map(Path::to_owned)
        .unwrap_or_else(|| PathBuf::from(format!("agentcarousel-evidence-{}.tar.gz", reports.id)));
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let archive = tempfile::NamedTempFile::new_in(parent).map_err(|err| err.to_string())?;
    let encoder = flate2::write::GzEncoder::new(archive, flate2::Compression::default());
    let mut tar = tar::Builder::new(encoder);
    tar.append_dir_all(format!("agentcarousel-evidence-{}", reports.id), root)
        .map_err(|err| err.to_string())?;
    tar.into_inner()
        .and_then(|encoder| encoder.finish())
        .map_err(|err| err.to_string())?
        .persist_noclobber(&path)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(path)
}

fn write_framework(
    files: &mut Files,
    report_id: &str,
    baseline: &Baseline,
    framework: &Framework,
    sources: &BTreeMap<String, SourceRun>,
    cases: &[CaseEvidence<'_>],
) -> Result<(), String> {
    use std::fmt::Write as _;

    let run_ids = sources.keys().cloned().collect::<Vec<_>>().join(", ");
    let prefix = format!("compliance_{}", framework.id);
    let mut md = format!(
        "# {} — {}\n\nPublisher: {}\n\nSource: {}\n\nApplicability basis: {}\n\nMapping version: {} · Runs: {}\n\n",
        framework.title, framework.edition, framework.publisher, framework.source, baseline.basis,
        baseline.mapping_version, run_ids
    );
    md.push_str("Each result describes evidence collected for an assessment objective. The clause determination remains open for reviewer input. See `assessment-scope.json` for source digests and recorded run limitations.\n");
    let mut csv = String::from("framework,edition,publisher,source,mapping_version,run_ids,clause,summary,reviewer,evidence_status,assessment_objectives,evidence_by_run_and_model,review_needed,exclusion\r\n");
    let mut controls = Vec::new();
    let mut selections = Vec::new();
    let mut findings = Vec::new();
    let mut relevant = BTreeSet::new();

    for clause in &framework.clauses {
        let selected: Vec<_> = cases
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                clause.exclusion.is_none()
                    && clause.reviewer.is_some()
                    && *entry.outcome != CaseStatus::Skipped
                    && clause
                        .mappings
                        .iter()
                        .any(|mapping| entry.objectives.contains(&mapping.objective.as_str()))
            })
            .collect();
        let status = match (&clause.exclusion, &clause.reviewer, selected.is_empty()) {
            (Some(_), _, _) => "excluded",
            (None, None, _) => "mapping unverified",
            (None, Some(_), true) => "evidence missing",
            (None, Some(_), false) => "partial evidence",
        };
        let mapping_notes = clause
            .mappings
            .iter()
            .map(|mapping| {
                let objective = &baseline.objectives[&mapping.objective];
                let mut text = format!(
                    "{} — {}. Method: {}. Scope: {}",
                    mapping.objective, objective.expected, objective.method, mapping.supports
                );
                if let Some(source) = &mapping.source {
                    let _ = write!(text, " Mapping source: {source}");
                }
                text
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for &(index, entry) in &selected {
            relevant.insert(index);
            groups
                .entry((entry.run_id, entry.model))
                .or_default()
                .push(entry);
        }
        let by_model = groups.iter().map(|((run, model), entries)| {
            let distinct = entries.iter().map(|entry| entry.case_id).collect::<BTreeSet<_>>().len();
            let attempts: u64 = entries.iter().map(|entry| u64::from(entry.attempts)).sum();
            let succeeded: u64 = entries.iter().map(|entry| u64::from(entry.successes)).sum();
            let passed = entries.iter().filter(|entry| *entry.outcome == CaseStatus::Passed).count();
            let mut summary = format!("{run} / {model}: {distinct} distinct cases, {passed} passed case records out of {}, {succeeded}/{attempts} recorded attempts succeeded", entries.len());
            if let Some(threshold) = &clause.attempt_success_threshold {
                let comparison = if threshold.recorded_at >= sources[*run].run.started_at {
                    "comparison unavailable because the declaration does not predate the run"
                } else if attempts == 0 || succeeded > attempts {
                    "comparison unavailable because the source has no usable attempt counts"
                } else if succeeded as f64 / attempts as f64 >= threshold.minimum {
                    "recorded attempt success rate met the declared threshold"
                } else {
                    "recorded attempt success rate fell below the declared threshold"
                };
                let _ = write!(summary, ". Declared threshold {:.2}% ({}; {}): {comparison}. Review the declaration provenance and metric suitability.",
                    threshold.minimum * 100.0, threshold.recorded_at, threshold.source);
            }
            summary
        }).collect::<Vec<_>>().join("\n");
        let _ = writeln!(
            md,
            "\n## {}\n\n{}\n\nEvidence: **{}**\n",
            clause.citation, clause.summary, status
        );
        if let Some(reviewer) = &clause.reviewer {
            let _ = writeln!(md, "Mapping reviewed by {reviewer}.\n");
        }
        if let Some(reason) = &clause.exclusion {
            let _ = writeln!(md, "Exclusion rationale: {reason}\n");
        }
        if !mapping_notes.is_empty() {
            for note in mapping_notes.lines() {
                let _ = writeln!(md, "- {note}");
            }
            md.push('\n');
        }
        for summary in by_model.lines() {
            let _ = writeln!(md, "- {summary}");
        }
        if !selected.is_empty() {
            md.push_str("\n| Run | Tool/model | Case | Outcome | Succeeded / attempted | Evidence |\n|---|---|---|---|---:|---|\n");
            for (index, case) in &selected {
                let tool = case.judge.map_or_else(
                    || case.model.to_owned(),
                    |judge| format!("{} / judge {judge}", case.model),
                );
                let _ = writeln!(md, "| {} | {} | {} | {:?} | {} / {} | [case record](case-evidence.json#/{index}) |",
                    table_cell(case.run_id), table_cell(&tool), table_cell(case.case_id),
                    case.outcome, case.successes, case.attempts);
            }
        }
        let _ = writeln!(md, "\nReview needed: {}\n", clause.review_needed);
        let mut csv_evidence = by_model.clone();
        for (index, entry) in &selected {
            let _ = write!(
                csv_evidence,
                "\n{} / {} / {}: {:?}, {}/{} attempts (case-evidence.json#/{index})",
                entry.run_id,
                entry.model,
                entry.case_id,
                entry.outcome,
                entry.successes,
                entry.attempts
            );
        }
        let cells = [
            &*framework.id,
            &framework.edition,
            &framework.publisher,
            &framework.source,
            &baseline.mapping_version,
            &run_ids,
            &clause.citation,
            &clause.summary,
            clause.reviewer.as_deref().unwrap_or(""),
            status,
            &mapping_notes,
            &csv_evidence,
            &clause.review_needed,
            clause.exclusion.as_deref().unwrap_or(""),
        ];
        csv.push_str(
            &cells
                .iter()
                .map(|cell| csv_cell(cell))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push_str("\r\n");

        let statement_id = format!("{}-evidence", clause.id);
        controls.push(json!({
            "id": clause.id, "title": clause.citation,
            "props": [{"name": "evidence-status", "value": status}],
            "links": [{"href": framework.source, "rel": "reference"}],
            "parts": [
                {"id": format!("{}-statement", clause.id), "name": "statement", "prose": clause.summary},
                {"id": statement_id, "name": "statement", "prose": "Record at least one executed case contributing to this clause's mapped assessment objectives."},
            ],
        }));
        if clause.exclusion.is_none() {
            selections.push(json!({"control-id": clause.id}));
        }
        if !selected.is_empty() {
            findings.push(json!({
                "uuid": uuid_from_str(&format!("{report_id}:{prefix}:{}", clause.id)),
                "title": format!("Evidence recorded for {}", clause.citation),
                "description": format!("Partial evidence. {} Run outcomes: {} Reviewer action: {}", mapping_notes, by_model, clause.review_needed),
                "target": {"type": "statement-id", "target-id": statement_id,
                    "status": {"state": "satisfied"},
                    "description": "The evidence-collection statement was met. Clause determination is open."},
                "related-observations": selected.iter().map(|(_, entry)| json!({"observation-uuid": entry.observation_id})).collect::<Vec<_>>(),
            }));
        }
    }

    let start = sources
        .values()
        .map(|source| source.run.started_at)
        .min()
        .ok_or("no run start")?;
    let end = sources
        .values()
        .map(|source| source.run.finished_at.unwrap_or(source.run.started_at))
        .max()
        .ok_or("no run end")?;
    let metadata = |title: &str| {
        json!({
            "title": title, "version": baseline.mapping_version, "last-modified": end,
            "oscal-version": oscal::OSCAL_VERSION, "links": [{"href": framework.source, "rel": "reference"}],
        })
    };
    let scope = json!({"control-selections": [{"include-controls": selections}]});
    let catalog = format!("{prefix}.catalog.oscal.json");
    let plan = format!("{prefix}.assessment-plan.oscal.json");
    files.insert(catalog.clone(), encode(&json!({"catalog": {
        "uuid": uuid_from_str(&format!("{report_id}:{prefix}:catalog")),
        "metadata": metadata(&format!("{} {} — assessment crosswalk", framework.title, framework.edition)),
        "controls": controls,
    }}))?);
    let ssp = format!("{prefix}.system-security-plan.oscal.json");
    let subject = "Recorded agent fixture evaluation";
    files.insert(ssp.clone(), encode(&json!({"system-security-plan": {
        "uuid": uuid_from_str(&format!("{report_id}:{prefix}:ssp")),
        "metadata": metadata(&format!("{} — fixture assessment boundary", framework.title)),
        "import-profile": {"href": catalog},
        "system-characteristics": {
            "system-ids": [{"id": report_id}],
            "system-name": subject,
            "description": "Assessment boundary projection for the source runs. A deployment security plan requires separate documentation.",
            "system-information": {"information-types": [{
                "title": "Fixture evaluation records", "description": "Recorded test outcomes, suite metadata and tools."
            }]},
            "status": {"state": "other", "remarks": "The deployment status was not assessed."},
            "authorization-boundary": {"description": "Limited to the recorded fixture executions in the assessment scope."},
        },
        "system-implementation": {
            "users": [{
                "uuid": uuid_from_str(&format!("{report_id}:{prefix}:fixture-operator")),
                "title": "Fixture evaluation operator",
                "description": "User type for operating the fixture evaluation tooling.",
            }],
            "components": [{
                "uuid": uuid_from_str(&format!("{report_id}:{prefix}:test-runner")),
                "type": "software", "title": "AgentCarousel",
                "description": "Fixture execution and evaluation tool.",
                "status": {"state": "other", "remarks": "Fixture execution only."},
            }],
        },
        "control-implementation": {
            "description": "These entries identify selected requirements for review. Organizational implementation remains unassessed.",
            "implemented-requirements": selections.iter().map(|selection| json!({
                "control-id": selection["control-id"],
                "uuid": uuid_from_str(&format!("{report_id}:{prefix}:scope:{}", selection["control-id"])),
                "remarks": "In scope for assessment. Implementation has not been determined.",
            })).collect::<Vec<_>>(),
        },
    }}))?);
    files.insert(
        plan.clone(),
        encode(&json!({"assessment-plan": {
            "uuid": uuid_from_str(&format!("{report_id}:{prefix}:plan")),
            "metadata": metadata(&format!("{} — assessment scope", framework.title)),
            "import-ssp": {"href": ssp},
            "reviewed-controls": scope,
        }}))?,
    );
    let observations: Vec<_> = relevant.into_iter().map(|index| {
        let entry = &cases[index];
        let run = &sources[entry.run_id].run;
        json!({
            "uuid": entry.observation_id, "title": entry.case_id,
            "description": format!("Run {}, model {}. Recorded outcome {:?}, with {}/{} attempts succeeded.",
                entry.run_id, entry.model, entry.outcome, entry.successes, entry.attempts),
            "methods": ["TEST"], "collected": run.finished_at.unwrap_or(run.started_at),
            "relevant-evidence": [{"href": format!("case-evidence.json#/{index}"),
                "description": format!("Recorded evidence for case {} in run {}.", entry.case_id, entry.run_id)}],
        })
    }).collect();
    let mut result = json!({
        "uuid": uuid_from_str(&format!("{report_id}:{prefix}:result")),
        "title": format!("{} — {}", framework.title, framework.edition),
        "description": "Fixture evidence mapped to selected clauses for human review.",
        "start": start, "end": end, "reviewed-controls": scope,
        "links": [{"href": catalog, "rel": "related"}],
    });
    if !observations.is_empty() {
        result["observations"] = json!(observations);
        result["findings"] = json!(findings);
    }
    files.insert(
        format!("{prefix}.assessment-results.oscal.json"),
        encode(&json!({
            "assessment-results": {
                "uuid": uuid_from_str(&format!("{report_id}:{prefix}:ar")),
                "metadata": metadata(&format!("{} — assessment results", framework.title)),
                "import-ap": {"href": plan}, "results": [result],
            },
        }))?,
    );
    files.insert(format!("{prefix}.md"), md.into_bytes());
    files.insert(format!("{prefix}.csv"), csv.into_bytes());
    Ok(())
}

fn table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn csv_cell(value: &str) -> String {
    // Spreadsheet programs evaluate cells beginning with these characters.
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@'])
        || value.starts_with(['\t', '\r', '\n'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}
