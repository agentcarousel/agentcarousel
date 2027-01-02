use super::view::{safe, Layout, Mark};
use crate::core::hex_util::hex_lower;
use crate::core::{CaseStatus, Role, Run};
use crate::reporters::{fetch_with_capture, history_path, inspect_keys, inspect_run};
use chrono::Utc;
use clap::Parser;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tar::Builder;

const SKILL_DEFINITION_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/schemas/skill-definition.schema.json"
));

use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;
/// Export run results as an evidence archive for audits or sharing.
///
/// agc export packages one or more run records (including results, traces, and cryptographic fingerprints) into a .tar.gz archive with a SHA-256 MANIFEST.json. Pass --sign-key to also sign the manifest with minisign so recipients can check it with `agc verify --minisign-pubkey`.
#[derive(Debug, Parser)]
pub struct ExportArgs {
    /// Include locally captured replies. Review sensitive data before sharing.
    #[arg(long,conflicts_with_all=["baseline","evidence_dir","evidence"])]
    include_responses: bool,
    #[command(flatten)]
    crosswalk: super::crosswalk::CrosswalkArgs,
    /// Combine the .tar.gz run archives directly inside this directory.
    #[arg(long, value_name="DIR", conflicts_with_all=["baseline","run_id_positional","last","out_dir","reviewer_mappings","include_prompt","import_ap","minisign_pubkey","accept_untrusted_ed25519"])]
    evidence_dir: Option<PathBuf>,
    /// Carousel scope, limitations and planned groups (JSON).
    #[arg(long, value_name = "JSON")]
    plan: Option<PathBuf>,
    /// Case review decisions (JSON). Original evidence remains unchanged.
    #[arg(long, value_name = "JSON")]
    reviews: Option<PathBuf>,

    /// Run ID or unique prefix from agc history. Omit with --last.
    #[arg(value_name = "RUN_ID", conflicts_with = "evidence")]
    run_id_positional: Option<String>,
    /// Export the N most recent runs (newest first). Typical: `1`, `5`, or `10` (max 50).
    #[arg(short = 'l', long, value_name = "N", conflicts_with = "baseline")]
    last: Option<usize>,
    /// With --last N, write one archive here. Two or more runs include an offline HTML report.
    #[arg(short = 'o', long, conflicts_with = "out_dir")]
    out: Option<PathBuf>,
    /// With `--last`, write each tarball under this directory (created if missing; default: cwd).
    #[arg(short = 'd', long, value_name = "DIR", conflicts_with = "baseline")]
    out_dir: Option<PathBuf>,
    /// minisign secret key used to sign MANIFEST.json (writes MANIFEST.json.minisig).
    /// For non-interactive use (CI), generate the key with `minisign -G -W`.
    #[arg(long, value_name = "PATH")]
    sign_key: Option<PathBuf>,
    /// minisign binary name/path.
    #[arg(long, default_value = "minisign")]
    minisign_bin: String,
    /// href of the OSCAL Assessment Plan (SAP) the assessment results answer,
    /// e.g. the plan exported from your GRC platform. Written to `import-ap`.
    #[arg(long, value_name = "HREF", conflicts_with = "baseline")]
    import_ap: Option<String>,
    /// Include system prompts verbatim in run.json and report.md. By default, system-prompt
    /// messages are replaced by their SHA-256 digest and prompt-audit rewrites are omitted.
    #[arg(long, default_value_t = false, conflicts_with = "baseline")]
    include_prompt: bool,
    /// Reviewer verdicts on framework controls for this run (JSON). Validated against the run,
    /// then packaged as reviewer-mappings.json with a Markdown rendering.
    #[arg(long, value_name = "JSON", conflicts_with_all = ["baseline", "last"])]
    reviewer_mappings: Option<PathBuf>,
    /// Supplementary file to carry in the bundle (repeatable), such as a separate report.
    /// Copied unchanged to attachments/<file name> and hashed in MANIFEST.json, so
    /// `agc verify` fails if it is edited. evidence.json and the attestation don't cover it.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["baseline", "last"])]
    attach: Vec<PathBuf>,
}

/// Optional settings for an export beyond run selection.
#[derive(Default)]
pub(crate) struct ExportOptions<'a> {
    /// Sign MANIFEST.json with this minisign key.
    pub sign: Option<SignOptions<'a>>,
    /// OSCAL `import-ap` href for assessment-results.oscal.json.
    pub import_ap: Option<&'a str>,
    /// Disclose system prompts verbatim instead of their digests (spec INV-7).
    pub include_prompt: bool,
    pub include_responses: bool,
    /// Reviewer mappings to validate against the run and package.
    pub reviewer_mappings: Option<&'a Path>,
    /// Supplementary files to copy under `attachments/` and list in MANIFEST.json.
    pub attachments: &'a [PathBuf],
}

/// Manifest-signing settings for an export.
pub(crate) struct SignOptions<'a> {
    pub secret_key: &'a Path,
    pub minisign_bin: &'a str,
}

const EXPORT_LAST_MAX: usize = 50;

pub fn run_export(args: ExportArgs, globals: &GlobalOptions) -> i32 {
    let json = globals.json;
    let opts = ExportOptions {
        include_responses: args.include_responses,
        sign: args.sign_key.as_deref().map(|secret_key| SignOptions {
            secret_key,
            minisign_bin: args.minisign_bin.as_str(),
        }),
        import_ap: args.import_ap.as_deref(),
        include_prompt: args.include_prompt,
        reviewer_mappings: args.reviewer_mappings.as_deref(),
        attachments: &args.attach,
    };
    let run_id = args.run_id_positional.as_ref();
    let archives = args.evidence_dir.is_some()
        || (args.crosswalk.baseline.is_none() && !args.crosswalk.evidence.is_empty());
    let history = args.last.is_some() && args.out.is_some();
    if args.crosswalk.baseline.is_some()
        && !args.crosswalk.evidence.is_empty()
        && args.crosswalk.minisign_pubkey.is_none()
    {
        let msg = "--baseline with --evidence requires --minisign-pubkey";
        if json {
            JsonOutput::err("export", JsonError::new("invalid_args", msg)).print();
        } else {
            eprintln!("error: {msg}");
        }
        return ExitCode::ValidationFailed.as_i32();
    }
    if (archives
        && (args.last.is_some()
            || args.out_dir.is_some()
            || args.include_prompt
            || args.import_ap.is_some()
            || args.reviewer_mappings.is_some()
            || args.crosswalk.minisign_pubkey.is_some()
            || args.crosswalk.accept_untrusted_ed25519))
        || ((args.plan.is_some() || args.reviews.is_some())
            && !(archives || history && args.last != Some(1)))
        || (history && run_id.is_some())
    {
        let msg = "use --evidence-dir or repeated --evidence for archives, or --last N --out FILE for history. Plans and reviews require multiple runs";
        if json {
            JsonOutput::err("export", JsonError::new("invalid_args", msg)).print();
        } else {
            eprintln!("error: {msg}");
        }
        return ExitCode::ValidationFailed.as_i32();
    }
    if !archives
        && args.crosswalk.baseline.is_none()
        && (history && args.last == Some(1)
            || run_id.is_some() && args.last.is_none() && args.out_dir.is_none())
    {
        return export_one(run_id.map(String::as_str), args.out.as_deref(), &opts, json);
    }
    if archives || history || args.crosswalk.baseline.is_some() {
        let result = if history {
            export_history(&args, &opts)
        } else if archives {
            super::carousel::export(
                &args.crosswalk.evidence,
                args.evidence_dir.as_deref(),
                args.plan.as_deref(),
                args.reviews.as_deref(),
                args.out.as_deref(),
                &opts,
            )
        } else {
            super::crosswalk::generate(
                &args.crosswalk,
                run_id.map(String::as_str),
                &args.minisign_bin,
            )
            .and_then(|reports| {
                super::crosswalk::write_bundle(&reports, args.out.as_deref(), opts.sign.as_ref())
            })
        };
        return match result {
            Ok(path) => {
                if json {
                    JsonOutput::ok("export", serde_json::json!({"paths": [path]})).print();
                } else {
                    println!("created {}", diagnostic(&path.to_string_lossy()));
                }
                ExitCode::Ok.as_i32()
            }
            Err(err) => {
                if json {
                    JsonOutput::err("export", JsonError::new("runtime_error", diagnostic(&err)))
                        .print();
                } else {
                    eprintln!("error: {}", diagnostic(&err));
                }
                ExitCode::RuntimeError.as_i32()
            }
        };
    }

    match (run_id, args.last) {
        (Some(_), Some(_)) => {
            if json {
                JsonOutput::err(
                    "export",
                    JsonError::new(
                        "invalid_args",
                        "specify either RUN_ID or --last N, not both",
                    ),
                )
                .print();
            } else {
                eprintln!("error: specify either RUN_ID or --last N, not both");
            }
            ExitCode::RuntimeError.as_i32()
        }
        (None, None) => {
            if json {
                JsonOutput::err(
                    "export",
                    JsonError::new("invalid_args", "specify RUN_ID or --last N").with_suggestions(
                        vec!["Example: agc export --last 5 --out-dir ./evidence".to_string()],
                    ),
                )
                .print();
            } else {
                eprintln!(
                    "error: specify RUN_ID or --last N (e.g. export --last 5 --out-dir ./evidence)"
                );
            }
            ExitCode::RuntimeError.as_i32()
        }
        (Some(_), None) => {
            let msg = "--out-dir is only valid with --last";
            if json {
                JsonOutput::err("export", JsonError::new("invalid_args", msg)).print()
            } else {
                eprintln!("error: {msg}")
            }
            ExitCode::RuntimeError.as_i32()
        }
        (None, Some(n)) => match export_last_n(n, args.out_dir.as_deref(), &opts) {
            Ok(paths) => {
                if json {
                    let strs: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                    JsonOutput::ok("export", serde_json::json!({ "paths": strs })).print();
                } else {
                    if paths.is_empty() {
                        println!("no runs recorded");
                    }
                    for path in paths {
                        println!("created {}", diagnostic(&path.to_string_lossy()));
                    }
                }
                ExitCode::Ok.as_i32()
            }
            Err(err) => {
                if json {
                    JsonOutput::err("export", JsonError::new("runtime_error", diagnostic(&err)))
                        .print();
                } else {
                    eprintln!("error: {}", diagnostic(&err));
                }
                ExitCode::RuntimeError.as_i32()
            }
        },
    }
}

/// Single-run export success payload. Both fields are required. The sole
/// path names the newly published archive and run_id is the full history key.
/// For example, `agc export --last 1 --out evidence.tar.gz` returns one receipt.
/// An ambiguous prefix or existing destination returns runtime_error instead.
/// Choose the full ID and a fresh path. See saved_failure in tests/reliability.rs.
#[derive(serde::Serialize)]
struct ExportReceipt {
    paths: [PathBuf; 1],
    run_id: String,
}

fn export_one(
    run_id: Option<&str>,
    out: Option<&Path>,
    opts: &ExportOptions<'_>,
    json: bool,
) -> i32 {
    let result = (|| {
        let run = match run_id {
            Some(id) => {
                fetch_with_capture(id, opts.include_responses).map_err(|e| e.to_string())?
            }
            None => {
                let listing = inspect_keys(1)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .next()
                    .ok_or("no runs recorded")?;
                selected(&listing.id, opts)?
            }
        };
        let id = run.id.0.clone();
        package(run, out, opts).map(|path| (id, path))
    })();
    match result {
        Ok((id, path)) => {
            if json {
                JsonOutput::ok(
                    "export",
                    ExportReceipt {
                        paths: [path],
                        run_id: id,
                    },
                )
                .print();
            } else {
                let ui = Layout::stdout();
                println!("{}", ui.status(Mark::Pass, &format!("Exported run {id}")));
                let name = path.to_string_lossy();
                if !name.starts_with('-')
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
                {
                    println!("  {}", ui.command(&format!("agc verify {name}")));
                } else {
                    println!("{}", ui.field("Archive", &name, None));
                }
            }
            0
        }
        Err(err) => {
            let message = diagnostic(&err);
            if json {
                JsonOutput::err("export", JsonError::new("runtime_error", message)).print()
            } else {
                eprintln!("error: {message}")
            }
            ExitCode::RuntimeError.as_i32()
        }
    }
}

fn infer_domain_from_skill(skill: Option<&str>) -> Option<&'static str> {
    let lo = skill?.to_lowercase();
    if lo.contains("healthcare")
        || lo.contains("hipaa")
        || lo.contains("phi")
        || lo.contains("clinical")
        || lo.contains("medical")
    {
        Some("healthcare")
    } else {
        None
    }
}

fn export_history(args: &ExportArgs, opts: &ExportOptions<'_>) -> Result<PathBuf, String> {
    let n = args.last.unwrap();
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let member = ExportOptions {
        include_responses: opts.include_responses,
        include_prompt: opts.include_prompt,
        import_ap: opts.import_ap,
        ..Default::default()
    };
    let files = export_last_n(n, Some(temp.path()), &member)?;
    super::carousel::export(
        &files,
        None,
        args.plan.as_deref(),
        args.reviews.as_deref(),
        args.out.as_deref(),
        opts,
    )
}

fn export_last_n(
    n: usize,
    out_dir: Option<&Path>,
    opts: &ExportOptions<'_>,
) -> Result<Vec<PathBuf>, String> {
    if n == 0 || n > EXPORT_LAST_MAX {
        return Err(format!(
            "--last N must be between 1 and {EXPORT_LAST_MAX} (got {n})"
        ));
    }
    let listings = inspect_keys(n).map_err(|e| e.to_string())?;
    if listings.is_empty() {
        return Ok(Vec::new());
    }
    if listings.len() < n {
        eprintln!(
            "note: only {} run(s) in history (requested {})",
            listings.len(),
            n
        );
    }
    let base = out_dir.unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    for listing in listings {
        let path = base.join(format!("agentcarousel-evidence-{}.tar.gz", listing.id));
        paths.push(package(selected(&listing.id, opts)?, Some(&path), opts)?);
    }
    Ok(paths)
}

/// Written to REDACTION_POLICY.md in every evidence pack. Keep in step with the
/// patterns in `runner/tracer.rs`.
const REDACTION_POLICY: &str = "\
Redaction policy

Before a run is stored, and again whenever a stored run is read for display,
export, or upload, agentcarousel replaces recognisable credentials with
[REDACTED] in trace outputs, tool-call arguments and results, and case error
messages. Detected shapes: OpenAI, Anthropic and OpenRouter `sk-` keys, Google
`AIza` API keys, GitHub tokens (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`,
`github_pat_`), AWS access key ids, `Bearer` authorization values, and API keys
passed as URL query parameters (`key`, `api_key`, `apikey`, `access_token`,
`token`).

Redaction is pattern-based and best effort: credentials in other formats are not
detected. System prompts are replaced by their SHA-256 digest unless the export
was made with --include-prompt; other case inputs and agent outputs are included
as recorded.
";

pub(super) fn diagnostic(s: &str) -> String {
    safe(&crate::runner::SecretScrubber.scrub_string(s).0)
}

// A listing or just-completed run is already resolved. Never retry a missing
// exact key as a prefix, even when another run now shares it.
fn selected(id: &str, opts: &ExportOptions<'_>) -> Result<Run, String> {
    inspect_run(history_path(), id, opts.include_responses)
        .map_err(|e| e.to_string())?
        .filter(|run| run.id.0 == id)
        .ok_or_else(|| "Selected run is missing or its identity changed.".into())
}

/// Package the completed observation itself without another history lookup.
/// Automatic exports always omit extra replies and system prompt text.
pub(super) fn completed(run: &Run, out: &Path) -> Result<(), String> {
    package(
        crate::reporters::prepare_run(run.clone(), false),
        Some(out),
        &ExportOptions::default(),
    )
    .map(|_| ())
}

fn package(run: Run, out: Option<&Path>, opts: &ExportOptions<'_>) -> Result<PathBuf, String> {
    super::results::check_saved(&run)?;
    if run.id.0.is_empty()
        || run.id.0.contains(['/', '\\', ':'])
        || run.id.0.chars().any(char::is_control)
    {
        return Err("Invalid archive run ID".into());
    }
    let attachments = attachment_names(opts.attachments)?;

    let run = if opts.include_prompt {
        run
    } else {
        redact_prompt_material(run)
    };
    let run_id = &run.id.0;
    let responses = run
        .cases
        .iter()
        .filter_map(|c| c.metrics.rotations_v1.as_ref())
        .flat_map(|r| &r.attempts)
        .filter_map(|a| a.diagnostics.as_ref())
        .filter(|d| d.response.is_some())
        .count();
    if opts.include_responses {
        if responses == 0 {
            eprintln!("No captured replies available for this run. To retain them next time, run agc carousel --capture-responses.");
        } else {
            eprintln!("Including {responses} captured replies. Scrubbing may miss sensitive data. Review before sharing.");
        }
    }
    // Concurrent exports of the same run may have different disclosure settings.
    let staging = tempfile::tempdir().map_err(|err| err.to_string())?;
    let root = staging.path().to_path_buf();

    let run_json_path = root.join("run.json");
    write_json(&run_json_path, &run)?;
    write_scope_profile(&root, &run)?;
    write_assurance_documents(&root, &run, opts.include_prompt)?;

    let bundle_lock_path = root.join("fixture_bundle.lock");
    let schema_hash = fixture_schema_sha256();
    let bundle_lock = json!({
        "fixture_bundle_id": run.fixture_bundle_id,
        "fixture_bundle_version": run.fixture_bundle_version,
        "schema_hash": schema_hash
    });
    write_json(&bundle_lock_path, &bundle_lock)?;

    let env_path = root.join("environment_fingerprint.json");
    let mut env_payload = serde_json::Map::new();
    env_payload.insert(
        "agentcarousel_version".to_string(),
        json!(run.agentcarousel_version),
    );
    // The run records the version that executed it; reports in the bundle are written at export,
    // possibly by a later version.
    env_payload.insert(
        "exported_with_agentcarousel_version".to_string(),
        json!(env!("CARGO_PKG_VERSION")),
    );
    env_payload.insert("os".to_string(), json!(std::env::consts::OS));
    env_payload.insert("arch".to_string(), json!(std::env::consts::ARCH));
    env_payload.insert("rust_version".to_string(), json!("unknown"));
    env_payload.insert("timestamp_utc".to_string(), json!(Utc::now().to_rfc3339()));
    env_payload.insert("git_sha".to_string(), json!(run.git_sha));
    env_payload.insert(
        "fixture_bundle_id".to_string(),
        json!(run.fixture_bundle_id),
    );
    env_payload.insert(
        "fixture_bundle_version".to_string(),
        json!(run.fixture_bundle_version),
    );
    if let Ok(v) = std::env::var("GITHUB_REF") {
        let t = v.trim();
        if !t.is_empty() {
            env_payload.insert("github_ref".to_string(), json!(t));
        }
    }
    if let Ok(v) = std::env::var("GITHUB_RUN_ID") {
        let t = v.trim();
        if !t.is_empty() {
            env_payload.insert("github_run_id".to_string(), json!(t));
        }
    }
    write_json(&env_path, &serde_json::Value::Object(env_payload))?;

    let redaction_path = root.join("REDACTION_POLICY.md");
    let mut file = fs::File::create(&redaction_path).map_err(|err| err.to_string())?;
    writeln!(file, "{REDACTION_POLICY}\nAdditional captured replies included: {responses}. Representative outputs may still contain sensitive data.")
        .map_err(|err| err.to_string())?;

    // Compute compliance metrics for this run's skill and embed in the tarball.
    let skill = run.skill_or_agent.as_deref();
    let (effective_skill, metrics_results, runs_analyzed) =
        super::metrics::compute_metrics_for_export(&run, infer_domain_from_skill(skill));
    let metrics_json_path = root.join("metrics.json");
    let metrics_json_payload = json!({
        "generated_at": Utc::now().to_rfc3339(),
        "skill": effective_skill.as_deref().unwrap_or("all skills"),
        "analysis_window_runs": runs_analyzed,
        "metrics": metrics_results
            .iter()
            .map(|m| json!({
                "id": m.id,
                "title": m.title,
                "domain": m.domain,
                "score_0_to_100": m.score_0_to_100,
                "grade": m.grade,
                "finding": m.finding,
                "sample_size": m.sample_size,
                "detail": m.detail,
                "framework_controls": m.framework_controls,
            }))
            .collect::<Vec<_>>()
    });
    write_json(&metrics_json_path, &metrics_json_payload)?;

    let metrics_section = super::metrics::render_metrics_to_markdown(
        &metrics_results,
        effective_skill.as_deref(),
        runs_analyzed,
    );

    let report_md_path = root.join("report.md");
    let report_md = render_markdown_report(&run, &metrics_section);
    let mut file = fs::File::create(&report_md_path).map_err(|err| err.to_string())?;
    file.write_all(report_md.as_bytes())
        .map_err(|err| err.to_string())?;

    // Compliance artifacts: per-framework Markdown reports + OSCAL Assessment Results.
    let compliance_runs = std::slice::from_ref(&run);
    const COMPLIANCE_FRAMEWORKS: &[&str] = &["nist-ai-rmf", "eu-ai-act", "iso-42001"];
    const OPT_IN_COMPLIANCE_FRAMEWORKS: &[&str] = &["aiuc-1", "chai"];
    // Load registry once for all framework scoring in this loop.
    let registry = super::compliance_mappings::load_framework_registry();
    // Reviewer determinations are validated before any report is written, so the reports and
    // OSCAL results can show them.
    let reviewer = opts
        .reviewer_mappings
        .map(|source| super::reviewer_mappings::load(source, &root, &run.id.0, &registry))
        .transpose()?;
    let determinations = reviewer
        .as_ref()
        .map(super::reviewer_mappings::Loaded::determinations)
        .unwrap_or_default();
    let mut report_status = std::collections::BTreeMap::new();
    // Opt-in crosswalks are only written when the scored runs carry the
    // framework's tags, so bundles that never use a crosswalk don't mention it.
    let uses_framework = |fw: &str| {
        let prefix = format!("{fw}:");
        compliance_runs
            .iter()
            .flat_map(|r| &r.cases)
            .any(|c| c.tags.iter().any(|t| t.starts_with(&prefix)))
            || determinations
                .iter()
                .any(|d| d.framework == fw && !d.catalog_controls.is_empty())
    };
    let frameworks = COMPLIANCE_FRAMEWORKS.iter().chain(
        OPT_IN_COMPLIANCE_FRAMEWORKS
            .iter()
            .filter(|fw| uses_framework(fw)),
    );
    for fw in frameworks {
        let scores = super::compliance_mappings::compute_control_scores_with_registry(
            &registry,
            compliance_runs,
            fw,
            skill,
            None,
        );
        for score in super::compliance_mappings::collapse_scores(&scores) {
            let status = super::metrics::report_status(&score, &determinations);
            report_status.insert(
                (fw.to_string(), score.control.control_id.clone()),
                status.label().to_owned(),
            );
        }
        let md =
            super::metrics::render_framework_compliance_report(&scores, fw, skill, &determinations);
        fs::write(root.join(format!("compliance_{fw}.md")), md).map_err(|err| err.to_string())?;
    }
    // OSCAL Assessment Results — use the first framework's scores as the primary artifact.
    let oscal_scores = super::compliance_mappings::compute_control_scores_with_registry(
        &registry,
        compliance_runs,
        COMPLIANCE_FRAMEWORKS[0],
        skill,
        None,
    );
    let oscal_json = super::metrics::serialize_assessment_results(
        &oscal_scores,
        COMPLIANCE_FRAMEWORKS[0],
        skill,
        run_id,
        compliance_runs,
        opts.import_ap,
        &determinations,
    );
    let oscal_path = root.join("assessment-results.oscal.json");
    let mut f = fs::File::create(&oscal_path).map_err(|err| err.to_string())?;
    f.write_all(oscal_json.as_bytes())
        .map_err(|err| err.to_string())?;

    if let Some(reviewer) = &reviewer {
        reviewer.write(&root, &report_status)?;
    }
    copy_attachments(&root, &attachments)?;

    let manifest_path = root.join("MANIFEST.json");
    let manifest = build_manifest(&root)?;
    let manifest_violations =
        super::assurance::schema_violations(super::assurance::DocKind::Manifest, &manifest);
    if let Some(first) = manifest_violations.first() {
        return Err(format!(
            "internal error: MANIFEST.json is nonconformant: {first}"
        ));
    }
    write_json(&manifest_path, &manifest)?;
    if let Some(sign) = opts.sign.as_ref() {
        super::minisign::sign_file(
            sign.minisign_bin,
            sign.secret_key,
            &manifest_path,
            &format!("agentcarousel evidence manifest run_id:{run_id}"),
        )
        .map_err(|err| err.to_string())?;
    }

    let out_path = out
        .map(|path| path.to_path_buf())
        .unwrap_or_else(|| PathBuf::from(format!("agentcarousel-evidence-{run_id}.tar.gz")));
    let mut archive = temporary(&out_path)?;
    let encoder = GzEncoder::new(&mut archive, Compression::default());
    let mut tar = Builder::new(encoder);
    tar.append_dir_all(format!("agentcarousel-evidence-{run_id}"), &root)
        .map_err(|err| err.to_string())?;
    tar.into_inner()
        .and_then(|gz| gz.finish())
        .map_err(|e| e.to_string())?;
    archive
        .persist_noclobber(&out_path)
        .map_err(|e| e.to_string())?;
    Ok(out_path)
}

pub(super) fn temporary(out: &Path) -> Result<tempfile::NamedTempFile, String> {
    let parent = out.parent().ok_or("missing output directory")?;
    if parent.is_symlink() {
        return Err("refusing linked output directory".into());
    }
    tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())
}

/// Withhold prompt text from an exported run (spec INV-7): replace every system-role input
/// message with a digest marker and drop prompt-audit rewrites, which reproduce prompt.md text.
/// The local history copy is untouched.
pub(crate) fn redact_prompt_material(mut run: Run) -> Run {
    for case in &mut run.cases {
        for msg in &mut case.input {
            if msg.role == Role::System {
                msg.content = system_prompt_marker(&msg.content);
            }
        }
    }
    if let Some(audit) = run.prompt_audit.as_mut() {
        audit.suggested_implementations.clear();
        audit.suggested_locations.clear();
    }
    run
}

/// Marker substituted for withheld system-prompt content.
pub(crate) fn system_prompt_marker(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!(
        "[system prompt withheld; sha256:{}]",
        hex_lower(hasher.finalize().as_ref())
    )
}

fn render_markdown_report(run: &Run, metrics_section: &str) -> String {
    use std::fmt::Write as _;
    let mut md = String::new();

    let text = |v: &str| {
        diagnostic(v)
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('`', "&#96;")
            .replace('[', "&#91;")
            .replace(']', "&#93;")
            .replace('|', "&#124;")
    };
    let skill = text(run.skill_or_agent.as_deref().unwrap_or("unknown"));
    let _ = writeln!(md, "# agentcarousel Evidence Report — {skill}");
    let _ = writeln!(md);
    let _ = writeln!(md, "**Run ID:** {}", text(&run.id.0));
    if let Some(cmd_line) = run.summary.command_line.as_ref() {
        let _ = writeln!(md, "**Command:** `{}`", text(cmd_line));
    } else {
        let _ = writeln!(md, "**Command:** {}", text(&run.command));
    }
    let _ = writeln!(
        md,
        "**Started:** {}",
        run.started_at.format("%Y-%m-%d %H:%M:%S UTC")
    );
    if let Some(finished) = run.finished_at {
        let _ = writeln!(
            md,
            "**Finished:** {}",
            finished.format("%Y-%m-%d %H:%M:%S UTC")
        );
    }
    let _ = writeln!(
        md,
        "**agentcarousel version:** {}",
        text(&run.agentcarousel_version)
    );
    let _ = writeln!(md);

    let s = &run.summary;
    let _ = writeln!(md, "## Summary");
    let _ = writeln!(md);

    let ui = Layout::plain(100);
    if let Some(report) = &s.reliability {
        for line in super::results::display(report, ui).lines() {
            let _ = writeln!(md, "    {line}");
        }
    } else {
        let result_icon = if s.total > 0 && s.passed == s.total {
            "✅"
        } else if s.failed > 0 || s.errored > 0 || s.timed_out > 0 {
            "❌"
        } else {
            "⚠️"
        };

        let _ = writeln!(
            md,
            "{result_icon} **{}/{} passed** {}",
            s.passed,
            s.total,
            ui.rate(s.passed as u64, s.total as u64)
        );
        let _ = writeln!(md);
    }
    let _ = writeln!(md, "\n### Recorded case statuses (including exclusions)\n");
    let _ = writeln!(md, "| Metric | Value |");
    let _ = writeln!(md, "|--------|-------|");
    let _ = writeln!(md, "| Total | {} |", s.total);
    let _ = writeln!(md, "| Passed | {} |", s.passed);
    let _ = writeln!(md, "| Failed | {} |", s.failed);
    if s.needs_human_review > 0 {
        let _ = writeln!(md, "| Needs human review | {} |", s.needs_human_review);
    }
    if s.errored > 0 {
        let _ = writeln!(md, "| Errored | {} |", s.errored);
    }
    if s.timed_out > 0 {
        let _ = writeln!(md, "| Timed out | {} |", s.timed_out);
    }
    if let Some(eff) = s.mean_effectiveness_score {
        let _ = writeln!(md, "| Effectiveness score | {eff:.2} / 1.00 |");
    }
    let _ = writeln!(md, "| Mean latency | {:.0}ms |", s.mean_latency_ms);
    if let (Some(p50), Some(p95), Some(p99)) =
        (s.latency_p50_ms, s.latency_p95_ms, s.latency_p99_ms)
    {
        let _ = writeln!(
            md,
            "| Latency p50 / p95 / p99 | {p50:.0}ms / {p95:.0}ms / {p99:.0}ms |"
        );
    }
    let _ = writeln!(md);

    let token_pair = |input: Option<u64>, output: Option<u64>| {
        let count = |v: Option<u64>| v.map_or_else(|| "unavailable".to_owned(), |n| n.to_string());
        (input.is_some() || output.is_some())
            .then(|| format!("{} in / {} out", count(input), count(output)))
    };
    // Models section
    if s.generator_model.is_some() || s.judge_model.is_some() {
        let _ = writeln!(md, "### Models");
        let _ = writeln!(md);
        if let Some(gen_model) = s.generator_model.as_ref() {
            let gen_tokens = token_pair(s.tokens_in, s.tokens_out)
                .map(|pair| format!("  ({pair} tokens)"))
                .unwrap_or_default();
            let gen_cost = s
                .gen_cost_usd
                .map(|c| format!("  · ${c:.4}"))
                .unwrap_or_default();
            let gen_model = text(gen_model);
            let _ = writeln!(md, "- **Generator:** `{gen_model}`{gen_tokens}{gen_cost}");
        }
        if let Some(judge_model) = s.judge_model.as_ref() {
            let judge_tokens = token_pair(s.judge_tokens_in, s.judge_tokens_out)
                .map(|pair| format!("  ({pair} tokens)"))
                .unwrap_or_default();
            let judge_cost = s
                .judge_cost_usd
                .map(|c| format!("  · ${c:.4}"))
                .unwrap_or_default();
            let judge_model = text(judge_model);
            let _ = writeln!(md, "- **Judge:** `{judge_model}`{judge_tokens}{judge_cost}");
        }
        if let Some(total_cost) = s.total_cost_usd {
            let _ = writeln!(md, "- **Total cost:** ${total_cost:.4}");
        }
        let _ = writeln!(md);
    } else {
        if let Some(pair) = token_pair(s.tokens_in, s.tokens_out) {
            let _ = writeln!(md, "- Generator tokens: {pair}");
        }
        if let Some(pair) = token_pair(s.judge_tokens_in, s.judge_tokens_out) {
            let _ = writeln!(md, "- Judge tokens: {pair}");
        }
        if let Some(cost) = s.gen_cost_usd {
            let _ = writeln!(md, "- Generator cost: ${cost:.4}");
        }
        if let Some(cost) = s.judge_cost_usd {
            let _ = writeln!(md, "- Judge cost: ${cost:.4}");
        }
        if let Some(cost) = s.total_cost_usd {
            let _ = writeln!(md, "- Total cost: ${cost:.4}");
        }
        let _ = writeln!(md);
    }

    if let Some(tally) = super::severity::failed_tally(&run.cases) {
        let _ = writeln!(md, "### Open findings by severity");
        let _ = writeln!(md);
        let _ = writeln!(md, "AgentCarousel severity scale, set per case by the suite author: P0 critical, P1 major, P2 significant, P3 minor.");
        let _ = writeln!(md);
        let _ = writeln!(md, "| P0 | P1 | P2 | P3 | Unrated |");
        let _ = writeln!(md, "|----|----|----|----|---------|");
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} | {} |",
            tally.p0, tally.p1, tally.p2, tally.p3, tally.unrated
        );
        let _ = writeln!(md);
    }

    let _ = writeln!(md, "---");
    let _ = writeln!(md);
    let _ = writeln!(md, "## Evaluation Scope and Limitations");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "These results describe only the cases and configuration recorded for this run."
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "They do not establish performance for:");
    let _ = writeln!(md);
    let _ = writeln!(md, "- Other model versions or provider updates");
    let _ = writeln!(md, "- Changes to the system prompt or workflow");
    let _ = writeln!(
        md,
        "- Deployments that differ from the tested configuration"
    );
    let _ = writeln!(md, "- Scenarios outside the tested cases");
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "Re-evaluate material changes before relying on these results in a new configuration."
    );
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "This report is not a certification. A package signature authenticates the signed manifest, not the completion of domain-expert review. Any expert review or required re-evaluation date must be supported by a separate record describing its scope."
    );
    let _ = writeln!(md);
    let _ = writeln!(md, "---");
    let _ = writeln!(md);
    md.push_str(metrics_section);
    let _ = writeln!(md, "---");
    let _ = writeln!(md);
    let _ = writeln!(md, "## Cases");
    let _ = writeln!(md);

    for case in &run.cases {
        let id = text(&case.case_id.0);
        let (status_icon, status_label) = match case.status {
            CaseStatus::Passed => ("✅", "Passed"),
            CaseStatus::Failed => ("❌", "Failed"),
            CaseStatus::Error => ("⚠️", "Error"),
            CaseStatus::TimedOut => ("⏱️", "Timed Out"),
            CaseStatus::Skipped => ("⏭️", "Skipped"),
            CaseStatus::Flaky => ("⚠️", "Flaky"),
            CaseStatus::NeedsHumanReview => ("🔎", "Needs human review"),
        };
        let latency_ms = case.metrics.total_latency_ms;
        let eff_str = case
            .eval_scores
            .as_ref()
            .map(|s| format!(" · effectiveness {:.2}", s.effectiveness_score))
            .unwrap_or_default();
        let _ = writeln!(
            md,
            "### {status_icon} {id}  <sup>{status_label} · {latency_ms}ms{eff_str}</sup>"
        );
        let _ = writeln!(md);

        if !case.input.is_empty() {
            let _ = writeln!(md, "**Input:**");
            let _ = writeln!(md);
            for msg in &case.input {
                let role = match msg.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "system",
                    Role::Tool => "tool",
                };
                let _ = writeln!(md, "**[{role}]**");
                for line in msg.content.trim().lines() {
                    let _ = writeln!(md, "> {}", text(line));
                }
                let _ = writeln!(md);
            }
        }

        if let Some(reply) = case.trace.final_output.as_ref() {
            let reply = reply.trim();
            if !reply.is_empty() {
                let _ = writeln!(md, "**Agent replied:**");
                let _ = writeln!(md);
                for line in reply.lines() {
                    let _ = writeln!(md, "> {}", text(line));
                }
                let _ = writeln!(md);
            }
        }

        if let Some(scores) = case.eval_scores.as_ref() {
            if !scores.rubric_scores.is_empty() {
                let _ = writeln!(md, "**Rubric:**");
                let _ = writeln!(md);
                let _ = writeln!(md, "|  | Criterion | Score | Weight |");
                let _ = writeln!(md, "|--|-----------|-------|--------|");
                for rs in &scores.rubric_scores {
                    let icon = if rs.score >= 0.9 {
                        "✅"
                    } else if rs.score >= 0.5 {
                        "⚠️"
                    } else {
                        "❌"
                    };
                    let _ = writeln!(
                        md,
                        "| {icon} | {} | {:.2} | {:.2} |",
                        text(&rs.rubric_id),
                        rs.score,
                        rs.weight
                    );
                }
                let _ = writeln!(md);
            }
            if let Some(rationale) = scores.judge_rationale.as_ref() {
                let rationale = rationale.trim();
                if !rationale.is_empty() {
                    let _ = writeln!(md, "**Judge:** {}", text(rationale));
                    let _ = writeln!(md);
                }
            }
            let case_result_icon = match case.status {
                CaseStatus::Passed => "✅",
                CaseStatus::Failed => "❌",
                _ => "⚠️",
            };
            let _ = writeln!(
                md,
                "{case_result_icon} **Effectiveness: {:.2}**",
                scores.effectiveness_score
            );
            let _ = writeln!(md);
        }

        if let Some(err) = case.error.as_ref() {
            if !err.is_empty() {
                let _ = writeln!(md, "**Error:** {}", text(err));
                let _ = writeln!(md);
            }
        }

        let _ = writeln!(md, "---");
        let _ = writeln!(md);
    }

    md
}

pub(super) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let payload = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    let mut file = fs::File::create(path).map_err(|err| err.to_string())?;
    file.write_all(payload.as_bytes())
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn fixture_schema_sha256() -> String {
    let mut hasher = Sha256::new();
    hasher.update(SKILL_DEFINITION_SCHEMA.as_bytes());
    format!("sha256:{}", hex_lower(hasher.finalize().as_ref()))
}

pub(super) fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("sha256:{}", hex_lower(hasher.finalize().as_ref())))
}

/// Write `evidence.json` and `attestation.intoto.json` (assurance spec v0.1), plus
/// `prompt.md` when disclosure was requested and the recorded digest still matches.
/// Runs recorded before run subjects existed get neither document; a note says why.
/// Copy the fixture's scope profile (`scope.yaml` next to the fixture) into the
/// bundle as `scope.json`. The profile is read at export time. A profile with
/// errors is left out, with a note, rather than exported as evidence.
fn write_scope_profile(root: &Path, run: &Run) -> Result<(), String> {
    let Some(subject) = run.subject.as_ref() else {
        return Ok(());
    };
    let mut dirs: Vec<PathBuf> = subject
        .fixture_files
        .iter()
        .filter_map(|f| Path::new(&f.path).parent().map(Path::to_path_buf))
        .collect();
    dirs.sort();
    dirs.dedup();
    let Some(scope_path) = dirs
        .iter()
        .find_map(|dir| super::scope::find_scope_file(dir))
    else {
        return Ok(());
    };
    let profile = match super::scope::load_scope(&scope_path) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("note: scope profile not exported: {err}");
            return Ok(());
        }
    };
    let issues = super::scope::check_profile(&profile, None);
    if !issues.errors.is_empty() {
        eprintln!(
            "note: scope profile not exported ({}): {}",
            scope_path.display(),
            issues.errors.join("; ")
        );
        return Ok(());
    }
    write_json(&root.join(super::scope::SCOPE_BUNDLE_FILE), &profile)
}

fn write_assurance_documents(root: &Path, run: &Run, include_prompt: bool) -> Result<(), String> {
    use super::assurance;
    let recorded_prompt = run.subject.as_ref().and_then(|s| s.system_prompt.as_ref());
    let system_prompt = match recorded_prompt {
        None => "not_applicable",
        Some(prompt) if include_prompt => {
            let source = Path::new(&prompt.path);
            match sha256_file_hex(source) {
                Ok(digest) if digest == prompt.sha256 => {
                    fs::copy(source, root.join("prompt.md")).map_err(|err| err.to_string())?;
                    "included"
                }
                _ => {
                    eprintln!(
                        "note: {} changed or is missing since the run; prompt not included",
                        prompt.path
                    );
                    "digest_only"
                }
            }
        }
        Some(_) => "digest_only",
    };
    let disclosure = assurance::Disclosure {
        system_prompt,
        test_inputs: if include_prompt {
            "included"
        } else {
            "redacted"
        },
    };
    let evidence = match assurance::build_evidence(run, disclosure) {
        Ok(evidence) => evidence,
        Err(reason) => {
            eprintln!("note: {reason}");
            return Ok(());
        }
    };
    let evidence_path = root.join(assurance::EVIDENCE_FILE);
    write_json(&evidence_path, &evidence)?;
    let mut digests = std::collections::BTreeMap::new();
    for name in [assurance::EVIDENCE_FILE, "run.json"] {
        digests.insert(name.to_string(), sha256_file_hex(&root.join(name))?);
    }
    // The scope profile is attested alongside the evidence when present.
    let scope = root.join(super::scope::SCOPE_BUNDLE_FILE);
    if scope.exists() {
        digests.insert(
            super::scope::SCOPE_BUNDLE_FILE.to_string(),
            sha256_file_hex(&scope)?,
        );
    }
    let documents: Vec<(String, String)> = digests
        .iter()
        .map(|(path, digest)| (path.clone(), digest.clone()))
        .collect();
    let statement = assurance::build_statement(&evidence, &documents);
    let violations = assurance::conformance_violations(&evidence, &statement, &digests);
    if !violations.is_empty() {
        let list: Vec<String> = violations.iter().map(ToString::to_string).collect();
        return Err(format!(
            "internal error: generated assurance evidence is nonconformant: {}",
            list.join("; ")
        ));
    }
    write_json(&root.join(assurance::STATEMENT_FILE), &statement)
}

/// Folder inside the bundle that holds files added with `--attach`.
pub(crate) const ATTACHMENTS_DIR: &str = "attachments";

/// Pair each `--attach` path with the name it gets under `attachments/`: its file name.
/// Every path must be a regular file, and no two may share a file name.
pub(super) fn attachment_names(paths: &[PathBuf]) -> Result<Vec<(&Path, String)>, String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for path in paths {
        if !path.is_file() {
            return Err(format!(
                "--attach {}: not found or not a regular file",
                path.display()
            ));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.contains('\\'))
            .ok_or_else(|| {
                format!(
                    "--attach {}: the file name must be UTF-8 and contain no backslash",
                    path.display()
                )
            })?
            .to_string();
        if !seen.insert(name.clone()) {
            return Err(format!(
                "--attach: two files are named {name}; rename one, since both would be stored as {ATTACHMENTS_DIR}/{name}"
            ));
        }
        out.push((path.as_path(), name));
    }
    Ok(out)
}

/// Copy attachments into `attachments/`. With none, no folder is created.
pub(super) fn copy_attachments(root: &Path, attachments: &[(&Path, String)]) -> Result<(), String> {
    if attachments.is_empty() {
        return Ok(());
    }
    let dir = root.join(ATTACHMENTS_DIR);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    for (source, name) in attachments {
        fs::copy(source, dir.join(name))
            .map_err(|err| format!("--attach {}: {err}", source.display()))?;
    }
    Ok(())
}

/// Integrity manifest over evidence files (excludes `MANIFEST.json` itself).
/// Attachments come last, sorted by name.
fn build_manifest(root: &Path) -> Result<serde_json::Value, String> {
    let optional = [
        "evidence.json",
        "attestation.intoto.json",
        "prompt.md",
        "compliance_aiuc-1.md",
        "compliance_chai.md",
        "scope.json",
        super::reviewer_mappings::JSON_FILE,
        super::reviewer_mappings::MD_FILE,
    ];
    let tracked = [
        "run.json",
        "fixture_bundle.lock",
        "environment_fingerprint.json",
        "REDACTION_POLICY.md",
        "metrics.json",
        "report.md",
        "compliance_nist-ai-rmf.md",
        "compliance_eu-ai-act.md",
        "compliance_iso-42001.md",
        "assessment-results.oscal.json",
    ];
    let mut files = Vec::new();
    let present_optional = optional.into_iter().filter(|name| root.join(name).exists());
    for name in tracked.into_iter().chain(present_optional) {
        let path = root.join(name);
        let digest = sha256_file_hex(&path)?;
        files.push(json!({
            "path": name,
            "sha256": digest
        }));
    }
    let attachments_dir = root.join(ATTACHMENTS_DIR);
    if attachments_dir.is_dir() {
        let mut names = Vec::new();
        for entry in fs::read_dir(&attachments_dir).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            if let Some(name) = entry.file_name().to_str() {
                names.push(name.to_string());
            }
        }
        names.sort();
        for name in names {
            let digest = sha256_file_hex(&attachments_dir.join(&name))?;
            files.push(json!({
                "path": format!("{ATTACHMENTS_DIR}/{name}"),
                "sha256": digest
            }));
        }
    }
    Ok(json!({
        "manifest_version": 1,
        "files": files
    }))
}
