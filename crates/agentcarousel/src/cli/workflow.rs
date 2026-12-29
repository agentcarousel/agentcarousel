//! A carousel is a repeated evaluation followed by comparison and evidence checks.
use super::{compare, export, framework, profile, project, verify};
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
    process::Command,
};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Keep additional individual replies in local history. Review before exporting.
    #[arg(long)]
    capture_responses: bool,
    /// Attempts per case (default 5).
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    runs: Option<u32>,
    /// Live model for an instruction project.
    #[arg(long, conflicts_with = "replay")]
    model: Option<String>,
    /// Ollama server for a live skill.
    #[arg(long, conflicts_with = "replay")]
    endpoint: Option<String>,
    /// Score saved responses without generating new ones.
    #[arg(long)]
    replay: bool,
    /// Compare against a specific carousel ID or history tag.
    #[arg(long)]
    baseline: Option<String>,
    /// Fail if no compatible baseline is available.
    #[arg(long)]
    require_baseline: bool,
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
fn has_archive(id: &str) -> Result<bool, String> {
    if !valid_carousel_id(id) {
        return Ok(false);
    }
    let index = directory(id)?.join("index.json");
    checked(&index)?;
    index.try_exists().map_err(io)
}

fn read_archive(previous: &Record) -> Result<(Run, PathBuf), String> {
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

pub(super) fn restored_run(id: &str) -> Result<Option<Run>, String> {
    if !has_archive(id)? {
        return Ok(None);
    }
    Ok(Some(read_archive(&load_record(id)?)?.0))
}

const MODES: [&str; 3] = ["live", "agent", "replay"];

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
fn suite(mode: &str) -> Result<(Record, BTreeMap<String, Value>), String> {
    let mut contracts = BTreeMap::new();
    let mut hash = Sha256::new();
    let mut cases = BTreeMap::new();
    for root in [".agc/fixtures", ".agc/mocks"] {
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
            if root.ends_with("fixtures")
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
#[derive(serde::Deserialize)]
struct Event {
    case: String,
    completed: usize,
    status: Option<CaseStatus>,
}

struct Progress {
    // The runner executes rotations serially within each case, but cases can interleave.
    cases: BTreeMap<String, (usize, usize)>,
    runs: usize,
    done: usize,
}

impl Progress {
    fn new(record: &Record, runs: u32) -> Self {
        Self {
            cases: record.cases.keys().map(|id| (id.clone(), (0, 0))).collect(),
            runs: runs as usize,
            done: 0,
        }
    }

    fn update(&mut self, event: Event, width: usize) -> Option<String> {
        let total = self.cases.len() * self.runs;
        let (seen, passed) = self.cases.get_mut(&event.case)?;
        match event.status {
            None if event.completed == 0 && *seen == 0 => {}
            Some(status) if event.completed == *seen + 1 && event.completed <= self.runs => {
                *seen += 1;
                *passed += usize::from(status == CaseStatus::Passed);
                self.done += usize::from(status != CaseStatus::Skipped);
            }
            _ => return None,
        }
        let state = if *seen == self.runs {
            format!("{passed}/{} passed", self.runs)
        } else {
            "Running".into()
        };
        let bar = if width >= 72 {
            let filled = self.done * 12 / total;
            format!("[{}{}] ", "=".repeat(filled), " ".repeat(12 - filled))
        } else {
            String::new()
        };
        let prefix = format!("{bar}{}/{total} attempts  {state}  ", self.done);
        let name = super::view::safe(&event.case);
        Some(format!(
            "{prefix}{}",
            console::truncate_str(&name, width.saturating_sub(prefix.len() + 1), "…")
        ))
    }
}

fn child(args: &[String], progress: Option<Progress>) -> Result<i32, String> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let mut cmd = Command::new(std::env::current_exe().map_err(io)?);
    cmd.arg("--json").stdin(Stdio::inherit()).args(args);
    let output = if let Some(mut progress) = progress {
        let mut child = cmd
            .arg("--progress-events")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(io)?;
        let stderr = child.stderr.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut log = String::new();
            let mut displayed = false;
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(event) = line
                    .strip_prefix("AGC_EVENT ")
                    .and_then(|s| serde_json::from_str::<Event>(s).ok())
                {
                    let width = console::Term::stderr().size().1 as usize;
                    let finished = event.completed == progress.runs;
                    if let Some(line) = progress.update(event, width) {
                        let padding = width.saturating_sub(console::measure_text_width(&line) + 1);
                        eprint!("\r{line}{}", " ".repeat(padding));
                        displayed = !finished;
                        if finished {
                            eprintln!();
                        }
                    }
                } else {
                    log.push_str(&line);
                    log.push('\n')
                }
            }
            if displayed {
                eprintln!();
            }
            log
        });
        let mut output = child.wait_with_output().map_err(io)?;
        output.stderr = reader
            .join()
            .map_err(|_| "progress stream failed")?
            .into_bytes();
        output
    } else {
        cmd.output().map_err(io)?
    };
    let code = output.status.code().unwrap_or(4);
    if code != 0 && !(args[0] == "eval" && code == 1) {
        return Err(format!(
            "{} failed. {} {}",
            args[0],
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        ));
    }
    Ok(code)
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
fn execute(a: Args, json_mode: bool, quiet: bool, threshold: f64) -> Result<Value, String> {
    let agent = match project::load()? {
        project::Project::Skill(_) => false,
        project::Project::Framework => true,
        _ => return Err("Use agc eval --agent-cmd for a custom stdio project".into()),
    };
    if agent && (a.replay || a.model.is_some() || a.endpoint.is_some()) {
        return Err(
            "Configure the model in your agent. Run agc carousel without skill options.".into(),
        );
    }
    let mode = if agent {
        "agent"
    } else if a.replay {
        "replay"
    } else {
        "live"
    };
    let (mut rec, contracts) = suite(mode)?;
    let resolved = profile::resolve("generator", a.model, a.endpoint)?;
    let runs = a.runs.unwrap_or(resolved.runs);
    let mut args = vec![
        "eval".to_string(),
        "--runs".into(),
        runs.to_string(),
        "--run-id".into(),
        rec.id.clone(),
    ];
    if agent {
        args.extend(["--target".into(), "local".into()]);
    } else if !a.replay {
        let model = resolved
            .model
            .as_ref()
            .ok_or("Choose a model with agc config or supply --model")?;
        if model.starts_with("ollama/") {
            let url = resolved.endpoint.ok_or("Missing Ollama URL")?;
            if profile::remote(&url) && url.starts_with("http:") {
                eprintln!("Warning: live inputs sent over unencrypted HTTP to {url}")
            }
            args.extend(["--generator-endpoint".into(), url]);
        } else if resolved.endpoint.is_some() {
            return Err("An endpoint override requires Ollama".into());
        }
        args.extend([
            "--execution-mode".into(),
            "live".into(),
            "--model".into(),
            model.clone(),
        ]);
    }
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
    child(&["validate".into()], None)?;
    if agent {
        framework::trust::ensure_approved(!json_mode && std::io::stdin().is_terminal())?;
    }
    if !json_mode && !quiet {
        super::view::heading("Carousel");
        eprintln!(
            "{}",
            super::view::wrap(
                &format!(
                    "Carousel  {mode} · Cases {} · Rotations {runs} · Attempts {}",
                    rec.cases.len(),
                    rec.cases.len() * runs as usize
                ),
                console::Term::stderr().size().1 as usize
            )
        );
    }
    if a.capture_responses {
        // The evaluation subprocess buffers stderr, so disclose before spawning it.
        super::eval::warn_capture();
        args.push("--capture-responses".into());
    }
    let progress = !json_mode
        && !quiet
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal()
        && std::env::var_os("CI").is_none();
    if progress {
        if let Some(model) = resolved.model.filter(|_| mode == "live") {
            eprintln!("Model  {}", super::view::safe(&model));
        }
        eprintln!("Cases pending  {}", rec.cases.len());
    }
    let code = child(&args, progress.then(|| Progress::new(&rec, runs)))?;
    let run = reporters::fetch_run(&rec.id)
        .map_err(|e| format!("Could not read evaluation {}: {e}", rec.id))?;
    fs::create_dir_all(&dir).map_err(io)?;
    let ignore = Path::new(ROOT).join(".gitignore");
    checked(&ignore)?;
    if !ignore.exists() {
        use std::io::Write;
        fs::File::create_new(ignore)
            .and_then(|mut f| f.write_all(b"*\n"))
            .map_err(io)?;
    }
    let archive = dir.join("run.tar.gz");
    export::export_run_artifact_with(&rec.id, Some(&archive), &Default::default())?;
    let integrity = verify::check_archive(&archive)?;
    rec.archive = digest(fs::read(&archive).map_err(io)?);
    if let Some((before, eligible)) = unchanged {
        let delta = compare::build_compare_result(&before, &run, threshold, 0.05)?;
        changes["unchanged_case_results"] = json!(delta
            .cases
            .iter()
            .filter(|c| eligible.contains(&c.case_id))
            .collect::<Vec<_>>());
    }
    let mut comparison = Value::Null;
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
        delta.require_comparable_cases()?;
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
        comparison = json!({"archive":out,"prompt_changed":prompt_changed,"model_changed":model_changed,"verification":report,"delta":delta,"diagnostics":super::view::totals(&baseline),"baseline_cases":baseline});
    }
    let passed = code == 0
        && run.cases.len() == rec.cases.len()
        && run.cases.iter().all(|c| {
            c.status == CaseStatus::Passed
                && c.metrics.rotations_v1.as_ref().is_some_and(|r| {
                    r.attempts.len() == runs as usize
                        && r.attempts.iter().all(|a| a.status == CaseStatus::Passed)
                })
        });
    if suite(mode)?.0.suite != rec.suite {
        return Err("The suite changed during execution. Run agc carousel again.".into());
    }
    fs::write(
        dir.join("index.json"),
        serde_json::to_vec(&rec).map_err(|e| e.to_string())?,
    )
    .map_err(io)?;
    let established = passed && comparison.is_null() && changes.is_null();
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
    Ok(
        json!({"findings":findings,"ok":passed&&!regression,"run_id":rec.id,"mode":mode,"rotations":runs,"model":run.summary.generator_model,"diagnostics":super::view::totals(&cases),"cases":cases,"summary":run.summary,"regression":regression,"baseline_created":established,"suite_changes":changes,"archive":archive,"verification":integrity,"comparison":comparison}),
    )
}
pub fn run(a: Args, globals: &super::GlobalOptions, threshold: f64) -> i32 {
    let json_mode = globals.json;
    match execute(a, json_mode, globals.quiet, threshold) {
        Err(e) => framework::finish(Err(e), json_mode),
        Ok(v) => {
            if json_mode {
                println!("{v}")
            } else {
                use super::view::{pair, wrap};
                if !globals.quiet {
                    super::findings::show(&v["findings"], globals.verbose > 0)
                }
                let width = console::Term::stdout().size().1 as usize;
                let held = v["diagnostics"]["held_attempts"].as_u64().unwrap_or(0);
                let awaiting_review = held > 0 && v["diagnostics"]["failed_attempts"] == 0;
                if v["regression"] == true {
                    println!("{}", console::style("Regression detected").bold().red())
                } else if awaiting_review {
                    println!(
                        "{}",
                        console::style("Human review required").yellow().bold()
                    );
                } else if v["ok"] == false {
                    println!("{}", console::style("Evaluation failed").red().bold())
                } else {
                    println!("{}", console::style("Evaluation passed").green().bold())
                }
                println!(
                    "{}",
                    wrap(
                        &format!(
                            "Run {} · {} · {}",
                            v["run_id"].as_str().unwrap_or_default(),
                            v["mode"].as_str().unwrap_or_default(),
                            console::style(if v["mode"] == "replay" {
                                "recorded answers".into()
                            } else {
                                super::view::safe(v["model"].as_str().unwrap_or_default())
                            })
                            .magenta()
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
                    "{} {} · {} · {} · {}",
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
                    println!("{}", counts.replace(" · ", "\n"));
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
                                "Consistently passed {} · Consistently failed {}",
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
                    let id = super::view::safe(id);
                    let previous = if old.is_null() {
                        String::new()
                    } else {
                        format!(" (previously {}/{})", old["passed"], old["attempts"])
                    };
                    let status = format!(
                        "{}  {}/{} passed{previous}",
                        c["status"].as_str().unwrap_or_default(),
                        c["passed"],
                        c["attempts"]
                    );
                    let line = format!("  {id}  {status}");
                    if console::measure_text_width(&line) > width {
                        println!("  {id}\n{}", wrap(&format!("    {status}"), width))
                    } else {
                        println!("{line}")
                    }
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
                    if v["baseline_created"] != true && v["suite_changes"].is_null() {
                        println!("{}", console::style("No baseline saved.").yellow().bold());
                        if awaiting_review {
                            println!("{}",wrap("A run awaiting human review cannot become an automatic baseline.",width));
                        } else {
                            let rerun = if v["mode"] == "replay" {
                                "agc carousel --replay"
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
                            println!(
                                "{}",
                                pair(
                                    "Then rerun",
                                    &console::style(rerun).cyan().to_string(),
                                    width
                                )
                            );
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
                        &console::style(format!(
                            "agc report show {}",
                            v["run_id"].as_str().unwrap_or_default()
                        ))
                        .cyan()
                        .to_string(),
                        width
                    )
                );
            }
            if v["ok"] == true {
                0
            } else {
                1
            }
        }
    }
}

#[test]
fn progress_counts_only_completed_attempts() {
    let mut p = Progress {
        cases: BTreeMap::from([("a".into(), (0, 0)), ("b".into(), (0, 0))]),
        runs: 2,
        done: 0,
    };
    let mut send = |case: &str, completed, status| {
        p.update(
            Event {
                case: case.into(),
                completed,
                status,
            },
            55,
        )
        .unwrap_or_default()
    };
    assert!(send("a", 0, None).contains("0/4 attempts  Running"));
    assert!(send("b", 1, Some(CaseStatus::Failed)).contains("1/4"));
    assert!(send("b", 1, Some(CaseStatus::Failed)).is_empty());
    assert!(send("unknown", 1, Some(CaseStatus::Passed)).is_empty());
    assert!(send("a", 1, Some(CaseStatus::Skipped)).contains("1/4"));
    assert!(send("b", 2, Some(CaseStatus::Passed)).contains("2/4 attempts  1/2 passed"));
}
