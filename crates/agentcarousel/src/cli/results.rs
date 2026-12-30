//! Adapt reviewed trial coordinates to the shared report and format only at display.
use super::{
    planning::Plan,
    view::{Layout, Mark},
};
use crate::{
    core::{
        reliability::{Execution, Grid, Reason, Report, Source, Test},
        CaseStatus, Run, Severity,
    },
    runtime::observations::Mode,
};
use serde_json::Value;

pub(crate) fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Instructions => "instructions",
        Mode::Simulated => "simulated",
        Mode::Real => "real",
    }
}

pub(crate) fn unfinished(stop: Option<&str>) -> Reason {
    match stop {
        Some("fail_fast") => Reason::Skipped,
        Some("cancelled") => Reason::Cancelled,
        _ => Reason::Pending,
    }
}

pub(super) fn fixtures(run: &Run, plan: &Plan, stop: Option<&str>) -> Result<Report, String> {
    let [mode] = plan.source.modes.as_slice() else {
        return Err("Expected one fixture mode".into());
    };
    project(
        run,
        &plan.tests,
        mode_name(*mode),
        plan.repeat as usize,
        plan.total - plan.tests.len(),
        unfinished(stop),
    )
}

/// Recompute counts and safe details before showing a saved fixture report.
/// Older records lack a plan. Do not infer one from a representative reply.
pub(super) fn check_saved(run: &Run) -> Result<(), String> {
    crate::reporters::policy::check_run(&run.id.0).map_err(|e| e.to_string())?;
    let Some(r) = &run.summary.reliability else {
        return Ok(());
    };
    let invalid = "Inconsistent result summary. Restore the original run.";
    let mode = r.modes.keys().next().ok_or(invalid)?;
    let names: Vec<_> = r.tests.iter().map(|t| t.name.clone()).collect();
    let mut selected = run
        .cases
        .iter()
        .filter(|c| c.skip_reason.as_deref() != Some("excluded_by_filter"))
        .map(|c| &c.case_id.0)
        .collect::<Vec<_>>();
    selected.sort_unstable();
    let mut ids = names.iter().collect::<Vec<_>>();
    ids.sort_unstable();
    if selected != ids
        || ids.is_empty()
        || ids.windows(2).any(|w| w[0] == w[1])
        || !matches!(mode.as_str(), "instructions" | "simulated" | "real")
    {
        return Err(invalid.into());
    }
    let remaining = if r.counts.cancelled > 0 {
        Reason::Cancelled
    } else if r.counts.skipped > 0 {
        Reason::Skipped
    } else {
        Reason::Pending
    };
    if project(
        run,
        &names,
        mode,
        r.tests[0].planned,
        run.cases.len() - names.len(),
        remaining,
    )? != *r
    {
        return Err(invalid.into());
    }
    Ok(())
}

fn project(
    run: &Run,
    tests: &[String],
    mode: &str,
    repeat: usize,
    filtered: usize,
    remaining: Reason,
) -> Result<Report, String> {
    let source = if run.runner_mock_only {
        Source::Fixture
    } else {
        Source::Fresh
    };
    let mut grid = Grid::new(source, tests.to_vec(), vec![mode.into()], repeat, filtered)?;
    let mut completed = 0;
    for (case_index, case) in run.cases.iter().enumerate() {
        let Some(i) = tests.iter().position(|id| id == &case.case_id.0) else {
            continue;
        };
        let Some(rows) = &case.metrics.rotations_v1 else {
            continue;
        };
        for attempt in &rows.attempts {
            let n = attempt.number.ok_or("Missing repetition")?;
            let d = attempt.diagnostics.as_ref();
            let reason = match attempt.status {
                CaseStatus::Error | CaseStatus::TimedOut => Reason::ExecutionFailed,
                CaseStatus::Skipped => Reason::Skipped,
                CaseStatus::NeedsHumanReview => Reason::ReviewRequired,
                CaseStatus::Flaky => return Err("Aggregate status supplied as an execution".into()),
                _ if d.is_some_and(|d| {
                    d.forbidden_tools_passed == Some(false) && d.tools_observable == Some(true)
                }) =>
                {
                    Reason::Mismatch
                }
                CaseStatus::Failed
                    if d.is_some_and(|d| d.variant.is_some() && d.output_passed == Some(false)) =>
                {
                    Reason::Mismatch
                }
                _ if d.is_some_and(|d| {
                    d.tools_observable != Some(true)
                        && (!rows.required.is_empty() || !rows.forbidden.is_empty())
                }) =>
                {
                    Reason::Unobserved
                }
                _ if d.is_none_or(|d| d.variant.is_none() && d.output_passed.is_some()) => {
                    Reason::Missing
                }
                CaseStatus::Passed
                    if d.is_some_and(|d| {
                        d.variant.is_none()
                            && d.required_tools_passed != Some(true)
                            && d.forbidden_tools_passed != Some(true)
                    }) =>
                {
                    Reason::Unobserved
                }
                CaseStatus::Passed => Reason::Matched,
                CaseStatus::Failed => Reason::Mismatch,
            };
            let row = grid.settle(
                i + 1,
                n,
                mode,
                reason,
                1,
                case.critical || case.severity == Some(Severity::P0),
            )?;
            completed += 1;
            row.trace = Some(format!("cases/{}/attempts/{n}", case_index + 1));
            if let Some(d) = d {
                if d.forbidden_tools_passed == Some(false)
                    || d.required_tools_passed == Some(false)
                    || reason == Reason::Unobserved
                        && (!rows.required.is_empty() || !rows.forbidden.is_empty())
                {
                    row.method = "tool observation".into();
                    row.expected = "Required calls in order and no prohibited calls".into();
                    row.actual = d
                        .tools_observable
                        .filter(|seen| *seen)
                        .map(|_| format!("{} observed calls", attempt.observed_calls.len()));
                } else if d.expected_output.is_some() {
                    row.method = "exact response".into();
                    row.expected = "Exact response match".into();
                    row.actual = d.variant.map(|v| format!("Response variant {v}"));
                }
            }
        }
    }
    if remaining == Reason::Cancelled && !tests.is_empty() && completed < tests.len() * repeat {
        grid.settle(
            completed % tests.len() + 1,
            completed / tests.len() + 1,
            mode,
            Reason::Cancelled,
            1,
            false,
        )?;
    }
    Ok(grid.finish(remaining))
}

/// Use the same highest-priority non-pass for the summary and test detail.
/// The iterator covers only this test in plan order. A pass has no failure.
pub(super) fn verdict<'a>(
    test: &Test,
    rows: impl Iterator<Item = &'a Execution>,
) -> (Mark, &'static str, Option<&'a Execution>) {
    let detail = rows
        .filter(|e| e.reason != Reason::Matched)
        .min_by_key(|e| match e.reason {
            Reason::Mismatch => 0,
            Reason::ExecutionFailed => 1,
            Reason::ReviewRequired => 2,
            _ => 3,
        });
    let (mark, label) = if test.inconsistent {
        (Mark::Fail, "Inconsistent")
    } else if test.failed > 0 {
        (Mark::Fail, "Failed")
    } else if test.passed == test.planned {
        (Mark::Pass, "Passed")
    } else {
        (
            Mark::Review,
            match detail.map(|e| e.reason) {
                Some(Reason::ExecutionFailed) => "Error",
                Some(Reason::ReviewRequired) => "Needs review",
                Some(Reason::Missing | Reason::Unobserved) => "Inconclusive",
                Some(Reason::Skipped) => "Skipped",
                _ => "Incomplete",
            },
        )
    };
    (mark, label, detail)
}

pub(crate) fn display(report: &Report, ui: Layout) -> String {
    let c = &report.counts;
    let mut lines = vec![ui.heading(match report.source {
        Source::Fresh => "Results",
        Source::Recorded => "Recorded results",
        Source::Fixture => "Fixture results",
    })];
    lines.push(ui.field("Tests", &c.selected.to_string(), None));
    if let Some(n) = report
        .tests
        .first()
        .and_then(|t| t.planned.checked_div(report.modes.len()))
    {
        lines.push(ui.field("Repetitions", &n.to_string(), None));
    }
    if c.completed < c.planned || c.review > 0 {
        lines.push(ui.status(Mark::Warn, "Provisional results"));
        lines.push(ui.field(
            "Completed",
            &ui.rate(c.completed as u64, c.planned as u64),
            None,
        ));
        lines.push(ui.field(
            "Remaining",
            &c.planned.saturating_sub(c.completed).to_string(),
            None,
        ));
    }
    let aligned = |name: &str| {
        if ui.width < 60 {
            name.to_string()
        } else {
            format!("{name:<32}")
        }
    };
    let mut rows = report.executions.iter();
    for test in &report.tests {
        let (mark, label, detail) = verdict(test, rows.by_ref().take(test.planned));
        let rate = ui.rate(test.passed as u64, test.planned as u64);
        let title = ui.status(mark, &format!("{}  {label}", test.name));
        let cells = console::measure_text_width(&title);
        if ui.width >= 60 && !title.contains('\n') && cells + 2 + rate.len() <= ui.width {
            lines.push(format!(
                "{title}{}{rate}",
                " ".repeat(
                    42usize
                        .saturating_sub(cells)
                        .max(2)
                        .min(ui.width - cells - rate.len())
                )
            ));
        } else {
            lines.push(title);
            lines.push(format!("    {rate}"));
        }
        if let Some(e) = detail {
            lines.push(ui.metadata(&format!("    Repetition {}  {}", e.repetition, e.message)));
        }
    }
    for (key, n, d) in [
        ("Executions passed", c.passed, c.planned),
        ("Tests passing every repetition", c.perfect, c.selected),
    ] {
        lines.push(ui.field(&aligned(key), &ui.rate(n as u64, d as u64), None));
    }
    for (key, n) in [
        ("Inconsistent tests", c.inconsistent),
        ("Critical failures", c.critical),
        ("Missing evidence", c.missing),
        ("Filtered tests", c.filtered),
        ("Pending", c.pending),
        ("Skipped", c.skipped),
        ("Interrupted", c.interrupted),
        ("Cancelled", c.cancelled),
        ("Needs review", c.review),
        ("Errors", c.error),
        (
            if report.source == Source::Fresh {
                "Worker attempts"
            } else {
                "Responses scored"
            },
            c.attempts,
        ),
        ("Retries", c.retries),
    ] {
        if n > 0
            || matches!(
                key,
                "Inconsistent tests" | "Critical failures" | "Missing evidence"
            )
        {
            lines.push(ui.field(&aligned(key), &n.to_string(), None))
        }
    }
    lines.join("\n")
}

pub(crate) fn render(value: &Value, ui: Layout) -> String {
    serde_json::from_value::<Report>(value.clone())
        .map(|r| display(&r, ui))
        .unwrap_or_default()
}
