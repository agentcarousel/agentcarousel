//! A carousel is a repeated evaluation followed by comparison and evidence checks.
use super::config::ResolvedConfig;
use super::planning::{Dispatch, Options, Plan, Source};
use super::view::{Layout, Mark};
use super::{compare, export, framework, profile, project, verify};
use crate::runtime::observations::Mode;
use crate::{
    core::{CaseStatus, Run},
    reporters,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::IsTerminal,
    path::{Path, PathBuf},
};

/// One request for both spellings. With no path resolve the nearest project.
/// Review fresh execution before dispatch. Offline requests never grant
/// generation authority. See docs/reference.md#run-options for accepted shapes.
#[derive(Debug, clap::Args)]
pub struct Args {
    #[command(flatten)]
    pub selection: Options,
    /// Show the plan without running tests or contacting a model.
    #[arg(long, conflicts_with = "approve_plan")]
    dry_run: bool,
    /// Approve the exact fresh run digest shown by --preview.
    #[arg(long, conflicts_with_all=["preview","offline"])]
    approve_plan: Option<String>,
    /// Keep additional individual replies in local history. Review before exporting.
    #[arg(long)]
    capture_responses: bool,
    #[command(flatten)]
    pub(super) engine: super::eval::EvalArgs,
    #[arg(skip)]
    pub(super) direct: bool,
    /// Check local fixtures and recorded responses.
    #[arg(long)]
    offline: bool,
    /// Use the built-in recorded example.
    #[arg(long, requires = "offline")]
    example: bool,
    /// Submit one asynchronous job per repetition after approval.
    #[arg(long)]
    batch: bool,
    /// Send mock answers to the selected external judge.
    #[arg(long, requires = "judge")]
    judge_recordings: bool,
    /// Directory runtime kind.
    #[arg(long)]
    runtime: Option<crate::runtime::project::Kind>,
    /// Existing directory agent endpoint.
    #[arg(long)]
    agent_endpoint: Option<String>,
    /// Directory runtime mode.
    #[arg(long,value_parser=["instructions","simulated","real","all"])]
    mode: Option<String>,
    /// List directory run history.
    #[arg(long)]
    history: bool,
    /// Write an HTML report.
    #[arg(long)]
    html: Option<PathBuf>,
    /// Save evidence for verification.
    #[arg(long)]
    evidence: Option<PathBuf>,
    /// Live model for an instruction project.
    #[arg(long, conflicts_with = "offline")]
    model: Option<String>,
    /// Ollama server for a live skill.
    #[arg(long, conflicts_with = "offline")]
    endpoint: Option<String>,
    /// Compare against a specific carousel ID or history tag.
    #[arg(long)]
    baseline: Option<String>,
    /// Fail if no compatible baseline is available.
    #[arg(long)]
    require_baseline: bool,
}
/// Local Ollama generation can run directly. Explicit digests always bind,
/// even for loopback. CI and other destinations still require review.
pub(super) fn needs_review(
    approval: Option<&str>,
    digest: &str,
    ci: bool,
    model: Option<&str>,
    endpoint: Option<&str>,
) -> bool {
    if let Some(value) = approval {
        return value != digest;
    }
    ci || std::env::var_os("CI").is_some()
        || !model.is_some_and(|m| m.starts_with("ollama/"))
        || !endpoint.is_some_and(|url| !profile::remote(url))
}

pub(super) struct FixtureRequest {
    pub preview: bool,
    pub ci: bool,
    pub verbose: bool,
    pub approval: Option<String>,
    pub html: Option<PathBuf>,
    pub evidence: Option<PathBuf>,
}

/// Materialize the already scored run without replacing existing files.
pub(super) fn reports(
    run: &Run,
    html: Option<&Path>,
    evidence: Option<&Path>,
    archive: Option<&Path>,
) -> Result<(), String> {
    use std::io::Write;
    if let Some(out) = evidence {
        let temp = tempfile::tempdir().map_err(io)?;
        let path = temp.path().join("run.tar.gz");
        let input = if let Some(p) = archive {
            p
        } else {
            export::completed(run, &path)?;
            verify::check_archive(&path)?;
            &path
        };
        let mut file = export::temporary(out)?;
        std::io::copy(&mut fs::File::open(input).map_err(io)?, &mut file).map_err(io)?;
        file.persist_noclobber(out).map_err(|e| e.to_string())?;
    }
    if let Some(out) = html {
        let escape = |v: &str| {
            v.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let mut file = export::temporary(out)?;
        write!(
            file,
            "<!doctype html><meta charset=utf-8><meta http-equiv=Content-Security-Policy content=\"default-src 'none'\"><title>AgentCarousel</title><h1>Run {}</h1>",
            escape(&run.id.0)
        )
        .map_err(io)?;
        if let Some(r) = &run.summary.reliability {
            write!(
                file,
                "<pre>{}</pre>",
                escape(&super::results::display(r, Layout::plain(100)))
            )
            .map_err(io)?;
        }
        write!(file, "<table><tr><th>Test</th><th>Result</th></tr>").map_err(io)?;
        for case in &run.cases {
            write!(
                file,
                "<tr><td>{}</td><td>{:?}</td></tr>",
                escape(&case.case_id.0),
                case.status
            )
            .map_err(io)?
        }
        write!(file, "</table>").map_err(io)?;
        file.persist_noclobber(out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn invalid(json_mode: bool, message: &str) -> i32 {
    let hint = if message == "Choose at least one repetition." {
        "agc run --repeat 1"
    } else {
        "agc run --help"
    };
    if json_mode {
        super::output::JsonOutput::err(
            "carousel",
            super::output::JsonError::new("invalid_args", message)
                .with_suggestions([hint.to_owned()]),
        )
        .print()
    } else {
        let ui = Layout::stderr();
        eprintln!("{}\n  {}", ui.status(Mark::Fail, message), ui.command(hint))
    }
    2
}

impl Args {
    /// Resolve a parsed request once. Bundle replay and directory execution
    /// finish here before project configuration or a fixture runner can start.
    pub(super) fn route(&mut self, json_mode: bool, no_color: bool) -> Result<Option<i32>, String> {
        use crate::runtime::project::{execute, DirectoryArgs};
        let s = &mut self.selection;
        s.preview |= self.dry_run;
        if s.repeat == Some(0) {
            return Err("Choose at least one repetition.".into());
        }
        if s.tools.as_deref() == Some("disabled") {
            s.tools = Some("none".into())
        }
        if s.filter
            .as_ref()
            .is_some_and(|f| f.is_empty() || globset::Glob::new(f).is_err())
        {
            return Err("Choose a valid test filter.".into());
        }
        let e = &mut self.engine;
        let adapter = e.agent_cmd.is_some() || e.agent_url.is_some();
        let advanced = adapter
            || self.batch
            || e.generator_endpoint.is_some()
            || e.judge
            || e.judge_endpoint.is_some()
            || e.judge_model.is_some()
            || e.disable_max_tokens;
        let fixture = e.mock_dir.is_some()
            || e.run_id.is_some()
            || e.config.is_some()
            || e.concurrency.is_some()
            || e.timeout.is_some()
            || e.filter_tags.is_some()
            || e.fail_on_severity.is_some()
            || e.seed != 0
            || e.evaluator != "rules";
        let runtime = self.runtime.is_some()
            || self.mode.is_some()
            || self.agent_endpoint.is_some()
            || self.history;
        let reports = self.html.is_some() || self.evidence.is_some();
        let baseline = self.baseline.is_some() || self.require_baseline;
        let conflict = "Incompatible run options. Check agc run --help.";
        if self.batch && (reports || e.run_id.is_some())
            || self.html.is_some() && self.html == self.evidence
            || self.batch && (adapter || s.fail_fast || self.judge_recordings)
            || e.filter_tags.is_some() && s.tag.is_some()
        {
            return Err(conflict.into());
        }
        if self.offline {
            if runtime
                || advanced
                || s.target.is_some()
                || s.tools.as_deref().is_some_and(|t| t != "none")
                || !matches!(e.evaluator.as_str(), "rules" | "golden")
            {
                return Err("Use --offline without live settings or executable evaluators.".into());
            }
            if self.example || (e.paths.is_empty() && s.suite.is_none() && !fixture) {
                if !e.paths.is_empty()
                    || fixture
                    || s.suite.is_some()
                    || self.capture_responses
                    || baseline
                    || reports
                    || s.fail_fast
                {
                    return Err(conflict.into());
                }
                return Ok(Some(super::authoring::offline::dispatch(
                    self.example,
                    s,
                    json_mode,
                )));
            }
        }
        let dir = e.paths.first().cloned().unwrap_or_else(|| ".".into());
        let project = dir.join(".agc/project.toml").exists();
        let configured = dir.join(".agc/runtime/config.json").is_file();
        if !self.offline
            && !runtime
            && project
            && configured
            && s.suite.is_none()
            && s.target.is_none()
        {
            return Err(
                "Multiple projects found. Please choose --suite fixtures or --suite suite.json."
                    .into(),
            );
        }
        if runtime
            || !self.offline
                && (s.suite.as_deref() == Some("suite.json")
                    || configured
                        && s.suite.is_none()
                        && !matches!(s.target.as_deref(), Some("local" | "skill" | "fixture")))
        {
            if e.paths.len() > 1
                || advanced
                || fixture
                || self.approve_plan.is_some()
                || self.baseline.is_some()
                || self.capture_responses
            {
                return Err(conflict.into());
            }
            return Ok(Some(execute(DirectoryArgs {
                include_tests: false,
                reject_additions: None,
                action: "carousel".into(),
                dir,
                runtime: self.runtime.take(),
                model: self.model.take(),
                endpoint: self
                    .endpoint
                    .take()
                    .unwrap_or_else(|| "http://127.0.0.1:11434".into()),
                agent_endpoint: self.agent_endpoint.take(),
                image: None,
                selection: s.clone(),
                resume: None,
                approve_sha256: None,
                approve_expectations: None,
                approve_execution: None,
                approve_requests: None,
                approve_baseline: None,
                require_baseline: self.require_baseline,
                json: json_mode,
                no_color,
                mode: self.mode.take(),
                history: self.history,
                evidence: self.evidence.take(),
                html: self.html.take(),
            })));
        }
        // Project preparation may change directory. Keep explicit output
        // destinations relative to the caller and bind them before approval.
        for path in [&mut self.html, &mut self.evidence].into_iter().flatten() {
            *path = std::path::absolute(&*path).map_err(io)?;
        }
        if self.html.is_some() && self.html == self.evidence {
            return Err(conflict.into());
        }
        self.direct = advanced
            || self.offline && s.suite.is_none()
            || !self.offline
                && s.target.is_none()
                && s.suite.is_none()
                && (fixture
                    || e.paths.len() > 1
                    || !project && dir.is_dir() && !e.paths.is_empty());
        if self.direct {
            if s.target.is_some()
                || s.suite.is_some()
                || baseline
                || self.endpoint.is_some()
                || s.tools
                    .as_deref()
                    .is_some_and(|t| t != if adapter { "simulated" } else { "none" })
            {
                return Err(conflict.into());
            }
            e.runs = s
                .repeat
                .unwrap_or(if self.offline || self.judge_recordings {
                    1
                } else {
                    super::planning::DEFAULT_REPEAT
                });
            e.fail_fast = s.fail_fast;
            e.filter = s.filter.clone();
            if let Some(tag) = &s.tag {
                e.filter_tags = Some(vec![tag.clone()])
            }
            e.capture_responses = self.capture_responses;
            e.model = self.model.take();
            e.execution_mode = if self.offline || self.judge_recordings {
                crate::runner::GenerationMode::MockOnly
            } else if self.batch {
                crate::runner::GenerationMode::Batch
            } else {
                crate::runner::GenerationMode::Live
            };
        } else {
            if fixture || e.paths.len() > 1 {
                return Err(conflict.into());
            }
            if let Some(path) = e.paths.first() {
                if path.is_dir() {
                    std::env::set_current_dir(path).map_err(io)?
                } else if s.suite.is_some() {
                    return Err(conflict.into());
                } else {
                    s.suite = Some(path.to_str().ok_or(conflict)?.to_owned())
                }
            }
        }
        Ok(None)
    }
}
const ROOT: &str = ".agc/evidence";
fn io(e: std::io::Error) -> String {
    e.to_string()
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
}
fn checked(p: &Path) -> Result<(), String> {
    framework::checked_under(Path::new("."), p)
}

// The index stays beside the exact archive produced by this project. Never
// re-export a baseline against the current (potentially changed) working tree.
#[derive(serde::Serialize, serde::Deserialize)]
struct Record {
    id: String,
    mode: String,
    suite: String,
    archive: String,
    cases: BTreeMap<String, String>,
}
fn valid_carousel_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn directory(id: &str) -> Result<PathBuf, String> {
    if !valid_carousel_id(id) {
        return Err("Invalid carousel ID".into());
    }
    let dir = Path::new(ROOT).join(id);
    checked(&dir)?;
    Ok(dir)
}
fn load_record(id: &str) -> Result<Record, String> {
    reporters::policy::check_run(id).map_err(|e| e.to_string())?;
    let path = directory(id)?.join("index.json");
    checked(&path)?;
    let rec: Record = serde_json::from_slice(
        &fs::read(&path).map_err(|_| format!("Missing project evidence for baseline {id}"))?,
    )
    .map_err(|e| e.to_string())?;
    if rec.id != id {
        return Err("Incorrect baseline index".into());
    }
    Ok(rec)
}
pub(super) fn has_archive(id: &str) -> Result<bool, String> {
    if !valid_carousel_id(id) {
        return Ok(false);
    }
    let index = directory(id)?.join("index.json");
    checked(&index)?;
    index.try_exists().map_err(io)
}

fn read_archive(previous: &Record) -> Result<(Run, PathBuf), String> {
    reporters::policy::archive(&previous.id, &previous.archive).map_err(|e| e.to_string())?;
    let archive = directory(&previous.id)?.join("run.tar.gz");
    checked(&archive)?;
    if digest(fs::read(&archive).map_err(io)?) != previous.archive {
        return Err("Baseline archive changed".into());
    }
    let before = verify::verified_run(&archive)?;
    if before.id.0 != previous.id
        || before.cases.len() != previous.cases.len()
        || before
            .cases
            .iter()
            .any(|c| !previous.cases.contains_key(&c.case_id.0))
    {
        return Err("Baseline archive does not match its index".into());
    }
    Ok((before, archive))
}

pub(super) fn restored_run(id: &str) -> Result<Option<(Run, String)>, String> {
    if !has_archive(id)? {
        return Ok(None);
    }
    let record = load_record(id)?;
    Ok(Some((read_archive(&record)?.0, record.archive)))
}

const MODES: [&str; 4] = ["live", "agent", "replay", "fixture"];

fn check_stable(mode: &str) -> Result<(), String> {
    let pending = Path::new(ROOT).join(format!("{mode}-stable.pending"));
    checked(&pending)?;
    if pending.try_exists().map_err(io)? {
        return Err(format!(
            "Unfinished stable tag update. Verify the ID in {} and repeat 'agc compare tag ID --name stable'.",
            pending.display()
        ));
    }
    Ok(())
}

pub(super) fn check_stable_tag() -> Result<(), String> {
    MODES.into_iter().try_for_each(check_stable)
}

// Keep stable selections independent when several projects share SQLite history.
pub(super) fn pin_stable(id: &str) -> Result<Option<PathBuf>, String> {
    if !has_archive(id)? {
        return Ok(None);
    }
    let rec = load_record(id)?;
    if !MODES.contains(&rec.mode.as_str()) {
        return Err("Unknown execution mode".into());
    }
    let path = Path::new(ROOT).join(format!("{}-stable", rec.mode));
    checked(&path)?;
    checked(&path.with_extension("pending"))?;
    if path.try_exists().map_err(io)? && !path.is_file() {
        return Err("Expected a regular stable marker file".into());
    }
    Ok(Some(path))
}

// Recorded replies are the behavior being scored. Keep routing, simulated
// tools and all other mock fields in the identity of the reviewed suite.
fn replay_inputs(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut mocks: Vec<Value> = serde_json::from_slice(bytes).ok()?;
    let mut changed = false;
    for entry in &mut mocks {
        if entry["tool"] == "agent_response" && entry["response"].is_string() {
            entry["response"] = json!("");
            changed = true;
        }
    }
    changed.then(|| serde_json::to_vec(&mocks).expect("JSON mock values"))
}

pub(super) fn annotations(id: &str) -> Option<Value> {
    let p = directory(id).ok()?.join("requirements.json");
    checked(&p).ok()?;
    let data: Value = serde_json::from_slice(&fs::read(p).ok()?).ok()?;
    (data["run_id"] == id).then(|| data["findings"].clone())
}
fn suite(mode: &str, file: Option<&str>) -> Result<(Record, BTreeMap<String, Value>), String> {
    let mut contracts = BTreeMap::new();
    let mut hash = Sha256::new();
    let mut cases = BTreeMap::new();
    for root in [file.unwrap_or(".agc/fixtures"), ".agc/mocks"] {
        checked(Path::new(root))?;
        if !Path::new(root).try_exists().map_err(io)? {
            continue;
        }
        for item in walkdir::WalkDir::new(root).sort_by_file_name() {
            let item = item.map_err(|e| e.to_string())?;
            if item.file_type().is_symlink() {
                return Err("Refusing a symlink in the reviewed suite".into());
            }
            if !item.file_type().is_file() {
                continue;
            }
            let p = item.path();
            let bytes = fs::read(p).map_err(io)?;
            hash.update(p.as_os_str().as_encoded_bytes());
            let inputs = if mode == "replay"
                && root.ends_with("mocks")
                && p.extension().is_some_and(|e| e == "json")
            {
                replay_inputs(&bytes)
            } else {
                None
            };
            hash.update(Sha256::digest(inputs.as_deref().unwrap_or(&bytes)));
            if (root.ends_with("fixtures") || file == Some(root))
                && matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("yaml" | "yml" | "toml")
                )
            {
                let file = crate::fixtures::load_fixture(p).map_err(|e| e.to_string())?;
                for case in file.cases {
                    let mut d = digest(serde_json::to_vec(&case).map_err(|e| e.to_string())?);
                    if let Some(contract) = super::findings::contract(p, &bytes) {
                        let mut criteria = contract.clone();
                        for k in ["sources", "limitations", "questions", "title"] {
                            criteria.as_object_mut().unwrap().remove(k);
                        }
                        d = digest(json!([d, criteria]).to_string());
                        hash.update(d.as_bytes());
                        contracts.insert(case.id.0.clone(), contract);
                    }
                    if cases.insert(case.id.0, d).is_some() {
                        return Err("Duplicate case ID. Run agc validate".into());
                    }
                }
            }
        }
    }
    if cases.is_empty() {
        return Err("No accepted cases. Run agc discover, then agc review.".into());
    }
    Ok((
        Record {
            id: ulid::Ulid::new().to_string(),
            mode: mode.into(),
            suite: digest(hash.finalize()),
            archive: String::new(),
            cases,
        },
        contracts,
    ))
}
struct Event {
    case: String,
    completed: usize,
    status: Option<CaseStatus>,
}

/// Cumulative counts over the ordered events of a single run. Start at
/// zero. Each known case advances once per one-based rotation. Ignore
/// duplicates and gaps. Skips advance the position without earning credit.
pub(super) struct Progress {
    failed: usize,
    cases: BTreeMap<String, usize>,
    passed: usize,
    runs: usize,
    done: usize,
}

impl Progress {
    pub(super) fn new(tests: &[String], runs: u32) -> Self {
        Self {
            failed: 0,
            cases: tests.iter().map(|id| (id.clone(), 0)).collect(),
            runs: runs as usize,
            done: 0,
            passed: 0,
        }
    }

    pub(super) fn record(&mut self, id: &str, completed: usize, status: CaseStatus) {
        if let Some(line) = self.update(
            Event {
                case: id.into(),
                completed,
                status: Some(status),
            },
            Layout::stderr(),
        ) {
            eprintln!("{line}")
        }
    }
    fn update(&mut self, event: Event, ui: Layout) -> Option<String> {
        let total = self.cases.len() * self.runs;
        let seen = self.cases.get_mut(&event.case)?;
        match event.status {
            None if event.completed == 0 && *seen == 0 => {}
            Some(status) if event.completed == *seen + 1 && event.completed <= self.runs => {
                *seen += 1;
                self.failed += usize::from(status == CaseStatus::Failed);
                self.passed += usize::from(status == CaseStatus::Passed);
                self.done += usize::from(status != CaseStatus::Skipped);
            }
            _ => return None,
        }
        ui.progress(self.done, self.passed, total).map(|line| {
            format!(
                "{line}\nFailed {}  Remaining {}",
                self.failed,
                total - self.done
            )
        })
    }
}

fn snapshot(file: Option<&str>, mode: &str, config: &ResolvedConfig) -> Result<String, String> {
    let target = match mode {
        "agent" => json!(framework::trust::resolve()?.identity),
        "fixture" => Value::Null,
        _ => match project::load()? {
            project::Project::Skill(p) => json!(p.digest),
            _ => return Err("Target changed".into()),
        },
    };
    let manifest = if mode == "fixture" {
        None
    } else {
        Some(digest(fs::read(".agc/project.toml").map_err(io)?))
    };
    Ok(digest(
        json!([
            std::env::current_dir().map_err(io)?,
            manifest,
            target,
            suite(mode, file)?.0.suite,
            super::config::config_hash(config)
        ])
        .to_string(),
    ))
}

fn current(file: Option<&str>, mode: &str, plan: &Plan) -> bool {
    let Ok(mut cfg) = super::config::load_config(None) else {
        return false;
    };
    let Ok(local) = super::local_config::LocalProfile::try_load() else {
        return false;
    };
    local.apply_to(&mut cfg);
    (mode != "agent" || framework::trust::authorize().is_ok())
        && snapshot(file, mode, &cfg).is_ok_and(|hash| hash == plan.source.binding)
}

fn counts(run: &Run) -> Value {
    let mut result = json!({});
    for c in &run.cases {
        let attempts = c
            .metrics
            .rotations_v1
            .as_ref()
            .map(|r| r.attempts.as_slice())
            .unwrap_or_default();
        let passes = attempts
            .iter()
            .filter(|a| a.status == CaseStatus::Passed)
            .count();
        let observations = attempts.iter().map(|a| json!(a)).collect::<Vec<_>>();
        let variation = super::view::variation(&observations);
        result[&c.case_id.0] = json!({
            "status": c.status, "passed": passes,
            "attempts": attempts.iter().filter(|a| a.status != CaseStatus::Skipped).count(),
            "representative": c.trace.final_output, "observations": observations,
            "variation": variation, "error": c.error
        });
    }
    result
}
fn execute(
    a: Args,
    json_mode: bool,
    quiet: bool,
    verbose: bool,
    config: &ResolvedConfig,
) -> Result<Value, String> {
    let threshold = config.report.regression_threshold;
    let mut opts = a.selection;
    if a.offline {
        opts.repeat = Some(opts.repeat.unwrap_or(1))
    }
    let file = opts.suite.as_deref().filter(|s| *s != "fixtures");
    if let Some(f) = file {
        checked(Path::new(f))?;
        if !Path::new(f).is_file() {
            return Err("Choose an existing project-relative suite file.".into());
        }
    }
    let standalone = file.is_some() && !Path::new(".agc/project.toml").exists();
    let (agent, prompt) = if standalone {
        (false, None)
    } else {
        match project::load()? {
            project::Project::Skill(prompt) => (false, Some(prompt)),
            project::Project::Framework => (true, None),
            _ => return Err("Supply --agent-cmd for a stdio project.".into()),
        }
    };
    if agent && (a.offline || a.model.is_some() || a.endpoint.is_some()) || standalone && a.offline
    {
        return Err(
            "An agent cannot be used with a separate model, endpoint or recorded response.".into(),
        );
    }
    let mode = if agent {
        "agent"
    } else if a.offline {
        "replay"
    } else if standalone {
        "fixture"
    } else {
        "live"
    };
    let (mut rec, contracts) = suite(mode, file)?;
    let paths = vec![PathBuf::from(file.unwrap_or(".agc/fixtures"))];
    let mut files = super::fixture_utils::collect_fixture_paths(&paths);
    files.sort();
    let loaded = files
        .iter()
        .map(|p| crate::fixtures::load_fixture(p).map_err(|_| "Check the suite with agc validate."))
        .collect::<Result<Vec<_>, _>>()?;
    let cases = crate::runner::flatten_cases(loaded);
    let (target, destinations, mut permissions, tools, model, endpoint, repeat) = if agent {
        let adapter = framework::trust::resolve()?;
        let dest = match adapter.adapter {
            crate::runner::AgentAdapterConfig::Http(http) => http.endpoint().to_string(),
            _ => "Local application".into(),
        };
        (
            "local",
            vec![dest],
            vec!["Application access, simulated protocol tools only".into()],
            Mode::Simulated,
            None,
            None,
            None,
        )
    } else if a.offline {
        (
            "skill",
            vec!["Local recordings".into()],
            vec![],
            Mode::Instructions,
            None,
            None,
            None,
        )
    } else {
        if standalone && a.model.is_none() {
            return Err("Specify --model for a standalone fixture.".into());
        }
        let resolved = profile::resolve("generator", a.model, a.endpoint)?;
        let model = resolved
            .model
            .ok_or("Choose a model with agc config or supply --model")?;
        if model.is_empty()
            || model.chars().any(char::is_whitespace)
            || model.ends_with('/')
            || model.chars().any(char::is_control)
        {
            return Err("Specify a valid generator model.".into());
        }
        if !model.starts_with("ollama/") && resolved.endpoint.is_some() {
            return Err("An endpoint override requires Ollama".into());
        }
        let mut dest = vec![model.clone()];
        dest.extend(resolved.endpoint.clone());
        (
            if standalone { "fixture" } else { "skill" },
            dest,
            vec!["Send instructions and selected messages".into()],
            Mode::Instructions,
            Some(model),
            resolved.endpoint,
            Some(resolved.runs),
        )
    };
    if endpoint
        .as_deref()
        .is_some_and(|url| url.ends_with("/api/chat"))
        && model.as_deref().is_some_and(|m| m.starts_with("ollama/"))
    {
        permissions.push(crate::providers::custom::CHAT_POLICY.into());
    }
    if !a.offline
        && model.as_deref().is_some_and(|m| m.starts_with("ollama/"))
        && crate::providers::live_view::requested()
    {
        permissions.push(crate::providers::live_view::POLICY.into());
    }
    if a.capture_responses {
        permissions.push("Save additional responses in local history".into());
    }
    permissions.push(format!(
        "Default timeout {} seconds",
        config.runner.timeout_secs
    ));
    let source = Source {
        project: std::env::current_dir()
            .map_err(io)?
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        target: target.into(),
        suite: file.unwrap_or("fixtures").into(),
        binding: snapshot(file, mode, config)?,
        destinations,
        permissions,
        modes: vec![tools],
        allowed: vec![tools],
        repeat,
    };
    let mut plan = opts.resolve(
        source,
        cases.iter().map(|c| {
            (
                c.id.0.as_str(),
                c.description.as_deref().unwrap_or(""),
                c.tags.as_slice(),
            )
        }),
    )?;
    plan.verbose = verbose;
    if config.eval.default_evaluator != "rules"
        || cases
            .iter()
            .filter(|c| plan.tests.contains(&c.id.0))
            .any(|c| {
                c.input.env_overrides.is_some()
                    || c.evaluator_config.as_ref().is_some_and(|e| {
                        e.evaluator != "rules" || e.process_cmd.is_some() || e.golden_path.is_some()
                    })
            })
    {
        return Err("Use rules without environment overrides or executable evaluators.".into());
    }
    let runs = plan.repeat;
    if a.offline && runs > 1 {
        let mocks = crate::fixtures::MockEngine::load_dir(Path::new(".agc/mocks"))
            .map_err(|_| "Check mock files.")?;
        if plan.tests.iter().any(|id| {
            (1..=runs).any(|n| {
                mocks
                    .indexed(&json!({"case_id":id,"repetition":n}))
                    .is_none()
            })
        }) {
            return Err(
                "Supply one distinct mock per test and repetition or use --repeat 1.".into(),
            );
        }
    }
    let consent = digest(
        json!([
            plan.source,
            plan.tests,
            runs,
            plan.fail_fast,
            a.capture_responses,
            a.html,
            a.evidence
        ])
        .to_string(),
    );
    if opts.preview {
        if !json_mode {
            let l = Layout::stdout();
            println!(
                "{}\n{}",
                plan.display(),
                l.field("Plan SHA-256", &consent, None)
            )
        }
        return Ok(json!({"status":"preview","plan":plan,"sha256":consent,"started":0}));
    }
    if agent
        && framework::trust::authorize().is_err()
        && (json_mode || opts.ci || std::env::var_os("CI").is_some())
    {
        eprintln!("Untrusted integration. Review agc trust --target local --show.");
        return Ok(
            json!({"status":"review_required","started":0,"planned":plan.planned,"next":"Untrusted integration. Review agc trust --target local --show."}),
        );
    }
    if !a.offline
        && (needs_review(
            a.approve_plan.as_deref(),
            &consent,
            opts.ci,
            model.as_deref(),
            endpoint.as_deref(),
        ) || agent
            && framework::trust::ensure_approved(
                !json_mode
                    && !opts.ci
                    && std::env::var_os("CI").is_none()
                    && std::io::stdin().is_terminal(),
            )
            .is_err())
    {
        return Ok(
            json!({"status":"review_required","started":0,"planned":plan.planned,"next":"Review agc carousel --preview and pass --approve-plan with the reviewed digest. Check agc trust --target local for an agent."}),
        );
    }
    // Preserve the complete archive index, including excluded rows.

    if plan.tests.len() != plan.total {
        rec.suite = digest(json!([rec.suite, plan.tests]).to_string())
    }
    let mut args = super::eval::EvalArgs::carousel(
        rec.id.clone(),
        runs,
        model,
        endpoint,
        agent,
        a.offline,
        a.capture_responses,
    );
    args.paths = paths.clone();
    args.mock_dir = Some(".agc/mocks".into());
    args.prompt = prompt;
    let dir = directory(&rec.id)?;
    let marker = Path::new(ROOT).join(format!("{mode}-baseline"));
    checked(&marker)?;
    let stable = Path::new(ROOT).join(format!("{mode}-stable"));
    checked(&stable)?;
    let explicit = a.baseline.is_some();
    let use_stable = a.baseline.as_deref().is_none_or(|n| n == "stable");
    let selected = if use_stable && stable.try_exists().map_err(io)? {
        Some(fs::read_to_string(&stable).map_err(io)?)
    } else if let Some(name) = a.baseline {
        // Exact project IDs work even when only the archive was restored.
        if has_archive(&name)? {
            Some(name)
        } else {
            Some(reporters::project_baseline_id(&name).map_err(|e| e.to_string())?)
        }
    } else if marker.exists() {
        Some(fs::read_to_string(&marker).map_err(io)?)
    } else {
        None
    };
    if use_stable {
        check_stable(mode)?;
    }
    let mut changes = Value::Null;
    let mut unchanged = None;
    let mut base = None;
    if let Some(id) = selected {
        let previous = load_record(&id)?;
        if previous.mode != mode {
            return Err("Incompatible baseline execution mode".into());
        }
        let (before, archive) = read_archive(&previous)?;
        if previous.suite != rec.suite {
            changes = json!({"added":rec.cases.keys().filter(|k|!previous.cases.contains_key(*k)).collect::<Vec<_>>(),
               "removed":previous.cases.keys().filter(|k|!rec.cases.contains_key(*k)).collect::<Vec<_>>(),
               "modified":rec.cases.iter().filter(|(k,v)|previous.cases.get(*k).is_some_and(|old|old!=*v)).map(|(k,_)|k).collect::<Vec<_>>()});
            {
                let eligible = rec
                    .cases
                    .iter()
                    .filter(|(key, value)| previous.cases.get(*key) == Some(*value))
                    .map(|(key, _)| key.clone())
                    .collect::<Vec<_>>();
                unchanged = Some((before, eligible));
            }
            if explicit || a.require_baseline {
                return Err(format!(
                    "Reviewed suite changed. Establish a compatible baseline. {changes}"
                ));
            }
        } else {
            base = Some((before, archive));
        }
    } else if a.require_baseline {
        return Err("No compatible baseline. Restore trusted project evidence.".into());
    }
    let internal = super::GlobalOptions {
        json: false,
        quiet: true,
        verbose: 0,
    };
    let mut validation = super::validate::ValidateArgs::for_paths(paths);
    if file.is_none() && Path::new("tests").exists() {
        checked(Path::new("tests"))?;
        validation.paths.push("tests".into())
    }
    if super::validate::validate(validation, config, &internal, true) != 0 {
        return Err("Run agc validate to correct the suite.".into());
    }
    let progress = !json_mode
        && !quiet
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal()
        && std::env::var_os("CI").is_none();
    if progress {
        let sep = Layout::stderr().separator();
        super::view::heading("Carousel");
        eprintln!("{}", Layout::stderr().heading("Running"));
        eprintln!(
            "{}",
            super::view::wrap(
                &format!(
                    "Carousel  {mode} {sep} Cases {} {sep} Rotations {runs} {sep} Attempts {}",
                    plan.tests.len(),
                    plan.planned
                ),
                console::Term::stderr().size().1 as usize
            )
        );
        if let Some(initial) = Layout::stderr().progress(0, 0, plan.planned) {
            eprintln!("{initial}")
        }
    }
    let mut progress = progress.then(|| Progress::new(&plan.tests, runs));
    let mut dispatch = Dispatch {
        plan: &plan,
        current: &|| current(file, mode, &plan),
        progress: &mut |id, completed, status| {
            if let Some(p) = &mut progress {
                p.record(id, completed, status)
            }
        },
        stopped: None,
        started: 0,
    };
    let code = super::eval::evaluate(args, config, &internal, Some(&mut dispatch), None);
    if code > 1 {
        return Err("Evaluation failed. Check the reviewed inputs and target trust.".into());
    }
    fs::create_dir_all(&dir).map_err(io)?;
    let ignore = Path::new(ROOT).join(".gitignore");
    checked(&ignore)?;
    if !ignore.exists() {
        use std::io::Write;
        fs::File::create_new(ignore)
            .and_then(|mut f| f.write_all(b"*\n"))
            .map_err(io)?;
    }
    let run = if dispatch.started > 0 {
        Some(
            reporters::inspect_run(reporters::history_path(), &rec.id, false)
                .map_err(|_| "Could not read saved evaluation")?
                .filter(|run| run.id.0 == rec.id)
                .ok_or("Missing or mismatched evaluation")?,
        )
    } else {
        None
    };
    if let Some(reason) = dispatch.stopped {
        let reliability = run.as_ref().and_then(|r| r.summary.reliability.as_ref());
        if let Some(run) = &run {
            reports(run, a.html.as_deref(), None, None)?;
            let path = dir.join("partial.json");
            checked(&path)?;
            serde_json::to_writer(fs::File::create_new(path).map_err(io)?,&json!({"reliability":reliability,"run_id":rec.id,"tests":plan.tests,"repeat":runs,"planned":plan.planned,"started":dispatch.started,"reason":reason})).map_err(|e|e.to_string())?;
        }
        return Ok(
            json!({"reliability":reliability,"status":reason,"run_id":rec.id,"planned":plan.planned,"started":dispatch.started,"next":"Review the incomplete run before retrying."}),
        );
    }
    let run = run.ok_or("Missing evaluation")?;
    let exit = run
        .summary
        .reliability
        .as_ref()
        .ok_or("Missing result plan")?
        .counts
        .exit(false);
    let archive = dir.join("run.tar.gz");
    export::completed(&run, &archive)?;
    let integrity = verify::check_archive(&archive)?;
    reports(
        &run,
        a.html.as_deref(),
        a.evidence.as_deref(),
        Some(&archive),
    )?;
    rec.archive = digest(fs::read(&archive).map_err(io)?);
    reporters::bind_archive(&rec.id, &rec.archive).map_err(|e| e.to_string())?;
    if let Some((before, eligible)) = unchanged {
        let delta = compare::build_compare_result(&before, &run, threshold, 0.05)?;
        changes["unchanged_case_results"] = json!(delta
            .cases
            .iter()
            .filter(|c| eligible.contains(&c.case_id))
            .collect::<Vec<_>>());
    }
    let mut comparison = Value::Null;
    let mut comparison_skipped = None;
    let mut regression = false;
    if let Some((before, old)) = base {
        let prompt_changed = before
            .subject
            .as_ref()
            .and_then(|s| s.system_prompt.as_ref())
            .zip(run.subject.as_ref().and_then(|s| s.system_prompt.as_ref()))
            .map(|(a, b)| a.sha256 != b.sha256);
        let model_changed = before
            .summary
            .generator_model
            .as_ref()
            .zip(run.summary.generator_model.as_ref())
            .map(|(a, b)| a != b);
        let delta = compare::build_compare_result(&before, &run, threshold, 0.05)?;
        if let Err(reason) = delta.require_comparable_cases() {
            if explicit || a.require_baseline {
                return Err(reason);
            }
            comparison_skipped = Some(before.id.0.clone());
        } else {
            regression = delta.regression;
            let out = dir.join("comparison.tar.gz");
            super::carousel::export(
                &[old, archive.clone()],
                None,
                None,
                None,
                Some(&out),
                &Default::default(),
            )?;
            let report = verify::check_archive(&out)?;
            let baseline = counts(&before);
            comparison = json!({"regressions":delta.cases.iter().filter(|c|c.regression).count(),"archive":out,"prompt_changed":prompt_changed,"model_changed":model_changed,"verification":report,"delta":delta,"diagnostics":super::view::totals(&baseline),"baseline_cases":baseline});
        }
    }
    let passed = exit == 0
        && code == 0
        && run.cases.len() == plan.total
        && run
            .cases
            .iter()
            .filter(|c| plan.tests.contains(&c.case_id.0))
            .all(|c| {
                c.status == CaseStatus::Passed
                    && c.metrics.rotations_v1.as_ref().is_some_and(|r| {
                        r.attempts.len() == runs as usize
                            && r.attempts.iter().all(|a| a.status == CaseStatus::Passed)
                    })
            });
    if !current(file, mode, &plan) {
        return Err("The suite changed during execution. Run agc carousel again.".into());
    }
    fs::write(
        dir.join("index.json"),
        serde_json::to_vec(&rec).map_err(|e| e.to_string())?,
    )
    .map_err(io)?;
    let established = plan.total == plan.tests.len()
        && passed
        && comparison_skipped.is_none()
        && comparison.is_null()
        && changes.is_null();
    if established {
        use std::io::Write;
        fs::File::create_new(marker)
            .and_then(|mut f| f.write_all(rec.id.as_bytes()))
            .map_err(io)?;
    }
    let findings = super::findings::summarize(&run, mode, &contracts);
    let annotation = dir.join("requirements.json");
    checked(&annotation)?;
    serde_json::to_writer(
        fs::File::create_new(annotation).map_err(io)?,
        &json!({"run_id":rec.id,"findings":findings}),
    )
    .map_err(|e| e.to_string())?;
    let cases = counts(&run);
    Ok(json!({
        "project":plan.source.project,"target":plan.source.target,
        "suite":plan.source.suite,"suite_version":rec.suite,
        "next":super::browse::next(&rec.id,run.summary.reliability.as_ref(),None),
        "exit":if exit!=0{exit}else{i32::from(!passed||regression)},
        "planned":plan.planned,"started":dispatch.started,"findings":findings,
        "ok":passed&&!regression,"run_id":rec.id,"mode":mode,"rotations":runs,
        "model":run.summary.generator_model,"diagnostics":super::view::totals(&cases),
        "cases":cases,"summary":run.summary,"regression":regression,
        "comparison_skipped":comparison_skipped,"baseline_created":established,"suite_changes":changes,"archive":archive,
        "verification":integrity,"comparison":comparison
    }))
}
pub fn run(a: Args, globals: &super::GlobalOptions, config: &ResolvedConfig) -> i32 {
    let json_mode = globals.json;
    if a.direct {
        let request = FixtureRequest {
            preview: a.selection.preview,
            ci: a.selection.ci,
            verbose: globals.verbose > 0,
            approval: a.approve_plan,
            html: a.html,
            evidence: a.evidence,
        };
        return super::eval::evaluate(a.engine, config, globals, None, Some(request));
    }
    match execute(a, json_mode, globals.quiet, globals.verbose > 0, config) {
        Err(e) if !json_mode && e.starts_with("No tests match") => {
            let ui = Layout::stderr();
            let (title, hint) = e
                .split_once('\n')
                .unwrap_or((&e, "Review the suite selection."));
            eprintln!("{}\n  {}", ui.status(Mark::Fail, title), ui.metadata(hint));
            4
        }
        Err(e) => framework::finish(Err(e), json_mode),
        Ok(v) if v["status"].is_string() => {
            if json_mode {
                println!("{v}")
            }
            if v["status"] == "preview" {
                return 0;
            }
            if !json_mode {
                let l = Layout::stdout();
                if v["reliability"].is_object() {
                    println!("{}", super::results::render(&v["reliability"], l));
                }
                println!(
                    "{}\n{}\n{}\n{}",
                    l.status(
                        Mark::Warn,
                        if v["status"] == "review_required" {
                            "Review required"
                        } else {
                            "Run incomplete"
                        }
                    ),
                    l.field("Planned executions", &v["planned"].to_string(), None),
                    l.field("Started", &v["started"].to_string(), None),
                    l.command(v["next"].as_str().unwrap_or("agc review"))
                )
            }
            match v["status"].as_str() {
                Some("review_required") => 6,
                Some("fail_fast") if v["reliability"]["error"].as_u64().unwrap_or(0) > 0 => 4,
                Some("fail_fast") if v["reliability"]["failed"] == 0 => 6,
                Some("fail_fast") => 1,
                _ => 4,
            }
        }
        Ok(v) => {
            if json_mode {
                println!("{v}")
            } else {
                use super::view::{pair, wrap};
                if !globals.quiet {
                    super::findings::show(&v["findings"], globals.verbose > 0)
                }
                let ui = Layout::stdout();
                for (label, key) in [
                    ("Project", "project"),
                    ("Target", "target"),
                    ("Suite", "suite"),
                ] {
                    println!(
                        "{}",
                        ui.identifier_field(label, v[key].as_str().unwrap_or("Unavailable"))
                    )
                }
                if let Some(version) = v["suite_version"].as_str() {
                    println!(
                        "{}",
                        ui.identifier_field(
                            "Suite revision",
                            &version.chars().take(16).collect::<String>()
                        )
                    );
                }
                if let Some(count) = v["comparison"]["regressions"].as_u64() {
                    println!("{}", ui.field("Regressions", &count.to_string(), None))
                }
                println!(
                    "{}",
                    super::results::render(&v["summary"]["reliability"], ui)
                );
                let width = ui.width;
                let sep = ui.separator();
                let held = v["diagnostics"]["held_attempts"].as_u64().unwrap_or(0);
                let awaiting_review = held > 0 && v["diagnostics"]["failed_attempts"] == 0;
                let (mark, message) = if v["regression"] == true {
                    (Mark::Fail, "Regression detected")
                } else if awaiting_review {
                    (Mark::Review, "Human review required")
                } else if v["ok"] == false {
                    (Mark::Fail, "Evaluation failed")
                } else {
                    (Mark::Pass, "Evaluation passed")
                };
                println!("{}", ui.status(mark, message));
                println!(
                    "{}",
                    wrap(
                        &format!(
                            "Run {} {sep} {} {sep} {}",
                            v["run_id"].as_str().unwrap_or_default(),
                            v["mode"].as_str().unwrap_or_default(),
                            ui.identifier(if v["mode"] == "replay" {
                                "recorded answers"
                            } else {
                                v["model"].as_str().unwrap_or_default()
                            })
                        ),
                        width
                    )
                );
                if v["mode"] == "replay" {
                    println!(
                        "{}",
                        wrap(
                            "Recorded responses only. No live model was evaluated.",
                            width
                        )
                    )
                }
                super::view::summary(&v["diagnostics"], &v["comparison"]["diagnostics"]);
                if held > 0 {
                    println!("{}",wrap("Some criteria remain undecided. Compare the replies with the reviewed rubric before relying on this run.",width));
                }
                let summary = &v["summary"];
                use super::view::tally;
                let counts = format!(
                    "{} {} {sep} {} {sep} {} {sep} {}",
                    summary["total"],
                    if summary["total"] == 1 {
                        "case"
                    } else {
                        "cases"
                    },
                    tally(&summary["passed"], "passed"),
                    tally(&summary["failed"], "failed"),
                    tally(summary["flaky"].as_u64().unwrap_or(0), "inconsistent")
                );
                if console::measure_text_width(&counts) > width {
                    println!("{}", counts.replace(&format!(" {sep} "), "\n"));
                } else {
                    println!("{counts}")
                }
                if let Ok(outcomes) = serde_json::from_value::<crate::core::OutcomeSummary>(
                    summary["outcomes"].clone(),
                ) {
                    println!(
                        "{}",
                        outcomes.display(summary["total"].as_u64().unwrap_or_default() as u32)
                    );
                }
                let cases = v["cases"].as_object().unwrap();
                if v["rotations"].as_u64().is_some_and(|n| n > 1) {
                    let consistent = |status: &str| {
                        cases
                            .values()
                            .filter(|c| c["status"] == status && c["attempts"] == v["rotations"])
                            .count()
                    };
                    println!(
                        "{}",
                        wrap(
                            &format!(
                                "Consistently passed {} {sep} Consistently failed {}",
                                consistent("passed"),
                                consistent("failed")
                            ),
                            width
                        )
                    );
                }
                let mut example = false;
                for (id, c) in cases {
                    if globals.quiet && c["status"] == "passed" {
                        continue;
                    }
                    let old = &v["comparison"]["baseline_cases"][id];
                    let status = c["status"].as_str().unwrap_or("unknown");
                    let mark = match status {
                        "passed" => Mark::Pass,
                        "failed" | "flaky" | "error" | "timed_out" => Mark::Fail,
                        "skipped" => Mark::Warn,
                        _ => Mark::Review,
                    };
                    let rate = |row: &Value| {
                        Some(ui.rate(row["passed"].as_u64()?, row["attempts"].as_u64()?))
                    };
                    let current = rate(c).unwrap_or_else(|| "Unavailable".into());
                    println!(
                        "{}",
                        ui.status(mark, &format!("{id}  {}", status.replace('_', " ")))
                    );
                    println!(
                        "{}",
                        ui.field("Attempts passed", &current, rate(old).as_deref())
                    );
                    if globals.verbose > 0 {
                        super::view::case(
                            &c["observations"],
                            c["representative"].as_str(),
                            globals.verbose > 0,
                        )
                    } else if !globals.quiet && !example && c["status"] == "failed" {
                        // With no passing rotation the runner retains the first trace.
                        let d = &c["observations"][0]["diagnostics"];
                        if let (Some(expected), Some(actual)) =
                            (d["expected_output"].as_str(), c["representative"].as_str())
                        {
                            if d["output_passed"] == false && expected != actual {
                                println!("    Expected  {expected:?}");
                                println!("    Received  {actual:?}");
                                example = true;
                            }
                        }
                    }
                }
                if !v["suite_changes"].is_null() {
                    println!("Suite changed. No overall comparison.");
                    for kind in ["added", "removed", "modified"] {
                        for id in v["suite_changes"][kind].as_array().into_iter().flatten() {
                            println!(
                                "  {kind}  {}",
                                super::view::safe(id.as_str().unwrap_or_default())
                            );
                        }
                    }
                    println!("To replace the baseline after review, run agc compare tag {} --name stable",v["run_id"].as_str().unwrap_or_default())
                }
                if v["baseline_created"] == true {
                    println!("Baseline saved.")
                }
                if v["comparison"].is_null() {
                    if let Some(id) = v["comparison_skipped"].as_str() {
                        println!("{}", ui.status(Mark::Warn, &format!("Skipped comparison with {}. No comparable cases under these settings. The baseline is unchanged.", super::view::safe(id))));
                    } else if v["baseline_created"] != true && v["suite_changes"].is_null() {
                        println!("{}", ui.status(Mark::Warn, "No baseline saved."));
                        if awaiting_review {
                            println!("{}",wrap("A run awaiting human review cannot become an automatic baseline.",width));
                        } else {
                            let rerun = if v["mode"] == "replay" {
                                "agc carousel --offline --suite fixtures"
                            } else {
                                "agc carousel"
                            };
                            for line in [
                            "This mode has no passing reference yet. Some required checks failed or were incomplete.",
                            "Inspect the report and correct the implementation or expectation.",
                            "The first fully passing run becomes the baseline.",
                        ] {
                            println!("{}",wrap(line,width));
                        }
                            println!("{}", pair("Then rerun", &ui.command(rerun), width));
                        }
                    }
                } else {
                    println!(
                        "{}",
                        wrap(
                            "Reviewed tests unchanged. Baseline integrity verified.",
                            width
                        )
                    );
                    if v["mode"] == "replay" {
                        println!(
                            "{}",
                            wrap(
                                "Comparing recorded answers. Prompt changes cannot affect replay.",
                                width
                            )
                        );
                    }
                    for (key, name) in [("prompt_changed", "Prompt"), ("model_changed", "Model")] {
                        if let Some(changed) = v["comparison"][key].as_bool() {
                            println!("{name} {}", if changed { "changed" } else { "unchanged" })
                        }
                    }
                    for warning in v["comparison"]["delta"]["comparability_warnings"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        if let Some(message) = warning.as_str() {
                            println!(
                                "{}",
                                wrap(
                                    &format!("Comparison warning  {}", super::view::safe(message)),
                                    width
                                )
                            );
                        }
                    }
                    println!(
                        "{}",
                        pair(
                            "Verified comparison",
                            v["comparison"]["archive"].as_str().unwrap_or_default(),
                            width
                        )
                    );
                }
                println!(
                    "{}",
                    pair(
                        "Evidence integrity verified (unsigned)",
                        v["archive"].as_str().unwrap_or_default(),
                        width
                    )
                );
                println!(
                    "{}",
                    pair(
                        "Next",
                        &super::browse::command_line(
                            ui,
                            v["next"].as_str().unwrap_or("agc history")
                        ),
                        width
                    )
                );
            }
            v["exit"].as_i64().unwrap_or(4) as i32
        }
    }
}

#[test]
fn progress_counts_only_completed_attempts() {
    let mut p = Progress {
        failed: 0,
        cases: BTreeMap::from([("a".into(), 0), ("b".into(), 0)]),
        runs: 2,
        done: 0,
        passed: 0,
    };
    let mut send = |case: &str, completed, status| {
        p.update(
            Event {
                case: case.into(),
                completed,
                status,
            },
            Layout::plain(55),
        )
        .unwrap_or_default()
    };
    assert!(send("a", 0, None).contains("Completed 0/4 [0%]\nPassed 0/4 [0%]"));
    assert!(send("b", 1, Some(CaseStatus::Failed)).contains("1/4"));
    assert!(send("b", 1, Some(CaseStatus::Failed)).is_empty());
    assert!(send("unknown", 1, Some(CaseStatus::Passed)).is_empty());
    assert!(send("a", 1, Some(CaseStatus::Skipped)).contains("1/4"));
    assert!(
        send("b", 2, Some(CaseStatus::Passed)).contains("Completed 2/4 [50%]\nPassed 1/4 [25%]")
    );
}

/// Read only the explicitly reviewed stable pins in this project. A missing
/// archive or pending publication must never fall back to another baseline.
pub(super) fn stable_runs() -> Result<Vec<(Option<&'static str>, Run)>, String> {
    check_stable_tag()?;
    let mut runs = vec![];
    for mode in MODES {
        let path = Path::new(ROOT).join(format!("{mode}-stable"));
        checked(&path)?;
        if path.try_exists().map_err(io)? {
            let record = load_record(&fs::read_to_string(path).map_err(io)?)?;
            if record.mode != mode {
                return Err("Restore the stable baseline for this mode.".into());
            }
            runs.push((Some(mode), read_archive(&record)?.0));
        }
    }
    Ok(runs)
}

/// A shared SQLite database can contain runs from another project. Only
/// accept a candidate backed by this project's verified archive and mode.
pub(super) fn project_candidate(id: &str, mode: &str) -> Result<Option<Run>, String> {
    if !has_archive(id)? {
        return Ok(None);
    }
    let record = load_record(id)?;
    if record.mode != mode {
        return Ok(None);
    }
    Ok(Some(read_archive(&record)?.0))
}
