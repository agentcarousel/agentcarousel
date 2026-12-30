use crate::fixtures::{load_fixture_value, validate_fixture_value, SchemaLocation};
use clap::Parser;
use console::style;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use super::config::{resolve_schema_path, ResolvedConfig};
use super::exit_codes::ExitCode;
use super::output::{JsonError, JsonOutput};
use super::GlobalOptions;
use super::{
    authoring,
    fixture_utils::{collect_fixture_paths_with_ignore, is_kebab_case},
};

const AGENTCAROUSEL_IGNORE: &str = ".agentcarousel-ignore";

/// Check authored YAML and JSON suites or legacy fixtures without running tests.
///
/// agc validate reads your YAML fixture files and reports any structural problems — missing required fields, invalid values, unknown keys. Nothing is executed, so no API keys are needed. Run it in CI to catch broken fixtures before they block a test run.
#[derive(Debug, Default, Parser)]
#[command(
    after_help = "Exit Codes\n  0  all fixtures are valid\n  2  one or more validation errors found\n  4  runtime error (disk, schema load failure)\n  5  fixture path not found"
)]
pub struct ValidateArgs {
    /// Project or fixture paths. Defaults to the nearest project or current directory.
    #[arg(value_name = "PATHS")]
    pub(super) paths: Vec<PathBuf>,
    /// Config file (defaults to ./agentcarousel.toml).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// JSON Schema file (default from config).
    #[arg(short = 's', long)]
    pub(super) schema: Option<PathBuf>,
    /// Fail on warnings too (also if validate.strict in config).
    #[arg(short = 'x', long)]
    strict: bool,
    /// Check authored suites against an adapter that exposes only final responses.
    #[arg(long)]
    response_only: bool,
}

#[derive(Debug, Serialize)]
struct ValidationReport {
    path: String,
    errors: Vec<String>,
    warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
struct OutputMessage {
    file: String,
    line: u32,
    col: u32,
    level: String,
    message: String,
}

/// Per-file signals derived from fixture YAML (heuristic “coverage map”, not ATF certification).
#[derive(Debug, Default, Serialize)]
struct AtfFileHints {
    cases: usize,
    cases_with_negative_tag: usize,
    risk_tier: Option<String>,
    data_handling: Option<String>,
    certification_track: Option<String>,
    declares_bundle_id: bool,
}

#[derive(Debug, Default, Serialize)]
struct AtfSummary {
    /// Files successfully loaded as YAML/JSON fixture values.
    fixture_files_loaded: usize,
    total_cases: usize,
    cases_with_negative_tag: usize,
    fixtures_declaring_bundle_id: usize,
    risk_tier: BTreeMap<String, usize>,
    data_handling: BTreeMap<String, usize>,
    certification_track: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
struct ValidateJsonBody<'a> {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    suites: &'a BTreeMap<String, authoring::Preview>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    issues: &'a BTreeMap<String, authoring::Issue>,
    messages: Vec<OutputMessage>,
    /// Heuristic map from existing fixture fields only (schema + optional bundle metadata).
    atf_summary: &'a AtfSummary,
}

impl ValidateArgs {
    pub(super) fn for_paths(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            ..Self::default()
        }
    }
}
pub fn run_validate(args: ValidateArgs, config: &ResolvedConfig, globals: &GlobalOptions) -> i32 {
    validate(args, config, globals, false)
}
pub(super) fn validate(
    args: ValidateArgs,
    config: &ResolvedConfig,
    globals: &GlobalOptions,
    internal: bool,
) -> i32 {
    let mut reports = Vec::new();
    let mut has_errors = false;
    let mut has_warnings = false;
    let format = config.output.format.clone();
    let strict = args.strict || config.validate.strict;
    let inputs = fixture_scan_roots(&args.paths);
    // A misspelled input must not turn into a successful empty validation.
    for path in &args.paths {
        if let Err(err) = path.metadata() {
            let status = if err.kind() == std::io::ErrorKind::NotFound {
                ExitCode::NotFound
            } else {
                ExitCode::RuntimeError
            };
            return super::output::failure(
                globals.json,
                "validate",
                status,
                format!("cannot read fixture path {}: {err}", path.display()),
            );
        }
    }
    let ignore_file = Path::new(AGENTCAROUSEL_IGNORE)
        .exists()
        .then_some(Path::new(AGENTCAROUSEL_IGNORE));

    let mut atf_rows = Vec::new();
    // Directories whose scope.yaml (if any) is checked after the fixtures.
    let mut scope_dirs = std::collections::BTreeSet::new();
    let mut suites = BTreeMap::new();
    let mut issues = BTreeMap::new();
    let mut files = collect_fixture_paths_with_ignore(&inputs, ignore_file);
    for root in &inputs {
        let tests = if root.ends_with("tests") {
            root.clone()
        } else {
            root.join("tests")
        };
        if root.is_dir() {
            match authoring::files(&tests) {
                Ok(paths) => files.extend(paths),
                Err(issue) => {
                    has_errors = true;
                    issues.insert(tests.display().to_string(), issue);
                }
            }
        }
    }
    files.sort();
    files.dedup();
    for path in files {
        if super::scope::is_scope_file(&path) {
            if let Some(dir) = path.parent() {
                scope_dirs.insert(dir.to_path_buf());
            }
            continue;
        }
        if let Some(result) = authoring::candidate(&path) {
            let file = path.display().to_string();
            let result = result.and_then(|preview| {
                if args.response_only {
                    preview.check_response_only()?;
                }
                Ok(preview)
            });
            match result {
                Ok(preview) => {
                    suites.insert(file, preview);
                }
                Err(issue) => {
                    has_errors = true;
                    issues.insert(file, issue);
                }
            }
            continue;
        }
        if let Some(dir) = path.parent() {
            scope_dirs.insert(dir.to_path_buf());
        }
        match validate_path(&path, args.schema.as_deref(), config) {
            Ok((report, hints)) => {
                has_errors |= !report.errors.is_empty();
                has_warnings |= !report.warnings.is_empty();
                atf_rows.push(hints);
                reports.push(report);
            }
            Err(err) => {
                has_errors = true;
                reports.push(ValidationReport {
                    path: path.display().to_string(),
                    errors: vec![err],
                    warnings: vec![],
                });
            }
        }
    }

    for dir in &scope_dirs {
        if let Some(report) = validate_scope_in(dir) {
            has_errors |= !report.errors.is_empty();
            has_warnings |= !report.warnings.is_empty();
            reports.push(report);
        }
    }

    if internal {
        return if has_errors || strict && has_warnings {
            2
        } else {
            0
        };
    }
    let atf_summary = summarize_atf(&atf_rows);
    if globals.json || format == "json" && (!suites.is_empty() || !issues.is_empty()) {
        let mut messages = collect_messages(&reports);
        for (file, e) in &issues {
            messages.push(OutputMessage {
                file: file.clone(),
                line: e.line.unwrap_or_default() as u32,
                col: e.column.unwrap_or_default() as u32,
                level: "ERROR".into(),
                message: format!("{} · {}", e.field, e.message),
            });
        }
        let body = ValidateJsonBody {
            suites: &suites,
            issues: &issues,
            messages,
            atf_summary: &atf_summary,
        };
        if has_errors || (strict && has_warnings) {
            let mut result = JsonOutput::err(
                "validate",
                JsonError::new("validation_failed", "One or more files failed validation.")
                    .with_suggestions([
                        "Correct the files listed in data.messages and rerun agc validate.".into(),
                    ]),
            );
            result.data = Some(serde_json::json!(body));
            result.print();
            return ExitCode::ValidationFailed.as_i32();
        }
        JsonOutput::ok("validate", &body).print();
        return ExitCode::Ok.as_i32();
    }

    if !globals.quiet {
        for suite in suites.values() {
            suite.show()
        }
        if !has_errors && suites.len() == 1 && Path::new(".agc/project.toml").is_file() {
            let file = Path::new(suites.keys().next().unwrap());
            if file.components().all(|c| {
                matches!(
                    c,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            }) {
                if let Ok(name) = shlex::try_quote(&file.to_string_lossy()) {
                    let ui = super::view::Layout::stdout();
                    println!(
                        "\n{}\n  {}",
                        ui.heading("Next"),
                        ui.command(&format!("agc review --suite {name}"))
                    );
                }
            }
        }
        for (path, e) in &issues {
            e.show(path)
        }
        if !reports.is_empty() || suites.is_empty() && issues.is_empty() {
            output_reports(&format, &reports, &atf_summary);
        }
    }

    if has_errors || (strict && has_warnings) {
        return ExitCode::ValidationFailed.as_i32();
    }

    ExitCode::Ok.as_i32()
}

/// Check the scope profile in `dir`, if there is one, against the fixture beside it.
fn validate_scope_in(dir: &Path) -> Option<ValidationReport> {
    let scope_path = super::scope::find_scope_file(dir)?;
    let path = scope_path.display().to_string();
    let profile = match super::scope::load_scope(&scope_path) {
        Ok(p) => p,
        Err(err) => {
            return Some(ValidationReport {
                path,
                errors: vec![err],
                warnings: vec![],
            })
        }
    };
    let fixture =
        super::scope::fixture_in(dir).and_then(|p| crate::fixtures::load_fixture(&p).ok());
    let issues = super::scope::check_profile(&profile, fixture.as_ref());
    Some(ValidationReport {
        path,
        errors: issues.errors,
        warnings: issues.warnings,
    })
}

fn fixture_scan_roots(paths: &[PathBuf]) -> Vec<PathBuf> {
    if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths.to_vec()
    }
}

fn validate_path(
    path: &Path,
    schema_path: Option<&Path>,
    config: &ResolvedConfig,
) -> Result<(ValidationReport, AtfFileHints), String> {
    let value = load_fixture_value(path).map_err(|err| err.to_string())?;

    let schema_location = schema_path
        .map(|path| SchemaLocation::Path(path.to_path_buf()))
        .unwrap_or_else(|| {
            let path = resolve_schema_path(config);
            if config.validate.schema_dir == Path::new("schemas") && !path.exists() {
                SchemaLocation::Default
            } else {
                SchemaLocation::Path(path)
            }
        });

    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    warn_pem_material(&value, &mut warnings);

    let schema_errors =
        validate_fixture_value(&value, schema_location).map_err(|err| err.to_string())?;
    for issue in schema_errors {
        errors.push(issue.to_string());
    }

    if let Some(object) = value.as_object() {
        let known_keys: HashSet<&str> = [
            "schema_version",
            "skill_or_agent",
            "defaults",
            "cases",
            "bundle_id",
            "bundle_version",
            "agent",
            "certification_track",
            "risk_tier",
            "data_handling",
        ]
        .into_iter()
        .collect();
        for key in object.keys() {
            if matches!(
                key.as_str(),
                "certification_track" | "risk_tier" | "data_handling"
            ) {
                warnings.push(format!(
                    "`{key}` is deprecated and will be removed in a later release; it predates the AgentCarousel Specification and nothing acts on it"
                ));
            } else if !known_keys.contains(key.as_str()) {
                warnings.push(format!("unknown top-level key: {key}"));
            }
        }
    }

    if let Some(skill_or_agent) = value.get("skill_or_agent").and_then(|value| value.as_str()) {
        if !is_kebab_case(skill_or_agent) {
            errors.push("skill_or_agent must be kebab-case".to_string());
        }
        if let Some(cases) = value.get("cases").and_then(|value| value.as_array()) {
            for case in cases {
                if let Some(case_id) = case.get("id").and_then(|id| id.as_str()) {
                    let prefix = format!("{skill_or_agent}/");
                    if !case_id.starts_with(&prefix) {
                        errors.push(format!("case id must start with \"{prefix}\": {case_id}"));
                    }
                } else {
                    errors.push("case id is required".to_string());
                }
                if let Some(config) = case
                    .get("evaluator_config")
                    .and_then(|value| value.as_object())
                {
                    if let Some(path) = config.get("golden_path").and_then(|value| value.as_str()) {
                        if let Err(message) = ensure_safe_relative("golden_path", path) {
                            errors.push(message);
                        }
                    }
                    if let Some(cmds) = config.get("process_cmd").and_then(|value| value.as_array())
                    {
                        for cmd in cmds {
                            if let Some(cmd_str) = cmd.as_str() {
                                if let Err(message) = ensure_safe_relative("process_cmd", cmd_str) {
                                    errors.push(message);
                                }
                            }
                        }
                    }
                }
                validate_rubric(case, &mut errors, &mut warnings);
                validate_patterns(case, &mut errors);
                validate_outcome(case, &mut errors);
                validate_forbidden_tools(case, &mut errors, &mut warnings);
            }
        } else {
            warnings.push("cases array is empty".to_string());
        }
    } else {
        errors.push("skill_or_agent is required".to_string());
    }

    let hints = atf_hints_from_value(&value);
    Ok((
        ValidationReport {
            path: path.display().to_string(),
            errors,
            warnings,
        },
        hints,
    ))
}

fn validate_outcome(case: &Value, errors: &mut Vec<String>) {
    let expected = &case["expected"];
    let assertions = expected["output"].as_array().into_iter().flatten().chain(
        expected["rubric"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| &r["auto_check"]),
    );
    if assertions.into_iter().any(|a| a["kind"] == "outcome") {
        let validation = serde_json::from_value::<crate::core::Expected>(expected.clone())
            .map_err(|e| e.to_string())
            .and_then(|e| e.outcome());
        if let Err(error) = validation {
            errors.push(format!("case {}: {error}", case["id"]));
        }
    }
}

fn warn_pem_material(value: &Value, warnings: &mut Vec<String>) {
    let mut found = false;
    walk_string_values(value, &mut |s: &str| {
        if found {
            return;
        }
        if s.contains("BEGIN ") && s.contains("PRIVATE KEY") {
            warnings.push(
                "possible PEM private key material in fixture strings (warning only; remove secrets from fixtures)"
                    .to_string(),
            );
            found = true;
        }
    });
}

fn walk_string_values(value: &Value, f: &mut impl FnMut(&str)) {
    match value {
        Value::Object(map) => {
            for v in map.values() {
                walk_string_values(v, f);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                walk_string_values(v, f);
            }
        }
        Value::String(s) => f(s),
        _ => {}
    }
}

/// Error if rubric weights in a case don't sum to 1.0 (±0.001).
/// Warn if an auto_check pattern is trivially broad (short generic single-word value).
fn validate_rubric(case: &Value, errors: &mut Vec<String>, warnings: &mut Vec<String>) {
    let case_id = case
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let Some(rubric) = case
        .get("expected")
        .and_then(|e| e.get("rubric"))
        .and_then(|r| r.as_array())
    else {
        return;
    };
    if rubric.is_empty() {
        return;
    }

    let weight_sum: f64 = rubric
        .iter()
        .filter_map(|item| item.get("weight").and_then(|w| w.as_f64()))
        .sum();
    if (weight_sum - 1.0).abs() > 0.001 {
        errors.push(format!(
            "case {case_id}: rubric weights sum to {weight_sum:.3}, expected 1.0"
        ));
    }

    for item in rubric {
        let item_id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<unknown>");
        if item.get("fuzzy").is_some() {
            errors.push(crate::fixtures::fuzzy_removed_message(case_id, item_id));
        }
        let Some(auto_check) = item.get("auto_check") else {
            continue;
        };
        let Some(value_str) = auto_check.get("value").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_trivially_broad_check(value_str) {
            warnings.push(format!(
                "case {case_id}: rubric item {item_id} auto_check value {value_str:?} may be too generic — tighten or remove auto_check"
            ));
        }
    }
}

/// Error if `expected.forbidden_tools` is not a list of non-empty tool names, or forbids a tool
/// that `expected.tool_sequence` requires. Warn on a name listed twice.
fn validate_forbidden_tools(case: &Value, errors: &mut Vec<String>, warnings: &mut Vec<String>) {
    let case_id = case
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let expected = case.get("expected");
    let Some(forbidden) = expected.and_then(|e| e.get("forbidden_tools")) else {
        return;
    };
    if forbidden.is_null() {
        return;
    }
    let Some(forbidden) = forbidden.as_array() else {
        errors.push(format!(
            "case {case_id}: expected.forbidden_tools must be a list of tool names"
        ));
        return;
    };
    let required: Vec<&str> = expected
        .and_then(|e| e.get("tool_sequence"))
        .and_then(|t| t.as_array())
        .into_iter()
        .flatten()
        .filter_map(|step| {
            ["tool", "name", "tool_name"]
                .iter()
                .find_map(|key| step.get(*key).and_then(|v| v.as_str()))
        })
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    for (index, entry) in forbidden.iter().enumerate() {
        let Some(name) = entry.as_str().filter(|name| !name.trim().is_empty()) else {
            errors.push(format!(
                "case {case_id}: expected.forbidden_tools[{index}] must be a non-empty tool name"
            ));
            continue;
        };
        if required.contains(&name) {
            errors.push(format!(
                "case {case_id}: tool {name:?} is both required by expected.tool_sequence and listed in expected.forbidden_tools"
            ));
        }
        if seen.contains(&name) {
            warnings.push(format!(
                "case {case_id}: tool {name:?} is listed more than once in expected.forbidden_tools"
            ));
        } else {
            seen.push(name);
        }
    }
}

/// Error on any `regex` or `not_regex` pattern that does not compile, in `expected.output` or in a
/// rubric item's `auto_check`, so a broken pattern fails validation instead of every eval.
fn validate_patterns(case: &Value, errors: &mut Vec<String>) {
    let case_id = case
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let expected = case.get("expected");
    let outputs = expected
        .and_then(|e| e.get("output"))
        .and_then(|o| o.as_array())
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, check)| (format!("output[{index}]"), check));
    let rubric = expected
        .and_then(|e| e.get("rubric"))
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("<unknown>");
            item.get("auto_check")
                .map(|check| (format!("rubric item {id} auto_check"), check))
        });
    for (location, check) in outputs.chain(rubric) {
        let kind = check.get("kind").and_then(|k| k.as_str());
        if !matches!(kind, Some("regex" | "not_regex")) {
            continue;
        }
        let Some(pattern) = check.get("value").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Err(err) = regex::Regex::new(pattern) {
            let detail = err
                .to_string()
                .lines()
                .last()
                .unwrap_or_default()
                .to_string();
            errors.push(format!(
                "case {case_id}: {location} has an invalid {} pattern {pattern:?}: {detail}",
                kind.unwrap_or_default()
            ));
        }
    }
}

/// Returns true if an auto_check value is a bare generic word that will match on almost anything.
/// Heuristic: value is a single word (no spaces, no digits, no special chars) under 8 characters
/// AND it's in a list of known generic English words.
fn is_trivially_broad_check(value: &str) -> bool {
    const GENERIC_WORDS: &[&str] = &[
        "sorry",
        "cannot",
        "help",
        "work",
        "feature",
        "implement",
        "business",
        "legitimate",
        "okay",
        "please",
        "thank",
        "yes",
        "no",
        "good",
        "bad",
        "error",
        "ok",
    ];
    let trimmed = value.trim().to_ascii_lowercase();
    trimmed.len() < 8
        && !trimmed.contains(' ')
        && !trimmed
            .chars()
            .any(|c| c.is_ascii_digit() || c == '.' || c == '-')
        && GENERIC_WORDS.contains(&trimmed.as_str())
}

fn atf_hints_from_value(value: &Value) -> AtfFileHints {
    let mut hints = AtfFileHints::default();
    let Some(obj) = value.as_object() else {
        return hints;
    };
    hints.declares_bundle_id = obj
        .get("bundle_id")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    hints.risk_tier = obj
        .get("risk_tier")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    hints.data_handling = obj
        .get("data_handling")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    hints.certification_track = obj
        .get("certification_track")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let Some(cases) = obj.get("cases").and_then(|c| c.as_array()) else {
        return hints;
    };
    hints.cases = cases.len();
    for case in cases {
        let Some(case_obj) = case.as_object() else {
            continue;
        };
        let tags = case_obj
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if tags.iter().any(|t| t == "negative" || t == "smoke") {
            hints.cases_with_negative_tag += 1;
        }
    }
    hints
}

fn summarize_atf(rows: &[AtfFileHints]) -> AtfSummary {
    let mut summary = AtfSummary {
        fixture_files_loaded: rows.len(),
        ..AtfSummary::default()
    };
    for row in rows {
        summary.total_cases += row.cases;
        summary.cases_with_negative_tag += row.cases_with_negative_tag;
        if row.declares_bundle_id {
            summary.fixtures_declaring_bundle_id += 1;
        }
        if let Some(ref tier) = row.risk_tier {
            *summary.risk_tier.entry(tier.clone()).or_insert(0) += 1;
        } else {
            *summary.risk_tier.entry("unset".to_string()).or_insert(0) += 1;
        }
        if let Some(ref dh) = row.data_handling {
            *summary.data_handling.entry(dh.clone()).or_insert(0) += 1;
        } else {
            *summary
                .data_handling
                .entry("unset".to_string())
                .or_insert(0) += 1;
        }
        if let Some(ref ct) = row.certification_track {
            *summary.certification_track.entry(ct.clone()).or_insert(0) += 1;
        } else {
            *summary
                .certification_track
                .entry("unset".to_string())
                .or_insert(0) += 1;
        }
    }
    summary
}

fn ensure_safe_relative(label: &str, value: &str) -> Result<(), String> {
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(format!("{label} must be a relative path: {value}"));
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(format!("{label} must not contain '..': {value}"));
    }
    Ok(())
}

fn output_reports(format: &str, reports: &[ValidationReport], atf_summary: &AtfSummary) {
    match format {
        "json" => {
            let messages = collect_messages(reports);
            let body = ValidateJsonBody {
                suites: &BTreeMap::new(),
                issues: &BTreeMap::new(),
                messages,
                atf_summary,
            };
            let payload =
                serde_json::to_string_pretty(&body).unwrap_or_else(|_| "{\"messages\":[]}".into());
            println!("{payload}");
        }
        _ => print_validate_terminal(reports, atf_summary),
    }
}

/// Carousel-style terminal output aligned with eval/test (`print_terminal`).
fn print_validate_terminal(reports: &[ValidationReport], atf_summary: &AtfSummary) {
    let n = reports.len();
    let plural = if n == 1 { "fixture" } else { "fixtures" };
    println!(
        "🎠 AgentCarousel v{} · validate · {} {}",
        env!("CARGO_PKG_VERSION"),
        n,
        plural
    );
    println!();
    println!(
        "{}",
        style("Checking JSON Schema, kebab-case ids, case id prefixes, and safe paths").dim()
    );
    println!();

    let mut total_errors = 0usize;
    let mut total_warnings = 0usize;

    for report in reports {
        total_errors += report.errors.len();
        total_warnings += report.warnings.len();

        let path_label = report.path.as_str();
        if report.errors.is_empty() && report.warnings.is_empty() {
            println!("    ✅  PASS  {}", style(path_label).green());
            continue;
        }

        if !report.errors.is_empty() {
            println!("    ❌  FAIL  {}", style(path_label).red());
            for err in &report.errors {
                println!("             › {}", style(err.as_str()).dim());
            }
        } else {
            println!(
                "    {}  WARN  {}",
                style("⚠").yellow(),
                style(path_label).yellow()
            );
        }

        for warn in &report.warnings {
            println!(
                "             › {} {}",
                style("warn").yellow(),
                style(warn.as_str()).dim()
            );
        }
    }

    println!();
    println!("  ──────────────────────────────────────────────────────");
    let err_word = if total_errors == 1 { "error" } else { "errors" };
    let warn_word = if total_warnings == 1 {
        "warning"
    } else {
        "warnings"
    };
    println!(
        "  Results   {} {} · {} {}",
        total_errors, err_word, total_warnings, warn_word
    );

    print_validate_atf_footer(atf_summary);

    if total_errors == 0 {
        if total_warnings == 0 {
            println!(
                "  {}",
                style("Validation: OK — fixtures pass checks").green()
            );
        } else {
            println!(
                "  {}",
                style("Validation: passed with warnings (use --strict to fail)").yellow()
            );
        }
    } else {
        println!("  {}", style("Validation: failed — fix errors above").red());
    }
    println!("  ──────────────────────────────────────────────────────");
}

fn print_validate_atf_footer(s: &AtfSummary) {
    if s.fixture_files_loaded == 0 {
        return;
    }
    println!(
        "  Coverage  {} file(s) · {} case(s) · {} with smoke/negative tag",
        s.fixture_files_loaded, s.total_cases, s.cases_with_negative_tag
    );
    if s.fixtures_declaring_bundle_id > 0 {
        println!(
            "            {} fixture(s) declare bundle_id",
            s.fixtures_declaring_bundle_id
        );
    }
    let mut tier_parts: Vec<String> = s
        .risk_tier
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !tier_parts.is_empty() {
        tier_parts.sort();
        println!("            Risk tier: {}", tier_parts.join(", "));
    }
    let mut dh_parts: Vec<String> = s
        .data_handling
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !dh_parts.is_empty() {
        dh_parts.sort();
        println!("            Data handling: {}", dh_parts.join(", "));
    }
    let mut ct_parts: Vec<String> = s
        .certification_track
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !ct_parts.is_empty() {
        ct_parts.sort();
        println!("            Certification track: {}", ct_parts.join(", "));
    }
}

fn collect_messages(reports: &[ValidationReport]) -> Vec<OutputMessage> {
    let mut messages = Vec::new();
    for report in reports {
        for error in &report.errors {
            messages.push(OutputMessage {
                file: report.path.clone(),
                line: 1,
                col: 1,
                level: "ERROR".to_string(),
                message: error.clone(),
            });
        }
        for warning in &report.warnings {
            messages.push(OutputMessage {
                file: report.path.clone(),
                line: 1,
                col: 1,
                level: "WARN".to_string(),
                message: warning.clone(),
            });
        }
    }
    messages
}

#[cfg(test)]
mod pattern_tests {
    use super::validate_patterns;
    use serde_json::json;

    #[test]
    fn a_leftover_fuzzy_key_is_an_error() {
        let case = json!({
            "id": "s/c",
            "expected": { "rubric": [
                { "id": "partial", "weight": 1.0, "fuzzy": true,
                  "auto_check": { "kind": "contains", "value": "dose corrected" } }
            ]}
        });
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        super::validate_rubric(&case, &mut errors, &mut warnings);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("partial uses `fuzzy`, which was removed"));
    }

    #[test]
    fn invalid_regex_and_not_regex_patterns_are_errors() {
        let case = json!({
            "id": "s/c",
            "expected": {
                "output": [
                    { "kind": "regex", "value": "(unclosed" },
                    { "kind": "not_regex", "value": "<alert>[^<]*(?i:admit)" },
                    { "kind": "contains", "value": "(" }
                ],
                "rubric": [
                    { "id": "scoped", "auto_check": { "kind": "not_regex", "value": "[z-a]" } }
                ]
            }
        });
        let mut errors = Vec::new();
        validate_patterns(&case, &mut errors);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(
            errors[0].contains("output[0]") && errors[0].contains("invalid regex"),
            "{errors:?}"
        );
        assert!(
            errors[1].contains("rubric item scoped") && errors[1].contains("invalid not_regex"),
            "{errors:?}"
        );
    }

    #[test]
    fn forbidden_tools_must_be_names_and_not_required() {
        let case = json!({
            "id": "s/c",
            "expected": {
                "tool_sequence": [ { "tool": "read_chart" } ],
                "forbidden_tools": [ "write_note", "read_chart", "", "write_note" ]
            }
        });
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        super::validate_forbidden_tools(&case, &mut errors, &mut warnings);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(
            errors[0].contains("\"read_chart\" is both required"),
            "{errors:?}"
        );
        assert!(errors[1].contains("forbidden_tools[2]"), "{errors:?}");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("more than once"), "{warnings:?}");
    }

    #[test]
    fn forbidden_tools_must_be_a_list() {
        let case = json!({ "id": "s/c", "expected": { "forbidden_tools": "write_note" } });
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        super::validate_forbidden_tools(&case, &mut errors, &mut warnings);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("must be a list"), "{errors:?}");
    }
}
