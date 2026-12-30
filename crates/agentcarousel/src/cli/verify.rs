use clap::Parser;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::assurance;
use super::exit_codes::ExitCode;
use super::export::{diagnostic, sha256_file_hex, ATTACHMENTS_DIR};
use super::minisign::{self, MinisignError};
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

const MANIFEST: &str = "MANIFEST.json";

/// Verify an evidence archive produced by `agc export`.
///
/// Recomputes the SHA-256 of every file listed in MANIFEST.json, rejects missing or
/// unlisted files, and — with --minisign-pubkey — checks the manifest signature.
/// Without a public key only integrity is checked: anyone who edits the files can
/// regenerate an unsigned manifest, so treat that result as "consistent", not "authentic".
///
/// minisign signatures are Ed25519, which is not post-quantum, so they count as an
/// integrity check only (assurance spec 0.2.1, SIG-001). A matching signature is reported as
/// `valid_untrusted` and the result is `integrity_only`, never `verified`.
///
/// When the bundle carries evidence.json and attestation.intoto.json, also checks them
/// against the assurance spec v0.1 (schemas, SEM-* and XDOC-* rules) without network access;
/// a violation reports `nonconformant`.
#[derive(Debug, Parser)]
pub struct VerifyArgs {
    /// Verify a directory workflow record offline and report its evaluation exit.
    #[arg(long, conflicts_with_all = ["minisign_pubkey", "minisign_bin"])]
    pub(super) runtime: bool,
    /// Compare the runtime record with a separately stored digest.
    #[arg(long, requires = "runtime")]
    pub(super) sha256: Option<String>,
    /// Evidence archive, extracted directory or runtime JSON file.
    #[arg(value_name = "EVIDENCE")]
    pub(super) evidence: PathBuf,
    /// minisign public key; when given, MANIFEST.json.minisig must match it. Ed25519 is
    /// integrity-only pending post-quantum signing, so the result stays integrity_only.
    #[arg(long = "minisign-pubkey", value_name = "PATH")]
    minisign_pubkey: Option<PathBuf>,
    /// minisign binary name/path.
    #[arg(long, default_value = "minisign")]
    minisign_bin: String,
}

#[derive(Debug)]
enum VerifyError {
    /// Evidence was read but failed integrity or signature checks.
    Failed(Vec<String>),
    /// Integrity (and signature, if checked) passed, but the assurance documents violate
    /// the spec.
    Nonconformant(Vec<String>),
    /// Evidence could not be read or the tool could not run.
    Runtime(String),
}

pub fn run_verify(args: VerifyArgs, globals: &GlobalOptions) -> i32 {
    match verify(&args, true, |_, _| Ok(())) {
        Ok((report, ())) => {
            if globals.json {
                JsonOutput::ok("verify", report).print();
            } else {
                if let Some(id) = report["run_id"].as_str() {
                    let ui = super::view::Layout::stdout();
                    println!(
                        "{}",
                        ui.heading(&format!("Evidence {} {}", ui.separator(), diagnostic(id)))
                    );
                    println!(
                        "{}",
                        ui.status(super::view::Mark::Pass, "Original record verified")
                    );
                    if report["reliability"].is_object() {
                        println!("{}", super::results::render(&report["reliability"], ui));
                        match report["reliability"]["failed"].as_u64() {
                            Some(1) => println!("Integrity verified. One execution failed."),
                            Some(n) if n > 1 => {
                                println!("Integrity verified. {n} executions failed.")
                            }
                            _ => (),
                        }
                    }
                }
                let files = report["files_verified"].as_u64().unwrap_or(0);
                match report["conformance"].as_str() {
                    Some("conformant") if report.get("carousel").is_some() => {
                        let totals = &report["carousel"]["summary"];
                        println!("carousel {}: {} run archives conform, {} completed, {} errors",
                            super::carousel::VERSION, totals["executed"], totals["completed"], totals["errors"]);
                        println!("Passing cases: {} original, {} reviewed", totals["original"]["passed"], totals["reviewed"]["passed"]);
                    }
                    Some("conformant") => println!(
                        "assurance spec {}: evidence.json and attestation.intoto.json conform",
                        report["spec_version"].as_str().unwrap_or("unknown")
                    ),
                    _ => println!(
                        "note: no assurance evidence (evidence.json) in this bundle; spec conformance not checked"
                    ),
                }
                if let Some(status) = report["evaluation"].as_str() {
                    println!(
                        "Integrity  Verified\nSignature  {}\nEvaluation  {}",
                        super::view::safe(report["signature"].as_str().unwrap_or("unknown")),
                        super::view::safe(status)
                    );
                }
                match report["status"].as_str() {
                    Some("verified") => {
                        println!("verified: {files} file(s) match MANIFEST.json; signature valid")
                    }
                    _ => {
                        println!("integrity ok: {files} file(s) match MANIFEST.json");
                        if report["signature"] == "valid_untrusted" {
                            println!(
                                "note: MANIFEST.json.minisig matches the key. {}",
                                minisign::ed25519_warning()
                            );
                        } else if report["signature"] == "present_unverified" {
                            println!("note: MANIFEST.json.minisig present but not checked; pass --minisign-pubkey to verify authenticity");
                        } else {
                            println!("note: manifest is unsigned; integrity alone does not prove the files were not regenerated");
                        }
                    }
                }
                if let Some(attached) = report["attachments"].as_array() {
                    println!(
                        "attachments: {} file(s) under {ATTACHMENTS_DIR}/, checked against MANIFEST.json but not covered by evidence.json or the attestation",
                        attached.len()
                    );
                    for path in attached.iter().filter_map(Value::as_str) {
                        println!("  - {}", diagnostic(path));
                    }
                }
            }
            ExitCode::Ok.as_i32()
        }
        Err(VerifyError::Failed(problems)) => {
            if globals.json {
                JsonOutput::err(
                    "verify",
                    JsonError::new("verification_failed", diagnostic(&problems.join("; "))),
                )
                .print();
            } else {
                eprintln!("verification FAILED:");
                for p in &problems {
                    eprintln!("  - {}", diagnostic(p));
                }
            }
            ExitCode::Failed.as_i32()
        }
        Err(VerifyError::Nonconformant(problems)) => {
            if globals.json {
                JsonOutput::err(
                    "verify",
                    JsonError::new("nonconformant", diagnostic(&problems.join("; "))),
                )
                .print();
            } else {
                eprintln!(
                    "nonconformant: integrity ok, but the assurance documents violate the spec:"
                );
                for p in &problems {
                    eprintln!("  - {}", diagnostic(p));
                }
            }
            ExitCode::Failed.as_i32()
        }
        Err(VerifyError::Runtime(msg)) => {
            if globals.json {
                JsonOutput::err("verify", JsonError::new("runtime_error", diagnostic(&msg)))
                    .print();
            } else {
                eprintln!("error: {}", diagnostic(&msg));
            }
            ExitCode::RuntimeError.as_i32()
        }
    }
}

pub(super) struct SignedSource {
    pub run: crate::core::Run,
    pub run_digest: String,
    pub manifest_digest: String,
    pub limitations: Option<Value>,
}

pub(super) fn read_signed_source(
    evidence: &Path,
    pubkey: &Path,
    minisign_bin: &str,
) -> Result<SignedSource, String> {
    // Use a private archive snapshot so the bytes consumed by report generation
    // cannot change between verification and reading the manifest entries.
    let tmp = tempfile::tempdir().map_err(|err| err.to_string())?;
    let archive = tmp.path().join("source.tar.gz");
    fs::copy(evidence, &archive).map_err(|err| format!("{}: {err}", evidence.display()))?;
    let args = VerifyArgs {
        runtime: false,
        sha256: None,
        evidence: archive,
        minisign_pubkey: Some(pubkey.to_owned()),
        minisign_bin: minisign_bin.to_owned(),
    };
    verify(&args, false, |root, listed| {
        let read = |name| {
            fs::read(root.join(name)).map_err(|err| VerifyError::Runtime(format!("{name}: {err}")))
        };
        if !listed.contains("run.json") {
            return Err(VerifyError::Failed(vec![
                "run.json is not in the signed manifest".into(),
            ]));
        }
        let run = serde_json::from_slice(&read("run.json")?)
            .map_err(|err| VerifyError::Runtime(format!("run.json: {err}")))?;
        let run_digest = sha256_file_hex(&root.join("run.json")).map_err(VerifyError::Runtime)?;
        let manifest_digest =
            sha256_file_hex(&root.join(MANIFEST)).map_err(VerifyError::Runtime)?;
        let limitations = if listed.contains(assurance::EVIDENCE_FILE) {
            let evidence: Value = serde_json::from_slice(&read(assurance::EVIDENCE_FILE)?)
                .map_err(|err| VerifyError::Runtime(err.to_string()))?;
            evidence.get("limitations").cloned()
        } else {
            None
        };
        Ok(SignedSource {
            run,
            run_digest,
            manifest_digest,
            limitations,
        })
    })
    .map(|(_, result)| result)
    .map_err(|err| match err {
        VerifyError::Runtime(msg) => msg,
        VerifyError::Failed(problems) | VerifyError::Nonconformant(problems) => {
            diagnostic(&problems.join("; "))
        }
    })
}

fn verify<T>(
    args: &VerifyArgs,
    allow_carousel: bool,
    read_verified: impl FnOnce(&Path, &BTreeSet<String>) -> Result<T, VerifyError>,
) -> Result<(Value, T), VerifyError> {
    // Keep the temp dir alive for the duration of verification.
    let mut _extracted: Option<tempfile::TempDir> = None;
    if args.evidence.is_symlink() {
        return Err(VerifyError::Failed(vec!["linked evidence input".into()]));
    }
    let search_root = if args.evidence.is_dir() {
        args.evidence.clone()
    } else if args.evidence.is_file() {
        let hash = sha256_file_hex(&args.evidence).map_err(VerifyError::Runtime)?;
        crate::reporters::policy::check_artifact(hash.trim_start_matches("sha256:"))
            .map_err(|e| VerifyError::Runtime(e.to_string()))?;
        let tmp = tempfile::tempdir().map_err(|e| VerifyError::Runtime(e.to_string()))?;
        extract_tar_gz(&args.evidence, tmp.path())?;
        let p = tmp.path().to_path_buf();
        _extracted = Some(tmp);
        p
    } else {
        return Err(VerifyError::Runtime(format!(
            "evidence not found: {}",
            args.evidence.display()
        )));
    };
    let root = locate_bundle_root(&search_root)?;
    if !args.evidence.is_dir()
        && (root == search_root
            || fs::read_dir(&search_root)
                .map_err(|e| VerifyError::Runtime(e.to_string()))?
                .count()
                != 1)
    {
        return Err(VerifyError::Failed(vec![
            "expected one top-level directory".into(),
        ]));
    }
    if walkdir::WalkDir::new(&root)
        .into_iter()
        .any(|entry| entry.is_ok_and(|e| !e.file_type().is_file() && !e.file_type().is_dir()))
    {
        return Err(VerifyError::Failed(vec!["non-regular bundle entry".into()]));
    }
    let manifest_path = root.join(MANIFEST);
    let raw = fs::read(&manifest_path).map_err(|e| VerifyError::Runtime(e.to_string()))?;
    let manifest: Value = serde_json::from_slice(&raw)
        .map_err(|e| VerifyError::Failed(vec![format!("MANIFEST.json is not valid JSON: {e}")]))?;

    let mut problems = Vec::new();
    if let Some(e) = assurance::schema_violations(assurance::DocKind::Manifest, &manifest).first() {
        problems.push(format!("BND-002: {e}"));
    }
    let listed = check_manifest_entries(&root, &manifest, &mut problems);
    check_unlisted_files(&root, &listed, &mut problems)?;

    let sig_path = minisign::default_sig_path(&manifest_path);
    let signature = match args.minisign_pubkey.as_deref() {
        Some(pubkey) => {
            if !sig_path.exists() {
                problems.push(
                    "MANIFEST.json.minisig missing but --minisign-pubkey was given".to_string(),
                );
                "missing"
            } else {
                match minisign::verify_file(
                    &args.minisign_bin,
                    &manifest_path,
                    Some(&sig_path),
                    pubkey,
                ) {
                    // Ed25519 is integrity-only pending post-quantum signing (spec 0.2.1
                    // SIG-001); a mismatch still fails.
                    Ok(()) => "valid_untrusted",
                    Err(MinisignError::Invalid(msg)) => {
                        problems.push(format!("manifest signature invalid: {msg}"));
                        "invalid"
                    }
                    Err(MinisignError::Runtime(msg)) => return Err(VerifyError::Runtime(msg)),
                }
            }
        }
        None if sig_path.exists() => "present_unverified",
        None => "absent",
    };

    if !problems.is_empty() {
        return Err(VerifyError::Failed(problems));
    }
    if !listed.contains("evidence.json")
        && !listed.contains("evidence/carousel.json")
        && listed
            .iter()
            .any(|p| p.starts_with("evidence/") || p == "report.html")
    {
        return Err(VerifyError::Nonconformant(vec![
            "CAR-001: missing evidence/carousel.json".into(),
        ]));
    }
    let carousel = if listed.contains("evidence/carousel.json") {
        if !args.evidence.is_dir()
            && root.file_name().and_then(|s| s.to_str()) != Some("agentcarousel-evidence")
        {
            return Err(VerifyError::Nonconformant(vec![
                "CAR-001: incorrect archive root".into(),
            ]));
        }
        if !allow_carousel {
            return Err(VerifyError::Failed(vec![
                "nested carousels are not run evidence".into(),
            ]));
        }
        Some(
            super::carousel::verify(&root, &listed)
                .map_err(|e| VerifyError::Nonconformant(vec![e]))?,
        )
    } else {
        None
    };
    // The only signature agc can check is minisign (Ed25519), which no longer yields
    // `verified` (spec 0.2.1 SIG-001). ML-DSA signatures will restore it.
    let status = "integrity_only";
    let signature_note = (signature == "valid_untrusted").then(minisign::ed25519_warning);
    let mut report = json!({
        "evidence": args.evidence.display().to_string(),
        "status": status,
        "signature": signature,
        "signature_note": signature_note,
        "files_verified": listed.len(),
    });
    let (conformance, spec_version) = if carousel.is_some() {
        if listed.contains("run.json") || listed.contains(assurance::EVIDENCE_FILE) {
            return Err(VerifyError::Nonconformant(vec![
                "Ambiguous run and carousel evidence".into(),
            ]));
        }
        ("conformant", Some(super::carousel::VERSION.into()))
    } else {
        check_conformance(&root, &listed, &mut report)?
    };
    let result = read_verified(&root, &listed)?;
    report["conformance"] = json!(conformance);
    report["spec_version"] = json!(spec_version);
    // Files added with `agc export --attach`. Listed only when present, so reports for
    // bundles without attachments keep their shape.
    let prefix = format!("{ATTACHMENTS_DIR}/");
    let attachments: Vec<&str> = listed
        .iter()
        .filter(|path| path.starts_with(&prefix))
        .map(String::as_str)
        .collect();
    if !attachments.is_empty() {
        report["attachments"] = json!(attachments);
    }
    if let Some(data) = carousel {
        report["carousel"] = data;
    }
    Ok((report, result))
}

/// Project only a checked fixture Report. A missing plan leaves both fields
/// absent. Reject inconsistent counts instead of inferring missing attempts.
/// See results.md and saved_failure for a failing run and a rejected edit.
fn project_result(run: &Value, report: &mut Value) -> Result<(), VerifyError> {
    if run.pointer("/summary/reliability").is_some() {
        let parsed: crate::core::Run = serde_json::from_value(run.clone())
            .map_err(|_| VerifyError::Nonconformant(vec!["Invalid result summary".into()]))?;
        super::results::check_saved(&parsed).map_err(|e| VerifyError::Nonconformant(vec![e]))?;
        report["run_id"] = json!(parsed.id.0);
        report["reliability"] = json!(parsed.summary.reliability);
    }
    Ok(())
}

/// Compare the optional counts and percentage with the individual
/// attempt records. This does not rerun the agent or authenticate the mocks.
fn verify_outcome_counts(
    evidence: &Value,
    run: Value,
    metrics: Option<&Value>,
) -> Result<(), VerifyError> {
    use super::metrics::{compute_supported_outcomes, SUPPORTED_OUTCOME_RATE};
    let mut rates = metrics
        .and_then(|m| m["metrics"].as_array())
        .into_iter()
        .flatten()
        .filter(|m| m["id"] == SUPPORTED_OUTCOME_RATE);
    let rate = rates.next();
    let extension = evidence.get(assurance::OUTCOME_EXTENSION);
    let summary = run.pointer("/summary/outcomes");
    if extension.is_none()
        && rate.is_none()
        && summary.is_none()
        && !run["cases"].as_array().is_some_and(|cases| {
            cases
                .iter()
                .any(|c| c.pointer("/metrics/outcome_plan").is_some())
        })
    {
        return Ok(());
    }
    let invalid = || {
        VerifyError::Nonconformant(vec![
            "Recorded outcome counts must agree with planned attempts and diagnostics in run.json"
                .into(),
        ])
    };
    let parsed: crate::core::Run = serde_json::from_value(run).map_err(|_| invalid())?;
    let measured = compute_supported_outcomes(&parsed).ok_or_else(invalid)?;
    let rate = rate.ok_or_else(invalid)?;
    // Parse our own serialized score with the same JSON reader to account
    // for floating-point decimal round trips.
    let score: Value =
        serde_json::from_str(&json!(measured.score_0_to_100).to_string()).map_err(|_| invalid())?;
    if rates.next().is_some()
        || json!(parsed.summary.outcomes) != measured.detail["outcomes"]
        || extension != Some(&measured.detail["outcomes"])
        || rate["detail"] != measured.detail
        || rate["sample_size"] != json!(measured.sample_size)
        || rate["score_0_to_100"] != score
    {
        return Err(invalid());
    }
    Ok(())
}

/// Spec §5 steps 6-9 on a bundle whose integrity already checked out. Returns
/// `conformant`, or `not_present` for bundles exported before assurance evidence existed.
/// Conformance of the bundle's assurance documents, with the spec version they declare.
fn check_conformance(
    root: &Path,
    listed: &BTreeSet<String>,
    report: &mut Value,
) -> Result<(&'static str, Option<String>), VerifyError> {
    let has_evidence = listed.contains(assurance::EVIDENCE_FILE);
    let has_statement = listed.contains(assurance::STATEMENT_FILE);
    let read = |name: &str| -> Result<Value, VerifyError> {
        let raw = fs::read(root.join(name)).map_err(|e| VerifyError::Runtime(e.to_string()))?;
        serde_json::from_slice(&raw).map_err(|e| {
            VerifyError::Nonconformant(vec![format!("SCH-001: {name} is not valid JSON: {e}")])
        })
    };
    let run = listed
        .contains("run.json")
        .then(|| read("run.json"))
        .transpose()?;
    if let Some(run) = &run {
        if let Some(id) = run["id"].as_str() {
            crate::reporters::policy::check_run(id)
                .map_err(|e| VerifyError::Runtime(e.to_string()))?;
        }
        report["evaluation"] = run["summary"]["overall_status"].clone();
    }
    if !has_evidence && !has_statement {
        if let Some(run) = run {
            project_result(&run, report)?;
        }
        return Ok(("not_present", None));
    }
    if !(has_evidence && has_statement) {
        return Err(VerifyError::Nonconformant(vec![format!(
            "BND-005: bundle must carry both {} and {}",
            assurance::EVIDENCE_FILE,
            assurance::STATEMENT_FILE
        )]));
    }
    let evidence = read(assurance::EVIDENCE_FILE)?;
    if let Some(id) = evidence["execution"]["run_id"].as_str() {
        crate::reporters::policy::check_run(id).map_err(|e| VerifyError::Runtime(e.to_string()))?;
    }
    let statement = read(assurance::STATEMENT_FILE)?;
    if let Some(run) = run {
        if run["id"] != evidence["execution"]["run_id"] {
            return Err(VerifyError::Nonconformant(vec![
                "run.json identity differs from evidence.json".into(),
            ]));
        }
        project_result(&run, report)?;
        let metrics = listed
            .contains("metrics.json")
            .then(|| read("metrics.json"))
            .transpose()?;
        verify_outcome_counts(&evidence, run, metrics.as_ref())?;
    } else if evidence.get(assurance::OUTCOME_EXTENSION).is_some() {
        return Err(VerifyError::Nonconformant(vec![
            "Outcome counts require run.json".into(),
        ]));
    }
    let mut digests = std::collections::BTreeMap::new();
    for path in listed {
        let digest =
            sha256_file_hex(&root.join(path)).map_err(|e| VerifyError::Runtime(e.to_string()))?;
        digests.insert(path.clone(), digest);
    }
    let violations = assurance::conformance_violations(&evidence, &statement, &digests);
    if violations.is_empty() {
        let version = evidence
            .pointer("/spec/version")
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok(("conformant", version))
    } else {
        Err(VerifyError::Nonconformant(
            violations.iter().map(ToString::to_string).collect(),
        ))
    }
}

/// Extract the evidence archive with the shared hardened extractor.
fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), VerifyError> {
    super::safe_extract::extract_evidence(archive, dest).map_err(|err| match err {
        super::safe_extract::ExtractError::Rejected(msg) => VerifyError::Failed(vec![msg]),
        super::safe_extract::ExtractError::Io(msg) => VerifyError::Runtime(msg),
    })
}

/// The bundle root is the directory holding MANIFEST.json: either `dir` itself or
/// its single child directory (the layout `agc export` produces).
fn locate_bundle_root(dir: &Path) -> Result<PathBuf, VerifyError> {
    if dir.join(MANIFEST).is_file() {
        return Ok(dir.to_path_buf());
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| VerifyError::Runtime(e.to_string()))? {
        let entry = entry.map_err(|e| VerifyError::Runtime(e.to_string()))?;
        let path = entry.path();
        if !path.is_symlink() && path.is_dir() && path.join(MANIFEST).is_file() {
            candidates.push(path);
        }
    }
    match candidates.len() {
        1 => Ok(candidates.remove(0)),
        0 => Err(VerifyError::Failed(vec![
            "MANIFEST.json not found in evidence".to_string(),
        ])),
        _ => Err(VerifyError::Failed(vec![
            "multiple MANIFEST.json bundles found; verify one directory at a time".to_string(),
        ])),
    }
}

fn is_plain_relative(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn check_manifest_entries(
    root: &Path,
    manifest: &Value,
    problems: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut listed = BTreeSet::new();
    if manifest.get("manifest_version").and_then(Value::as_u64) != Some(1) {
        problems.push("unsupported or missing manifest_version (expected 1)".to_string());
    }
    let Some(files) = manifest.get("files").and_then(Value::as_array) else {
        problems.push("MANIFEST.json has no files array".to_string());
        return listed;
    };
    for entry in files {
        let (Some(path), Some(expected)) = (
            entry.get("path").and_then(Value::as_str),
            entry.get("sha256").and_then(Value::as_str),
        ) else {
            problems.push(format!("malformed manifest entry: {entry}"));
            continue;
        };
        if !is_plain_relative(path) || matches!(path, "MANIFEST.json" | "MANIFEST.json.minisig") {
            problems.push(format!(
                "manifest path is not a plain relative path: {path}"
            ));
            continue;
        }
        if !listed.insert(path.to_string()) {
            problems.push(format!("duplicate manifest entry: {path}"));
            continue;
        }
        let file = root.join(path);
        if !file.is_file() {
            problems.push(format!("missing file: {path}"));
            continue;
        }
        match sha256_file_hex(&file) {
            Ok(actual) if actual == expected => {}
            Ok(_) => problems.push(format!("hash mismatch: {path}")),
            Err(err) => problems.push(format!("cannot read {path}: {err}")),
        }
    }
    listed
}

fn check_unlisted_files(
    root: &Path,
    listed: &BTreeSet<String>,
    problems: &mut Vec<String>,
) -> Result<(), VerifyError> {
    let sig_name = format!("{MANIFEST}{}", minisign::SIG_SUFFIX);
    for entry in walkdir::WalkDir::new(root).min_depth(1) {
        let entry = entry.map_err(|e| VerifyError::Runtime(e.to_string()))?;
        if entry.file_type().is_dir() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .map_err(|e| VerifyError::Runtime(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        if rel == MANIFEST || rel == sig_name || listed.contains(&rel) {
            continue;
        }
        problems.push(format!("file not listed in manifest: {rel}"));
    }
    Ok(())
}

/// Check the original archive without applying the carousel publisher's key to its producer.
pub(super) fn carousel_member(path: &Path) -> Result<(Value, Value), String> {
    let args = VerifyArgs {
        runtime: false,
        sha256: None,
        evidence: path.to_owned(),
        minisign_pubkey: None,
        minisign_bin: "minisign".into(),
    };
    verify(&args, false, |root, listed| {
        if !listed.contains("evidence.json") {
            return Err(VerifyError::Failed(vec!["missing evidence.json".into()]));
        }
        let bytes = fs::read(root.join("evidence.json"))
            .map_err(|e| VerifyError::Runtime(e.to_string()))?;
        serde_json::from_slice(&bytes).map_err(|e| VerifyError::Runtime(e.to_string()))
    })
    .map_err(|err| format!("{}: {err:?}", path.display()))
}

pub(super) fn verified_run(path: &Path) -> Result<crate::core::Run, String> {
    let args = VerifyArgs {
        runtime: false,
        sha256: None,
        evidence: path.to_owned(),
        minisign_pubkey: None,
        minisign_bin: "minisign".into(),
    };
    verify(&args, true, |root, listed| {
        if !listed.contains("run.json") {
            return Err(VerifyError::Failed(vec!["missing run.json".into()]));
        }
        let bytes =
            fs::read(root.join("run.json")).map_err(|e| VerifyError::Runtime(e.to_string()))?;
        serde_json::from_slice(&bytes).map_err(|e| VerifyError::Runtime(e.to_string()))
    })
    .map(|(_, run)| run)
    .map_err(|err| format!("Verification failed for {}: {err:?}", path.display()))
}

pub(super) fn check_archive(path: &Path) -> Result<Value, String> {
    let args = VerifyArgs {
        runtime: false,
        sha256: None,
        evidence: path.to_owned(),
        minisign_pubkey: None,
        minisign_bin: "minisign".into(),
    };
    verify(&args, true, |_, _| Ok(()))
        .map(|(report, ())| report)
        .map_err(|err| format!("Verification failed for {}: {err:?}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_counts_are_recomputed_from_the_plan() {
        let mut run = json!({
            "id":"r", "schema_version":1, "started_at":"2025-01-01T00:00:00Z",
            "command":"eval", "agentcarousel_version":"test","config_hash":"hash",
            "cases":[{"case_id":"case","status":"skipped","trace":{"steps":[]},
                "metrics":{"total_latency_ms":0,"outcome_plan":{"expected":"refused","attempts":2}}}],
            "summary":{"total":1,"passed":0,"failed":0,"skipped":1,"pass_rate":0.0,"mean_latency_ms":0.0,"overall_status":"fail"}
        });
        let tally = json!({"cases":1,"planned":2,"passed":0,"failed":0,"unverified":0,"skipped":2,"unsupported_completions":0});
        let mut evidence = json!({});
        let key = assurance::OUTCOME_EXTENSION;
        evidence[key] = json!({"total":tally,"by_expected":{"refused":tally}});
        run["summary"]["outcomes"] = evidence[key].clone();
        let metrics = json!({"metrics":[{
            "id":"supported_outcome_rate", "score_0_to_100":0.0, "sample_size":2,
            "detail":{"run":"r","suite_cases":1,"outcomes":evidence[key]}
        }]});
        verify_outcome_counts(&evidence, run.clone(), Some(&metrics)).unwrap();
        assert!(verify_outcome_counts(&json!({}), run.clone(), Some(&metrics)).is_err());
        assert!(verify_outcome_counts(&evidence, run.clone(), None).is_err());
        let mut inflated = metrics.clone();
        inflated["metrics"][0]["score_0_to_100"] = json!(100.0);
        assert!(verify_outcome_counts(&evidence, run.clone(), Some(&inflated)).is_err());
        // Even changing both summaries together leaves a contradiction.
        for tally in ["total", "by_expected"] {
            let counts = if tally == "total" {
                &mut evidence[key][tally]
            } else {
                &mut evidence[key][tally]["refused"]
            };
            counts["passed"] = json!(2);
            counts["skipped"] = json!(0);
        }
        run["summary"]["outcomes"] = evidence[key].clone();
        inflated["metrics"][0]["detail"]["outcomes"] = evidence[key].clone();
        assert!(verify_outcome_counts(&evidence, run, Some(&inflated)).is_err());
    }

    #[test]
    fn plain_relative_paths() {
        assert!(is_plain_relative("run.json"));
        assert!(is_plain_relative("sub/run.json"));
        assert!(!is_plain_relative("../run.json"));
        assert!(!is_plain_relative("/etc/passwd"));
        assert!(!is_plain_relative(""));
    }
}
