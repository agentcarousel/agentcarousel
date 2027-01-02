//! Local replay only. See docs/reference.md#offline-inputs for the review boundary and examples.
use super::{
    assertions::{Capability, Evidence, Outcome},
    *,
};
use crate::core::reliability::{self, Grid, Reason};
use crate::core::{ExecutionTrace, StepKind, TraceSource};
use std::fs;

const EXAMPLE: &str = include_str!("../../../examples/offline/offline.json");
const PIN: &str = include_str!("../../../examples/offline/offline.sha256");

/// Closed replay options. No target configuration or executable options.
/// Omitted repeat uses all distinct observations in each equal-sized group.
struct Options {
    example: bool,
    preview: bool,
    repeat: Option<usize>,
    filter: Option<String>,
    tag: Option<String>,
}

/// One reviewed target revision and mode. The suite digest covers all inputs,
/// defaults and expectations. No paths, executable setup or historical score.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    version: u8,
    project: String,
    target: String,
    mode: String,
    source: SourceKind,
    suite: Value,
    suite_sha256: String,
    records: Vec<Record>,
}

/// Only recorded executions may supply observed calls. Mock and synthetic
/// text are deterministic scoring inputs with no action evidence.
#[derive(Deserialize, Serialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum SourceKind {
    Recorded,
    Synthetic,
    Mock,
}

/// Exact ordered input and one unique original ID per one-based repetition.
/// Omitted trace means unknown calls. A recorded trace must end in the
/// recorder's final response marker and match the supplied response.
/// complete_tools defaults to false and must be true exactly with a trace.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    original: String,
    test: String,
    repetition: usize,
    messages: Vec<Value>,
    response: String,
    trace: Option<ExecutionTrace>,
    #[serde(default)]
    complete_tools: bool,
}

/// Safe local rejection with exit status, stable reason and recovery text.
/// Never include raw records, arguments, paths or deserializer errors.
struct Problem(i32, &'static str, String);
type Check<T> = Result<T, Problem>;
fn invalid() -> Problem {
    Problem(
        2,
        "invalid-run",
        "Check offline.json, test IDs, input messages and record order.".into(),
    )
}
fn missing() -> Problem {
    Problem(
        5,
        "missing-source",
        "Supply offline.json, offline.sha256 and a response for each selected test.".into(),
    )
}
fn integrity() -> Problem {
    Problem(
        4,
        "integrity-error",
        "Restore the reviewed suite, responses and original trace.".into(),
    )
}

/// Score only the local bundle. The command has already rejected live settings.
pub(in crate::cli) fn dispatch(
    example: bool,
    selection: &crate::cli::planning::Options,
    json: bool,
) -> i32 {
    let options = Options {
        example,
        preview: selection.preview,
        repeat: selection.repeat.map(|n| n as usize),
        filter: selection.filter.clone(),
        tag: selection.tag.clone(),
    };
    match replay(options) {
        Ok(report) if selection.preview => {
            let n = report.total / report.repeat;
            if json {
                println!(
                    "{}",
                    json!({"status":"preview","replay":true,"started":0,"selected":n,"repeat":report.repeat,"planned":report.total,"suite_sha256":report.suite_sha256})
                )
            } else {
                let ui = Layout::stdout();
                println!(
                    "{}\n{}\n{}\n{}",
                    ui.heading("Offline preview"),
                    ui.field("Selected tests", &n.to_string(), None),
                    ui.field("Repetitions", &report.repeat.to_string(), None),
                    ui.field(
                        "Planned",
                        &format!("{} saved responses", report.total),
                        None
                    )
                );
            }
            0
        }
        Ok(report) => {
            if json {
                println!("{}", json!(report))
            } else {
                report.show()
            }
            report.exit
        }
        Err(Problem(exit, code, message)) => {
            let next = if code == "missing-source" || example {
                "agc run --offline --example"
            } else if code == "insufficient-records" && selection.repeat.is_none() {
                "agc run --offline --repeat 1"
            } else {
                "agc run --offline"
            };
            if json {
                println!(
                    "{}",
                    json!({"exit":exit,"error":{"code":code,"message":message,"next":next}})
                )
            } else {
                let ui = Layout::stderr();
                let message = if ui.ascii {
                    message.replace(['“', '”'], "\"")
                } else {
                    message
                };
                eprintln!(
                    "{}\n\n  {}",
                    ui.status(Mark::Fail, &message),
                    ui.command(next)
                );
            }
            exit
        }
    }
}

fn local(path: &str) -> Check<String> {
    let meta = fs::symlink_metadata(path).map_err(|_| missing())?;
    if !meta.is_file() || meta.len() > LIMIT as u64 {
        return Err(invalid());
    }
    let mut text = String::new();
    fs::File::open(path)
        .map_err(|_| missing())?
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| invalid())?;
    if text.len() > LIMIT {
        return Err(invalid());
    }
    Ok(text)
}

fn digest(bytes: &[u8]) -> String {
    crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
}
fn load(example: bool) -> Check<Bundle> {
    let (data, pin) = if example {
        (EXAMPLE.into(), PIN.into())
    } else {
        (local("offline.json")?, local("offline.sha256")?)
    };
    if digest(data.as_bytes()) != pin.trim() {
        return Err(integrity());
    }
    let (value, _) = decode::decode(&data, true).map_err(|_| invalid())?;
    let records = value["records"].as_array().ok_or_else(invalid)?;
    if !value["suite"].is_object() || records.iter().any(|r| !r.is_object()) {
        return Err(invalid());
    }
    if records.iter().any(|r| r.get("response").is_none()) {
        return Err(missing());
    }
    let bundle = Bundle::deserialize(&value).map_err(|_| invalid())?;
    if bundle.version != 1
        || bundle.project.trim().is_empty()
        || bundle.project.len() > 128
        || !id(&bundle.target)
        || !id(&bundle.mode)
    {
        return Err(invalid());
    }
    if digest(bundle.suite.to_string().as_bytes()) != bundle.suite_sha256 {
        return Err(integrity());
    }
    for (row, raw) in bundle.records.iter().zip(records) {
        if let Some(trace) = &row.trace {
            if !row.complete_tools
                || bundle.source != SourceKind::Recorded
                || json!(trace) != raw["trace"]
                || trace.redacted
                || trace.final_output.as_ref() != Some(&row.response)
            {
                return Err(integrity());
            }
            let (end, calls) = trace.steps.split_last().ok_or_else(integrity)?;
            if end.kind != StepKind::LlmCall
                || end.result != Some(json!({"adapter":crate::runner::AGENT_PROTOCOL}))
                || end.tool.is_some()
                || end.args.is_some()
                || trace
                    .steps
                    .iter()
                    .enumerate()
                    .any(|(i, s)| s.index as usize != i || s.source != Some(TraceSource::Observed))
                || calls.iter().any(|s| {
                    s.kind != StepKind::ToolCall
                        || !s.tool.as_deref().is_some_and(id)
                        || !s.args.as_ref().is_some_and(Value::is_object)
                        || s.result.is_some()
                })
            {
                return Err(integrity());
            }
        } else if row.complete_tools || raw.get("trace").is_some() {
            return Err(invalid());
        }
    }
    Ok(bundle)
}

/// One local rescore, never a new sample. Only identifiers and outcome
/// metadata leave the scorer. Missing tool coverage is distinct from failure.
#[derive(Serialize)]
struct Row {
    original: String,
    test: String,
    name: String,
    repetition: usize,
    outcome: &'static str,
    tool_origin: &'static str,
    missing_tools: bool,
}

/// Totals count selected responses, including failures and unknowns.
/// All execution counters remain zero. Exit 1 takes priority over 6.
#[derive(Serialize)]
struct Report {
    reliability: Option<reliability::Report>,
    project: String,
    target: String,
    mode: String,
    source: SourceKind,
    suite_sha256: String,
    replay: bool,
    repeat: usize,
    passed: usize,
    total: usize,
    unused: usize,
    fresh_executions: usize,
    model_calls: usize,
    agent_executions: usize,
    tool_executions: usize,
    exit: i32,
    rescores: Vec<Row>,
}

fn replay(options: Options) -> Check<Report> {
    if matches!(options.repeat, Some(0 | 4097..)) {
        return Err(invalid());
    }
    let b = load(options.example)?;
    let preview = normalize(&b.suite).map_err(|_| invalid())?;
    let tests = preview.definition["tests"].as_array().unwrap();
    let mut groups = BTreeMap::new();
    for test in tests {
        groups.insert(test["id"].as_str().ok_or_else(invalid)?, (test, Vec::new()));
    }
    let mut seen = BTreeSet::new();
    for r in b.records {
        let (test, rows) = groups.get_mut(r.test.as_str()).ok_or_else(invalid)?;
        if !id(&r.original) || !seen.insert(r.original.clone()) {
            return Err(Problem(
                2,
                "insufficient-records",
                "Supply distinct original execution IDs.".into(),
            ));
        }
        if r.repetition != rows.len() + 1 || test["messages"].as_array() != Some(&r.messages) {
            return Err(invalid());
        }
        rows.push(r);
    }
    let mut selected = vec![];
    let mut count = options.repeat;
    for (i, t) in tests.iter().enumerate() {
        if t["name"].as_str().unwrap().len() > 512 {
            return Err(invalid());
        }
        let key = t["id"].as_str().unwrap();
        let name = t["name"].as_str().unwrap();
        if options
            .filter
            .as_ref()
            .is_some_and(|f| !key.contains(f) && !name.contains(f))
            || options
                .tag
                .as_ref()
                .is_some_and(|tag| !t["tags"].as_array().unwrap().iter().any(|s| s == tag))
        {
            continue;
        }
        let plan = preview
            .prepare(
                i,
                &[
                    Capability::Response,
                    Capability::ToolCalls,
                    Capability::CompleteTools,
                ],
                None,
            )
            .map_err(|_| {
                Problem(
                    2,
                    "offline-conflict",
                    "Select unconditional local response or tool checks without a judge or script."
                        .into(),
                )
            })?;
        let (_, rows) = groups.remove(key).unwrap();
        if rows.is_empty() {
            return Err(missing());
        }
        let n = *count.get_or_insert(rows.len());
        if options.repeat.is_none() && n != rows.len() {
            return Err(Problem(
                2,
                "insufficient-records",
                "Unequal groups. Select a shared count with --repeat 1.".into(),
            ));
        }
        if n > rows.len() {
            let message = if rows.len() == 1 && n == 5 {
                format!("Only one response was recorded for “{name}”. Replaying it five times cannot measure consistency.")
            } else {
                format!(
                    "Only {} responses available for “{name}”. Supply {n} distinct responses.",
                    rows.len()
                )
            };
            return Err(Problem(2, "insufficient-records", message));
        }
        selected.push((plan, name, rows.into_iter()));
    }
    if selected.is_empty() {
        return Err(Problem(
            6,
            "empty-selection",
            "Remove the filter or tag and retry.".into(),
        ));
    }
    let repeat = count.unwrap();
    let total = repeat * selected.len();
    if total > 4096 {
        return Err(invalid());
    }
    let source = if b.source == SourceKind::Recorded {
        reliability::Source::Recorded
    } else {
        reliability::Source::Fixture
    };
    let mut grid = Grid::new(
        source,
        selected
            .iter()
            .map(|(_, name, _)| name.to_string())
            .collect(),
        vec![b.mode.clone()],
        repeat,
        tests.len() - selected.len(),
    )
    .map_err(|_| invalid())?;
    let mut report = Report {
        reliability: None,
        project: b.project,
        target: b.target,
        mode: b.mode,
        source: b.source,
        suite_sha256: b.suite_sha256,
        replay: true,
        repeat,
        passed: 0,
        total,
        unused: seen.len() - total,
        fresh_executions: 0,
        model_calls: 0,
        agent_executions: 0,
        tool_executions: 0,
        exit: 0,
        rescores: Vec::new(),
    };
    if options.preview {
        return Ok(report);
    }
    let origin = match b.source {
        SourceKind::Recorded => "recorded response",
        SourceKind::Synthetic => "synthetic response",
        SourceKind::Mock => "mock response",
    };
    for repetition in 1..=repeat {
        for (index, (plan, name, rows)) in selected.iter_mut().enumerate() {
            let r = rows.next().unwrap();
            let observed = r.trace.is_some();
            let evidence = Evidence {
                trace: r.trace,
                complete_tools: r.complete_tools,
                ..Evidence::default()
            };
            let findings = plan.score(&evidence, Some(&r.response), origin);
            let missing_tools = findings
                .iter()
                .any(|f| f.outcome == Outcome::Missing && f.field.contains(".tools"));
            // Describe the deciding assertion even if an earlier one was unobservable.
            let finding = findings
                .iter()
                .min_by_key(|f| match f.outcome {
                    Outcome::Error => 0,
                    Outcome::Failed => 1,
                    Outcome::Review => 2,
                    Outcome::Missing => 3,
                    Outcome::Passed => 4,
                })
                .ok_or_else(invalid)?;
            let (reason, outcome) = match finding.outcome {
                Outcome::Error => (Reason::ExecutionFailed, "error"),
                Outcome::Failed => (Reason::Mismatch, "failed"),
                Outcome::Passed => (Reason::Matched, "passed"),
                Outcome::Review => (Reason::ReviewRequired, "review-required"),
                Outcome::Missing => (Reason::Unobserved, "inconclusive"),
            };
            let row = grid
                .settle(
                    index + 1,
                    repetition,
                    &report.mode,
                    reason,
                    1,
                    findings
                        .iter()
                        .any(|f| f.critical && f.outcome == Outcome::Failed),
                )
                .map_err(|_| invalid())?;
            row.trace = observed.then(|| r.original.clone());
            row.method = finding.method.clone();
            row.origin = finding.observation.into();
            row.expected = format!("Satisfy {}", finding.field);
            row.message = finding.reason.into();
            if finding.actual.is_null() {
                row.actual = None
            } else if let Some(calls) = finding.actual.as_array() {
                row.actual = Some(format!("{} observed calls", calls.len()))
            }
            report.rescores.push(Row {
                original: r.original,
                test: r.test,
                name: name.to_string(),
                repetition,
                outcome,
                tool_origin: if observed { "recorded" } else { "unavailable" },
                missing_tools,
            });
        }
    }
    let result = grid.finish(Reason::Pending);
    report.passed = result.counts.passed;
    report.exit = result.counts.exit(false);
    report.reliability = Some(result);
    Ok(report)
}

impl Report {
    fn show(&self) {
        let ui = Layout::stdout();
        println!(
            "{}\n",
            ui.heading(&format!("{} {} Offline", self.project, ui.separator()))
        );
        let (kind, label) = match self.source {
            SourceKind::Recorded => ("Recorded", "Recorded fixtures"),
            SourceKind::Mock => ("Mock", "Supplied mocks"),
            SourceKind::Synthetic => ("Synthetic", "Synthetic fixtures"),
        };
        for row in &self.rescores {
            if row.outcome == "failed" {
                println!(
                    "{}",
                    ui.status(
                        Mark::Fail,
                        &format!(
                            "Failed {} {} (repetition {})",
                            ui.separator(),
                            row.name,
                            row.repetition
                        )
                    )
                )
            }
            if row.missing_tools {
                if row.outcome == "inconclusive" {
                    println!(
                        "{}",
                        ui.status(
                            Mark::Review,
                            &format!("Inconclusive {} {}", ui.separator(), row.name)
                        )
                    )
                }
                println!(
                    "{}",
                    crate::cli::view::wrap(
                        &format!(
                            "  Missing recorded tool calls for repetition {}.",
                            row.repetition
                        ),
                        ui.width
                    )
                );
                println!(
                    "{}\n",
                    crate::cli::view::wrap(
                        "  Provide the recorded trace to check the call order.",
                        ui.width
                    )
                )
            }
        }
        if let Some(r) = &self.reliability {
            println!("{}", crate::cli::results::display(r, ui));
        }
        let rate = ui.rate(self.passed as u64, self.total as u64);
        for (key, value) in [
            (format!("{kind} responses passed"), rate.as_str()),
            ("Response source".into(), label),
            ("Model calls".into(), "0"),
            ("Agent executions".into(), "0"),
            ("Tool executions".into(), "0"),
        ] {
            println!("{}", ui.field(&format!("{key:<26}"), value, None))
        }
        if self.unused > 0 {
            println!(
                "{}",
                ui.field("Unused responses", &self.unused.to_string(), None)
            )
        }
        if self.exit == 0 {
            println!(
                "\n{}",
                ui.status(
                    Mark::Pass,
                    &format!(
                        "All {} responses satisfied the test expectations.",
                        kind.to_lowercase()
                    )
                )
            )
        }
        println!(
            "{}",
            crate::cli::view::wrap(
                "Replay only. No fresh executions or new reliability samples.",
                ui.width
            )
            .lines()
            .map(|line| ui.metadata(line))
            .collect::<Vec<_>>()
            .join("\n")
        );
    }
}
