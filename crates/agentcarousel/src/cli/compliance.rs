use crate::reporters::{list_full_runs, list_full_runs_by_skill};
use clap::{Parser, Subcommand};
use console::style;
use std::path::PathBuf;

use super::compliance_mappings::{
    collapse_scores, compute_control_scores, compute_control_scores_with_registry,
    load_framework_registry, ControlCoverageStatus,
};
use super::config::ResolvedConfig;
use super::exit_codes::ExitCode;
use super::metrics::{render_framework_compliance_report, serialize_assessment_results};
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;

const ALL_FRAMEWORKS: &[&str] = &[
    "nist-ai-rmf",
    "eu-ai-act",
    "iso-42001",
    "hipaa",
    "fda-samd",
    "nist-800-171",
    "nist-800-172",
    "nist-800-207",
    "aiuc-1",
    "chai",
];

/// Generate compliance attestation reports and gap advisories from run history.
#[derive(Debug, Parser)]
pub struct ComplianceArgs {
    #[command(subcommand)]
    command: ComplianceCommand,
}

#[derive(Debug, Subcommand)]
enum ComplianceCommand {
    /// Render a per-control compliance attestation report (Markdown or OSCAL JSON).
    Report(ReportArgs),
    /// List controls with no fixture coverage and print remediation advisories.
    Gaps(GapsArgs),
}

#[derive(Debug, Parser)]
#[command(mut_arg("evidence", |arg| arg.requires_all(["baseline", "minisign_pubkey"]).help("Signed source evidence archive. Repeat for multiple runs.")))]
struct ReportArgs {
    #[command(flatten)]
    crosswalk: super::crosswalk::CrosswalkArgs,

    /// minisign executable for verifying source evidence.
    #[arg(long, default_value = "minisign", requires = "evidence")]
    minisign_bin: String,

    /// Framework to report on. Use "all" to run all embedded frameworks.
    /// Available: nist-ai-rmf, eu-ai-act, iso-42001, hipaa, fda-samd,
    ///            nist-800-171, nist-800-172, nist-800-207, aiuc-1, chai
    /// (aiuc-1 and chai carry control IDs, AgentCarousel's own labels and links only)
    #[arg(long, default_value = "nist-ai-rmf", conflicts_with = "baseline")]
    framework: String,

    /// Filter run history to a specific skill or agent name.
    #[arg(long, conflicts_with = "baseline")]
    skill: Option<String>,

    /// Number of historical runs to analyze.
    #[arg(long, default_value_t = 20, conflicts_with = "baseline")]
    limit: usize,

    /// Write output to this path instead of stdout.
    /// With --framework all or --baseline, treated as a report directory.
    #[arg(long)]
    out: Option<PathBuf>,

    /// Emit OSCAL Assessment Results JSON instead of Markdown.
    /// Not valid with --framework all.
    #[arg(long, conflicts_with = "baseline")]
    oscal: bool,

    /// Local run for --baseline, or the evidence anchor in legacy OSCAL output.
    #[arg(long, default_value = "latest", conflicts_with = "evidence")]
    run_id: String,

    /// With --oscal: href of the OSCAL Assessment Plan (SAP) these results answer,
    /// e.g. the plan exported from your GRC platform. Written to `import-ap`.
    #[arg(long, value_name = "HREF", requires = "oscal")]
    import_ap: Option<String>,

    /// Skip per-model filtering and include all models in history.
    /// Useful for historical audit reviews when you want the full multi-model picture.
    #[arg(long, conflicts_with = "baseline")]
    all_models: bool,
}

#[derive(Debug, Parser)]
struct GapsArgs {
    /// Framework to check for gaps.
    #[arg(long, default_value = "nist-ai-rmf")]
    framework: String,

    /// Filter run history to a specific skill or agent name.
    #[arg(long)]
    skill: Option<String>,

    /// Number of historical runs to analyze.
    #[arg(long, default_value_t = 20)]
    limit: usize,

    /// Skip per-model filtering and include all models in history.
    #[arg(long)]
    all_models: bool,
}

pub fn run_compliance(
    args: ComplianceArgs,
    globals: &GlobalOptions,
    config: &ResolvedConfig,
) -> i32 {
    let configured_model = config.generator.model.as_str();
    match args.command {
        ComplianceCommand::Report(a) => {
            let mf = (!a.all_models).then_some(configured_model);
            run_report(a, globals, mf)
        }
        ComplianceCommand::Gaps(a) => {
            let mf = (!a.all_models).then_some(configured_model);
            run_gaps(a, globals, mf)
        }
    }
}

fn load_runs(
    skill: Option<&str>,
    limit: usize,
    globals: &GlobalOptions,
) -> Result<Vec<crate::core::Run>, i32> {
    let result = match skill {
        Some(s) => list_full_runs_by_skill(s, limit),
        None => list_full_runs(limit),
    };
    result.map_err(|e| {
        if globals.json {
            JsonOutput::err("compliance", JsonError::new("history_error", e.to_string())).print();
        } else {
            eprintln!("error reading run history: {e}");
        }
        ExitCode::RuntimeError.as_i32()
    })
}

fn filter_label(model_filter: Option<&str>, skill: Option<&str>) -> String {
    match (skill, model_filter) {
        (Some(s), Some(m)) => format!("{s} · {m}"),
        (Some(s), None) => s.to_string(),
        (None, Some(m)) => m.to_string(),
        (None, None) => "all skills".to_string(),
    }
}

/// When a model filter is active, verify that at least one loaded run matches it.
/// Returns `Err(exit_code)` with a human-readable error (or JSON error) if not.
fn check_model_coverage(
    runs: &[crate::core::Run],
    model_filter: Option<&str>,
    globals: &GlobalOptions,
) -> Result<(), i32> {
    let Some(model) = model_filter else {
        return Ok(());
    };

    let has_match = runs.iter().any(|r| {
        r.summary
            .generator_model
            .as_deref()
            .is_some_and(|m| m == model)
    });

    if has_match {
        return Ok(());
    }

    // Collect what models ARE present so we can suggest them (sorted, deduplicated).
    let present: Vec<String> = runs
        .iter()
        .filter_map(|r| r.summary.generator_model.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    if globals.json {
        let hint = if runs.is_empty() {
            format!("Run `agc eval --model {model}` to generate run data.")
        } else {
            format!(
                "Run `agc eval --model {model}` or use one of the models already in history: {}",
                present.join(", ")
            )
        };
        let data = serde_json::json!({
            "model": model,
            "models_in_history": present,
            "hint": hint,
        });
        JsonOutput {
            ok: false,
            command: "compliance",
            data: Some(data),
            error: Some(JsonError::new(
                "no_runs_for_model",
                format!("no runs found for model '{model}'"),
            )),
        }
        .print();
    } else if runs.is_empty() {
        eprintln!("error: no run history found. Run `agc eval --model {model}` to generate data.");
    } else {
        eprintln!("error: no runs found for model '{model}'.");
        if present.is_empty() {
            eprintln!("       Run `agc eval --model {model}` to generate data for this model.");
        } else {
            eprintln!("       Models in history: {}", present.join(", "));
            eprintln!(
                "       Run `agc eval --model {model}` or set a matching model in your config."
            );
        }
    }
    Err(ExitCode::NotFound.as_i32())
}

fn run_report(args: ReportArgs, globals: &GlobalOptions, model_filter: Option<&str>) -> i32 {
    if args.crosswalk.baseline.is_some() {
        let result = args
            .out
            .as_deref()
            .ok_or_else(|| "--baseline requires --out DIR".to_owned())
            .and_then(|out| {
                let reports = super::crosswalk::generate(
                    &args.crosswalk,
                    Some(&args.run_id),
                    &args.minisign_bin,
                )?;
                super::crosswalk::write_report_dir(out, &reports)?;
                Ok((out, reports.id))
            });
        return match result {
            Ok((out, id)) => {
                if globals.json {
                    JsonOutput::ok(
                        "compliance",
                        serde_json::json!({"path": out, "assessment_id": id}),
                    )
                    .print();
                } else {
                    println!("wrote {id} to {}", out.display());
                }
                ExitCode::Ok.as_i32()
            }
            Err(err) => {
                if globals.json {
                    JsonOutput::err("compliance", JsonError::new("runtime_error", err)).print();
                } else {
                    eprintln!("error: {err}");
                }
                ExitCode::RuntimeError.as_i32()
            }
        };
    }

    if args.oscal && args.framework == "all" {
        if globals.json {
            JsonOutput::err(
                "compliance",
                JsonError::new("invalid_args", "--oscal is not valid with --framework all"),
            )
            .print();
        } else {
            eprintln!("error: --oscal is not valid with --framework all");
        }
        return ExitCode::RuntimeError.as_i32();
    }

    if args.framework == "all" && args.out.is_none() && !globals.json {
        eprintln!(
            "error: --framework all writes one file per framework. \
             Pass --out <dir> to specify the output directory."
        );
        return ExitCode::RuntimeError.as_i32();
    }

    let runs = match load_runs(args.skill.as_deref(), args.limit, globals) {
        Ok(r) => r,
        Err(code) => return code,
    };
    if let Err(code) = check_model_coverage(&runs, model_filter, globals) {
        return code;
    }

    let frameworks: Vec<&str> = if args.framework == "all" {
        ALL_FRAMEWORKS.to_vec()
    } else {
        vec![args.framework.as_str()]
    };

    let registry = load_framework_registry();

    // Explicit artifact flags win over the JSON envelope: `--oscal` (and `--out`)
    // must produce the requested artifact even when stdout is piped and the
    // envelope mode was auto-enabled (internal review).
    let explicit_artifact = args.oscal || args.out.is_some();
    if globals.json && !explicit_artifact {
        let mut results = Vec::new();
        for fw in &frameworks {
            let scores = compute_control_scores_with_registry(
                &registry,
                &runs,
                fw,
                args.skill.as_deref(),
                model_filter,
            );
            results.push(serde_json::json!({
                "framework": fw,
                "skill": args.skill,
                "model": model_filter,
                "control_scores": scores,
            }));
        }
        JsonOutput::ok("compliance", serde_json::json!({ "reports": results })).print();
        return ExitCode::Ok.as_i32();
    }

    if args.framework == "all" {
        let out_dir = args.out.clone().unwrap();
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            return super::output::failure(
                globals.json,
                "compliance",
                ExitCode::RuntimeError,
                format!("creating output directory: {e}"),
            );
        }
        let mut paths = Vec::new();
        for fw in &frameworks {
            let scores = compute_control_scores_with_registry(
                &registry,
                &runs,
                fw,
                args.skill.as_deref(),
                model_filter,
            );
            let md = render_framework_compliance_report(&scores, fw, args.skill.as_deref(), &[]);
            let path = out_dir.join(format!("compliance_{fw}.md"));
            if let Err(e) = std::fs::write(&path, &md) {
                return super::output::failure(
                    globals.json,
                    "compliance",
                    ExitCode::RuntimeError,
                    format!("writing {}: {e}", path.display()),
                );
            }
            if globals.json {
                paths.push(path);
            } else {
                println!("wrote {}", path.display());
            }
        }
        if globals.json {
            JsonOutput::ok("compliance", serde_json::json!({"paths":paths})).print();
        }
        return ExitCode::Ok.as_i32();
    }

    let fw = args.framework.as_str();
    let scores = compute_control_scores_with_registry(
        &registry,
        &runs,
        fw,
        args.skill.as_deref(),
        model_filter,
    );

    if args.oscal {
        let resolved_run_id: String = if args.run_id == "latest" {
            runs.first()
                .map(|r| r.id.0.clone())
                .unwrap_or_else(|| "latest".to_string())
        } else {
            args.run_id.clone()
        };
        let content = serialize_assessment_results(
            &scores,
            fw,
            args.skill.as_deref(),
            &resolved_run_id,
            &runs,
            args.import_ap.as_deref(),
            &[],
        );
        return match args.out {
            Some(path) => write_output(&path, &content, globals.json),
            None => {
                print!("{content}");
                ExitCode::Ok.as_i32()
            }
        };
    }

    match args.out {
        Some(path) => {
            let md = render_framework_compliance_report(&scores, fw, args.skill.as_deref(), &[]);
            write_output(&path, &md, globals.json)
        }
        None => {
            print_compliance_terminal(&scores, fw, args.skill.as_deref(), model_filter);
            ExitCode::Ok.as_i32()
        }
    }
}

fn write_output(path: &std::path::Path, content: &str, json: bool) -> i32 {
    if let Err(e) = std::fs::write(path, content) {
        super::output::failure(
            json,
            "compliance",
            ExitCode::RuntimeError,
            format!("writing {}: {e}", path.display()),
        )
    } else {
        if json {
            JsonOutput::ok("compliance", serde_json::json!({"path":path})).print();
        } else {
            println!("wrote {}", path.display());
        }
        ExitCode::Ok.as_i32()
    }
}

fn print_compliance_terminal(
    scores: &[super::compliance_mappings::ControlScore],
    framework: &str,
    skill: Option<&str>,
    model_filter: Option<&str>,
) {
    let collapsed = collapse_scores(scores);
    let skill_label = filter_label(model_filter, skill);

    let mut satisfied = 0usize;
    let mut partial = 0usize;
    let mut failed = 0usize;
    let mut gap = 0usize;
    let mut procedural = 0usize;
    for s in &collapsed {
        match s.status {
            ControlCoverageStatus::Satisfied => satisfied += 1,
            ControlCoverageStatus::PartialEvidence => partial += 1,
            ControlCoverageStatus::Failed => failed += 1,
            ControlCoverageStatus::Gap => gap += 1,
            ControlCoverageStatus::Procedural => procedural += 1,
        }
    }
    let total = collapsed.len();

    println!();
    println!(
        "  {}",
        style(format!("Compliance Report — {framework}")).bold()
    );
    println!("  {}", "─".repeat(70));
    println!(
        "  Skill: {}  ·  {} controls",
        style(skill_label).cyan(),
        total
    );
    println!(
        "  {}  {}  {}  {}  {}",
        style(format!("✅ {satisfied} satisfied")).green(),
        style(format!("⚠  {partial} partial")).yellow(),
        style(format!("❌ {failed} failed")).red(),
        style(format!("❌ {gap} gap")).red(),
        style(format!("📋 {procedural} procedural")).dim(),
    );
    println!();

    let covered: Vec<&super::compliance_mappings::ControlScore> = collapsed
        .iter()
        .filter(|s| {
            matches!(
                s.status,
                ControlCoverageStatus::Satisfied
                    | ControlCoverageStatus::PartialEvidence
                    | ControlCoverageStatus::Failed
            )
        })
        .collect();

    let procedural_list: Vec<&super::compliance_mappings::ControlScore> = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::Procedural)
        .collect();

    if covered.is_empty() && procedural_list.is_empty() {
        println!("  {}", style("No behavioral evidence yet.").yellow().bold());
        println!(
            "  Tag fixture cases with  {}  to link test results to controls.",
            style(format!("{framework}:<control-id>")).cyan()
        );
    } else {
        println!(
            "  {:<32} {:<8} {:<6} {}",
            style("CONTROL").dim().bold(),
            style("SCORE").dim().bold(),
            style("CASES").dim().bold(),
            style("STATUS").dim().bold(),
        );
        println!("  {}", "─".repeat(70));

        for s in &covered {
            let score_str = format!("{:.0}%", s.effectiveness_mean * 100.0);
            let status_str = match s.status {
                ControlCoverageStatus::Satisfied => style("✅ Satisfied").green().to_string(),
                ControlCoverageStatus::Failed if !s.critical_failures.is_empty() => {
                    style("⛔ Failed (critical)").red().to_string()
                }
                ControlCoverageStatus::Failed => style("❌ Failed").red().to_string(),
                _ => style("⚠  Partial").yellow().to_string(),
            };
            println!(
                "  {:<32} {:<8} {:<6} {}",
                truncate_chars(&s.control.control_id, 31),
                score_str,
                s.case_count,
                status_str,
            );
            for line in wrap_text(&s.control.requirement, 62) {
                println!("     {}", style(line).dim());
            }
        }

        for s in &procedural_list {
            println!(
                "  {:<32} {:<8} {:<6} {}",
                truncate_chars(&s.control.control_id, 31),
                "n/a",
                "—",
                style("📋 Procedural").dim(),
            );
        }

        println!("  {}", "─".repeat(70));
    }

    if gap > 0 {
        println!();
        println!(
            "  {}  controls have no fixture coverage.",
            style(format!("❌ {gap}")).red().bold()
        );
        println!(
            "  Run  {}  to see them and get remediation hints.",
            style(format!("agc compliance gaps --framework {framework}")).dim()
        );
    }
    println!();
}

fn run_gaps(args: GapsArgs, globals: &GlobalOptions, model_filter: Option<&str>) -> i32 {
    let runs = match load_runs(args.skill.as_deref(), args.limit, globals) {
        Ok(r) => r,
        Err(code) => return code,
    };
    if let Err(code) = check_model_coverage(&runs, model_filter, globals) {
        return code;
    }

    let fw = args.framework.as_str();
    let scores = compute_control_scores(&runs, fw, args.skill.as_deref(), model_filter);
    let collapsed = collapse_scores(&scores);
    let gaps: Vec<_> = collapsed
        .iter()
        .filter(|s| s.status == ControlCoverageStatus::Gap)
        .collect();

    if globals.json {
        JsonOutput::ok(
            "compliance",
            serde_json::json!({
                "framework": fw,
                "skill": args.skill,
                "model": model_filter,
                "gap_count": gaps.len(),
                "gaps": gaps,
            }),
        )
        .print();
        return ExitCode::Ok.as_i32();
    }

    let label = filter_label(model_filter, args.skill.as_deref());
    println!();
    println!(
        "  {}",
        style(format!("Compliance Gaps — {fw} · {label}")).bold()
    );
    println!("  {}", "─".repeat(70));

    if gaps.is_empty() {
        println!(
            "  {} No gaps — all controls have fixture coverage.",
            style("✅").green()
        );
        println!();
        return ExitCode::Ok.as_i32();
    }

    println!(
        "  {} controls need fixture cases. Tag cases with the control tag shown to cover them.",
        style(format!("❌ {}", gaps.len())).red().bold()
    );
    println!();

    for s in &gaps {
        println!(
            "  {} {}",
            style("❌").red(),
            style(&s.control.control_id).bold()
        );
        // Print the full requirement, word-wrapped at 70 chars
        for line in wrap_text(&s.control.requirement, 66) {
            println!("     {line}");
        }
        if let Some(url) = &s.control.url {
            println!("     {}", style(url).dim());
        }
        println!(
            "     {}",
            style(format!("tag a case with: {}", s.control.tag)).dim()
        );
        println!();
    }

    ExitCode::Ok.as_i32()
}

/// Truncate `s` to at most `max` Unicode scalar values, staying on char boundaries.
fn truncate_chars(s: &str, max: usize) -> &str {
    s.char_indices().nth(max).map_or(s, |(i, _)| &s[..i])
}

/// Wrap `text` to lines of at most `width` chars, breaking at word boundaries.
/// Paragraph breaks (`\n\n`) are preserved as blank lines in the output.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for (i, para) in text.split("\n\n").enumerate() {
        if i > 0 {
            lines.push(String::new());
        }
        let mut current = String::new();
        for word in para.split_whitespace() {
            if current.is_empty() {
                current.push_str(word);
            } else if current.len() + 1 + word.len() <= width {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(current.clone());
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}
