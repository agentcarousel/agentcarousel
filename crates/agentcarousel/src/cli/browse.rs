//! Read-only projections for history and show. See docs/reference.md#compare-runs.
use super::{
    output::{JsonError, JsonOutput},
    view::{Layout, Mark},
    GlobalOptions,
};
use crate::{
    core::{reliability::Report, Role, Run},
    reporters,
    runner::SecretScrubber,
};
use serde_json::{json, Value};
use std::path::Path;

/// A checked run in one history store. An absent report means aggregate-only.
/// Details are populated only for an exact selected test, never for a listing.
/// IDs are local to one store. Project, target and suite use saved labels or
/// revision digests. Provisional means review or planned work is outstanding.
/// Never use this view as a grant. Restore the original on validation failure.
#[derive(serde::Serialize)]
pub(crate) struct Saved {
    pub id: String,
    pub project: String,
    pub target: String,
    pub suite: String,
    pub provisional: bool,
    pub reliability: Option<Report>,
    pub detail: Option<Value>,
}

pub(crate) fn clean(s: &str) -> String {
    SecretScrubber.scrub_string(s).0
}

fn fixture(run: &Run, test: Option<&str>) -> Saved {
    let agent = run.subject.as_ref().and_then(|s| s.agent.as_ref());
    let project = run.skill_or_agent.as_deref().unwrap_or("Unavailable");
    let mut target = agent
        .map(|a| a.name.as_ref().unwrap_or(&a.id).as_str())
        .unwrap_or(project)
        .to_owned();
    if let Some(version) = agent.and_then(|a| a.version.as_ref()) {
        target.push_str(&format!("@{version}"))
    }
    let suite = match (&run.fixture_bundle_id, &run.fixture_bundle_version) {
        (Some(id), Some(ver)) => format!("{id}@{ver}"),
        _ => run
            .subject
            .as_ref()
            .filter(|s| !s.fixture_files.is_empty())
            .map(|s| {
                s.fixture_files
                    .iter()
                    .map(|f| f.sha256.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "Unavailable".into()),
    };
    let detail = test
        .and_then(|id| run.cases.iter().find(|c| c.case_id.0 == id))
        .map(fixture_detail);
    Saved {
        id: run.id.0.clone(),
        project: clean(project),
        target: clean(&target),
        suite: clean(&suite),
        provisional: run
            .summary
            .reliability
            .as_ref()
            .is_some_and(|r| r.counts.review > 0 || r.counts.completed < r.counts.planned),
        reliability: run.summary.reliability.clone(),
        detail,
    }
}

fn fixture_detail(c: &crate::core::CaseResult) -> Value {
    let rows = c.metrics.rotations_v1.as_ref();
    let attempts = rows
        .into_iter()
        .flat_map(|r| &r.attempts)
        .map(|a| {
            let d = a.diagnostics.as_ref();
            json!({
                "repetition": a.number,
                "reply": d.and_then(|d|d.response.as_ref()),
                "calls": d.filter(|d|d.tools_observable==Some(true)).map(|_|&a.observed_calls),
                "simulated_results": a.simulated_results,
                "assertions": d.map(|d|&d.assertions),
                "required_passed": d.and_then(|d|d.required_tools_passed),
                "forbidden_passed": d.and_then(|d|d.forbidden_tools_passed),
                "response_passed": d.and_then(|d|d.output_passed)
            })
        })
        .collect::<Vec<_>>();
    let input = c
        .input
        .iter()
        .filter(|m| m.role == Role::User)
        .map(|m| clean(&m.content))
        .collect::<Vec<_>>();
    json!({
        "id": c.case_id.0, "input": input, "severity": c.severity, "critical": c.critical,
        "required": rows.map(|r|&r.required), "forbidden": rows.map(|r|&r.forbidden),
        "attempts": attempts
    })
}

/// Reference errors deliberately omit database paths, record contents and I/O details.
#[derive(Clone, Copy)]
enum Problem {
    Missing,
    Withheld,
    Ambiguous,
    Access,
    Unreadable,
}
fn db_error(e: reporters::HistoryError) -> Problem {
    match e {
        reporters::HistoryError::Withheld => Problem::Withheld,
        reporters::HistoryError::OpenError { .. }
        | reporters::HistoryError::ConnectError { .. } => Problem::Access,
        _ => Problem::Unreadable,
    }
}

fn read(
    project: Option<&Path>,
    limit: usize,
    query: Option<(&str, Option<&str>)>,
    verbose: bool,
) -> Result<Vec<Saved>, Problem> {
    use Problem::*;
    let keys = if let Some(root) = project {
        crate::runtime::project::history_keys(root).map_err(|_| Access)?
    } else {
        reporters::inspect_keys(if query.is_some() {
            i64::MAX as usize
        } else {
            limit
        })
        .map_err(db_error)?
        .into_iter()
        .map(|r| r.id)
        .collect()
    };
    let load = |key: &str, test: Option<&str>| {
        if let Some(root) = project {
            return crate::runtime::project::saved(root, key, test).map_err(|_| Unreadable);
        }
        let run = reporters::inspect_run(reporters::history_path(), key, verbose && test.is_some())
            .map_err(db_error)?
            .ok_or(Missing)?;
        if run.id.0 != key {
            return Err(Unreadable);
        }
        super::results::check_saved(&run).map_err(|_| Unreadable)?;
        Ok(fixture(&run, test))
    };
    let Some((reference, scope)) = query else {
        return keys.iter().take(limit).map(|id| load(id, None)).collect();
    };
    if reference.trim().is_empty() {
        return Err(Missing);
    }
    let mut test = Some(reference);
    let key = if let Some(id) = scope {
        keys.iter().find(|k| *k == id).ok_or(Missing)?
    } else if let Some(id) = keys.iter().find(|k| *k == reference) {
        test = None;
        id
    } else {
        let mut matches = keys.iter().filter(|k| {
            k.get(..reference.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(reference))
        });
        let prefix = matches.next();
        if matches.next().is_some() {
            return Err(Ambiguous);
        }
        let latest = keys.first().ok_or(Missing)?;
        let row = load(latest, test)?;
        if selected(&row, reference) {
            if prefix.is_some() {
                return Err(Ambiguous);
            }
            return Ok(vec![row]);
        }
        test = None;
        prefix.ok_or(Missing)?
    };
    let row = load(key, test)?;
    if test.is_some_and(|t| !selected(&row, t)) {
        return Err(Missing);
    }
    Ok(vec![row])
}
fn selected(row: &Saved, id: &str) -> bool {
    row.reliability
        .as_ref()
        .is_some_and(|r| r.tests.iter().any(|t| t.name == id))
        && row.detail.is_some()
}

pub(super) fn open(
    project: Option<&Path>,
    config: Option<&Path>,
    limit: usize,
    query: Option<(&str, Option<&str>)>,
    globals: &GlobalOptions,
) -> i32 {
    let command = if query.is_some() { "show" } else { "history" };
    let rows = match read(project, limit, query, globals.verbose > 0) {
        Ok(rows) => rows,
        Err(e) => {
            let (exit, code, message) = match e {
                Problem::Withheld => (
                    4,
                    "withheld",
                    "History unavailable. Check current exclusions and recovery permission.",
                ),
                Problem::Missing => (
                    5,
                    "not_found",
                    "No matching run or selected test. Check agc history.",
                ),
                Problem::Ambiguous => (
                    5,
                    "ambiguous",
                    "More than one match. Choose an exact run ID from agc history.",
                ),
                Problem::Access => (
                    4,
                    "inaccessible",
                    "Cannot access history. Check the project and permissions.",
                ),
                Problem::Unreadable => (
                    4,
                    "unreadable",
                    "Cannot read history. Restore the original record.",
                ),
            };
            if globals.json {
                JsonOutput::err(command, JsonError::new(code, message)).print()
            } else {
                eprintln!("{}", Layout::stderr().status(Mark::Warn, message))
            }
            return exit;
        }
    };
    if globals.json {
        JsonOutput::ok(
            command,
            if query.is_some() {
                json!(rows[0])
            } else {
                json!({"runs":rows})
            },
        )
        .print()
    } else {
        let ui = Layout::stdout();
        if query.is_none() {
            println!("{}", ui.heading("Run history"));
            if rows.is_empty() {
                println!("No saved runs.")
            }
        }
        for row in &rows {
            println!("{}", header(row, ui));
            if let Some(r) = &row.reliability {
                if let Some(detail) = &row.detail {
                    inspect(r, detail, ui, globals.verbose > 0)
                } else if query.is_some() {
                    println!("{}", super::results::display(r, ui))
                } else {
                    for (label, n, d) in [
                        ("Executions passed", r.counts.passed, r.counts.planned),
                        (
                            "Tests passing every repetition",
                            r.counts.perfect,
                            r.counts.selected,
                        ),
                    ] {
                        println!("{}", ui.field(label, &ui.rate(n as u64, d as u64), None))
                    }
                }
            } else {
                println!("Repetition evidence unavailable.")
            }
        }
        if let Some(row) = rows.first().filter(|_| query.is_none()) {
            println!(
                "{}",
                command_line(ui, &configured_next(&row.id, None, project, config))
            )
        }
    }
    0
}

fn revision(label: &str) -> String {
    if label.starts_with("sha256:") && label.len() > 36 {
        format!("{}...", label.chars().take(23).collect::<String>())
    } else {
        label.into()
    }
}
fn header(row: &Saved, ui: Layout) -> String {
    let mut lines = vec![
        ui.identifier_field("Run", &row.id),
        ui.field("Project", &row.project, None),
        ui.identifier_field("Target", &revision(&row.target)),
        ui.identifier_field("Suite", &revision(&row.suite)),
    ];
    if let Some(r) = &row.reliability {
        lines.push(ui.field(
            "Source",
            match r.source {
                crate::core::reliability::Source::Fresh => "Fresh",
                crate::core::reliability::Source::Recorded => "Recorded",
                crate::core::reliability::Source::Fixture => "Fixture",
            },
            None,
        ));
    }
    if row.provisional {
        lines.push(ui.status(Mark::Warn, "Provisional results"))
    }
    lines.join("\n")
}

fn argument(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
    {
        s.into()
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}
/// Break a long generated inspection command at the option terminator.
/// Keep each quoted argument intact for copying into a shell.
pub(crate) fn command_line(ui: Layout, cmd: &str) -> String {
    if console::measure_text_width(cmd) > ui.width && !cmd.contains('\'') {
        if let Some((head, tail)) = cmd.split_once(" -- ") {
            return format!(
                "{} \\\n  {}",
                ui.command(head),
                ui.command(&format!("-- {tail}"))
            );
        }
    }
    ui.command(cmd)
}

pub(crate) fn next(id: &str, r: Option<&Report>, project: Option<&Path>) -> String {
    configured_next(id, r, project, None)
}
pub(super) fn configured_next(
    id: &str,
    r: Option<&Report>,
    project: Option<&Path>,
    config: Option<&Path>,
) -> String {
    let mut cmd = "agc show".to_owned();
    if let Some(path) = config {
        cmd.push_str(&format!(" --config={}", argument(&path.to_string_lossy())))
    }
    if let Some(path) = project {
        cmd.push_str(&format!(" --project={}", argument(&path.to_string_lossy())))
    }
    if let Some(t) = r.and_then(|r| {
        r.tests
            .iter()
            .find(|t| t.failed > 0)
            .or_else(|| r.tests.iter().find(|t| t.passed < t.planned))
    }) {
        cmd.push_str(&format!(" --run={} -- {}", argument(id), argument(&t.name)))
    } else {
        cmd.push_str(&format!(" -- {}", argument(id)))
    }
    cmd
}
pub(super) fn summary(run: &Run, ui: Layout) -> String {
    header(&fixture(run, None), ui)
}

fn inspect(r: &Report, d: &Value, ui: Layout, verbose: bool) {
    let Some((index, t)) = r.tests.iter().enumerate().find(|(_, t)| t.name == d["id"]) else {
        return;
    };
    println!("{}", ui.heading(&t.name));
    let rows = r.executions.iter().filter(|e| e.position == index + 1);
    let (mark, status, _) = super::results::verdict(t, rows.clone());
    println!(
        "{}\n{}",
        ui.status(mark, status),
        ui.field("Passed", &ui.rate(t.passed as u64, t.planned as u64), None)
    );
    let field = |key: &str, v: &Value| {
        let text = match v {
            Value::Null => "Unavailable".into(),
            Value::String(s) => s.clone(),
            _ => v.to_string(),
        };
        println!("{}", ui.detail_field(key, &text))
    };
    field("Input", &d["input"]);
    field("Severity", &d["severity"]);
    if !d["baseline"].is_null() {
        field("Baseline by mode", &d["baseline"])
    }
    if d["critical"] == true {
        println!("{}", ui.status(Mark::Warn, "Critical criterion"))
    }
    field("Expected calls", &d["required"]);
    field("Prohibited calls", &d["forbidden"]);
    if !verbose && t.passed > 0 && t.passed < t.planned {
        println!(
            "{}",
            ui.metadata("Use --verbose to include passing repetitions.")
        );
    }
    for e in rows.filter(|e| {
        verbose || t.passed == t.planned || e.reason != crate::core::reliability::Reason::Matched
    }) {
        println!(
            "{}",
            ui.heading(&format!("Repetition {}  {}", e.repetition, e.mode))
        );
        for (key, text) in [
            ("Result", &e.message),
            ("Expected", &e.expected),
            ("Evidence", &e.origin),
        ] {
            println!("{}", ui.detail_field(key, text))
        }
        if e.reason == crate::core::reliability::Reason::Mismatch {
            println!(
                "{}",
                ui.status(Mark::Fail, &format!("Failed repetition {}", e.repetition))
            )
        }
        field("Actual", &json!(e.actual));
        field("Trace", &json!(e.trace));
        let a = d["attempts"]
            .as_array()
            .and_then(|rows| {
                rows.iter().find(|a| {
                    a["repetition"] == e.repetition && (a["mode"].is_null() || a["mode"] == e.mode)
                })
            })
            .unwrap_or(&Value::Null);
        for (key, name) in [
            ("Reply", "reply"),
            ("Evidence classes", "evidence"),
            ("Failures", "failures"),
            ("Gaps", "gaps"),
            ("Tool calls", "calls"),
            ("Argument differences", "differences"),
            ("Script outputs", "outputs"),
            ("Execution grant recorded", "permission"),
            ("Simulated results", "simulated_results"),
            ("Assertions", "assertions"),
            ("Response passed", "response_passed"),
            ("Required calls passed", "required_passed"),
            ("Prohibitions passed", "forbidden_passed"),
        ] {
            if a.get(name).is_some()
                || matches!(
                    name,
                    "calls" | "reply" | "permission" | "outputs" | "differences"
                )
            {
                field(key, &a[name])
            }
        }
    }
    println!("{}", ui.metadata("Check the baseline with agc compare."));
    println!("{}", ui.command("agc run --preview"));
}
