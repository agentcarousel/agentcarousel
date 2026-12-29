use crate::cli::view::{safe, Layout};
use crate::core::{fmt_tokens, CaseResult, CaseStatus, EvalScores, Role, RubricScore, Run};
use console::style;
use serde_json::Value;

const HUMAN_ERROR_MAX: usize = 280;

/// `n` and the noun in the right number: `1 case`, `2 cases`.
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Human-oriented case id: segment after the last `/`, or the full id.
fn case_label(case_id: &str) -> &str {
    case_id.rsplit_once('/').map(|(_, s)| s).unwrap_or(case_id)
}

fn header_skill_label(run: &Run) -> String {
    if let Some(ref s) = run.skill_or_agent {
        return s.clone();
    }
    run.cases
        .first()
        .map(|c| {
            c.case_id
                .0
                .rsplit_once('/')
                .map(|(p, _)| p.to_string())
                .unwrap_or_else(|| c.case_id.0.clone())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "fixtures".to_string())
}

fn run_subtitle(run: &Run) -> String {
    let cmd = run.command.as_str();
    if run.runner_mock_only {
        let mut parts: Vec<&str> = Vec::new();
        if run.runner_offline {
            parts.push("offline");
        }
        if run.runner_mock_strict {
            parts.push("mock-strict");
        }
        let inner = if parts.is_empty() {
            "mock".to_string()
        } else {
            parts.join(" · ")
        };
        format!("Running {cmd} ({inner})")
    } else {
        format!("Running {cmd} (live)")
    }
}

fn case_duration_secs(case: &CaseResult) -> f64 {
    let ms = case.metrics.total_latency_ms as f64 / 1000.0;
    if ms <= 0.0 {
        0.1
    } else {
        ms
    }
}

fn fmt_duration(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{:.0}ms", ms)
    } else {
        format!("{:.1}s", ms / 1000.0)
    }
}

/// Collapse whitespace and cap length with an ellipsis (character-aware).
fn truncate_human(s: &str, max_chars: usize) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    format!(
        "{}…",
        trimmed
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect::<String>()
    )
}

/// Pull a human-readable message from provider-style JSON (e.g. Gemini `error.message`).
fn extract_json_message(v: &Value) -> Option<String> {
    if let Some(err) = v.get("error") {
        if let Some(m) = err.get("message").and_then(|x| x.as_str()) {
            return Some(m.to_string());
        }
    }
    if let Some(m) = v.get("message").and_then(|x| x.as_str()) {
        return Some(m.to_string());
    }
    None
}

/// Shorten API / provider errors for the terminal: prefer nested JSON `message`, else trim + cap.
fn humanize_error_line(err: &str) -> String {
    let trimmed = err.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(msg) = extract_json_message(&v) {
            return truncate_human(&msg, HUMAN_ERROR_MAX);
        }
    }

    if let Some(start) = trimmed.find('{') {
        let tail = trimmed[start..].trim();
        if let Ok(v) = serde_json::from_str::<Value>(tail) {
            if let Some(msg) = extract_json_message(&v) {
                let prefix = trimmed[..start].trim();
                let core = truncate_human(&msg, HUMAN_ERROR_MAX);
                if prefix.is_empty() {
                    return core;
                }
                return truncate_human(&format!("{prefix} {core}"), HUMAN_ERROR_MAX);
            }
        }
    }

    truncate_human(trimmed, HUMAN_ERROR_MAX)
}

fn print_eval_failure_rationale(scores: &EvalScores) {
    match scores.evaluator.as_str() {
        "judge" => {
            print_section_header_yellow("JUDGE");
            print_judge_failure_summary(scores);
        }
        "rules" => {
            for rs in &scores.rubric_scores {
                if rs.rubric_id == "rules" {
                    if let Some(rat) = rs.rationale.as_ref() {
                        print_section_header_yellow("RULES");
                        println!(
                            "        {}",
                            style(safe(&truncate_human(rat, HUMAN_ERROR_MAX))).dim()
                        );
                    }
                    break;
                }
            }
        }
        evaluator => {
            let mut failing: Vec<&RubricScore> = scores
                .rubric_scores
                .iter()
                .filter(|r| r.score < 1.0 - f32::EPSILON)
                .collect();
            failing.sort_by(|a, b| {
                a.score
                    .partial_cmp(&b.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if !failing.is_empty() || !scores.passed {
                print_section_header_yellow(&evaluator.to_uppercase());
            }
            for rs in failing.iter().take(4) {
                let snippet = rs
                    .rationale
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("no rationale");
                let score_str = format!("{:.2}", rs.score);
                let score_styled = if rs.score < 0.5 {
                    style(score_str).red().bold()
                } else {
                    style(score_str).yellow().bold()
                };
                println!(
                    "        {} ({})  {}",
                    style(format!("· {}", safe(&rs.rubric_id))).bold(),
                    score_styled,
                    style(safe(snippet)).dim()
                );
            }
            if failing.is_empty() && !scores.passed {
                println!(
                    "        {}",
                    style("· below effectiveness threshold or aggregate failure").dim()
                );
            }
        }
    }
}

/// Overall judge narrative for the terminal, omitting empty / placeholder text.
fn judge_overall_summary_line(judge_rationale: Option<&str>) -> Option<String> {
    let jr = judge_rationale?.trim();
    if jr.is_empty() || jr == "judge completed without rationale" {
        None
    } else {
        Some(jr.to_string())
    }
}

fn print_judge_failure_summary(scores: &EvalScores) {
    if let Some(line) = judge_overall_summary_line(scores.judge_rationale.as_deref()) {
        println!("        {}", safe(&line));
    }

    let mut low: Vec<&RubricScore> = scores
        .rubric_scores
        .iter()
        .filter(|r| r.score < 1.0 - f32::EPSILON)
        .collect();
    low.sort_by(|a, b| {
        a.score
            .partial_cmp(&b.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    if !low.is_empty() {
        println!();
    }
    for rs in low.iter().take(4) {
        let snippet = rs
            .rationale
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("no rationale");
        let score_str = format!("{:.2}", rs.score);
        let score_styled = if rs.score < 0.5 {
            style(score_str).red().bold()
        } else {
            style(score_str).yellow().bold()
        };
        println!(
            "        {} ({})  {}",
            style(format!("· {}", safe(&rs.rubric_id))).bold(),
            score_styled,
            style(safe(snippet)).dim()
        );
    }

    if low.is_empty() && !scores.passed {
        println!(
            "        {}",
            style("· scores did not meet pass threshold").dim()
        );
    }
}

fn role_label(role: &Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::System => "system",
        Role::Tool => "tool",
    }
}

fn print_section_header_dim(label: &str) {
    let rule = "─".repeat(54_usize.saturating_sub(label.len()));
    println!("        {} {}", style(label).bold(), style(rule).dim());
}

fn print_section_header_cyan(label: &str) {
    let rule = "─".repeat(54_usize.saturating_sub(label.len()));
    println!(
        "        {} {}",
        style(label).bold().cyan(),
        style(rule).dim()
    );
}

fn print_section_header_yellow(label: &str) {
    let rule = "─".repeat(54_usize.saturating_sub(label.len()));
    println!(
        "        {} {}",
        style(label).bold().yellow(),
        style(rule).dim()
    );
}

fn print_case_details(case: &CaseResult) {
    let is_judged = case
        .eval_scores
        .as_ref()
        .map(|s| s.evaluator == "judge")
        .unwrap_or(false);

    if is_judged && !case.input.is_empty() {
        print_section_header_dim("INPUT");
        for msg in &case.input {
            let role = role_label(&msg.role);
            println!("        {}", style(format!("[{}]", role)).bold());
            for line in msg.content.trim().lines() {
                println!("          {}", style(safe(line)).dim());
            }
        }
        println!();
    }

    let output_example = case.metrics.rotations_v1.as_ref().is_some_and(|r| {
        r.attempts.iter().any(|a| {
            a.diagnostics
                .as_ref()
                .is_some_and(|d| d.output_passed == Some(false) && d.expected_output.is_some())
        })
    });
    if let Some(out) = case.trace.final_output.as_ref().filter(|_| !output_example) {
        let out = out.trim();
        if !out.is_empty() {
            print_section_header_cyan("AGENT REPLIED");
            for line in out.lines() {
                println!("          {}", safe(line));
            }
            println!();
        }
    }

    if let Some(scores) = case.eval_scores.as_ref() {
        print_eval_failure_rationale(scores);
    }

    if let Some(err) = case.error.as_ref() {
        let repeated = case.eval_scores.as_ref().is_some_and(|scores| {
            scores.evaluator == "rules"
                && scores.rubric_scores.iter().any(|rs| {
                    rs.rubric_id == "rules"
                        && rs.rationale.as_deref()
                            == err.strip_prefix("deterministic checks failed: ")
                        && rs.rationale.is_some()
                })
        });
        if !err.is_empty() && !repeated {
            let human = humanize_error_line(err);
            if !human.is_empty() {
                println!("        {}", style(safe(&human)).bold().red());
            }
        }
    }
    println!();
}

/// Full terminal report (eval/test/report): banner, case rows, summary, run id hint.
pub fn print_terminal(run: &Run, verbose: bool) {
    let skill = safe(&header_skill_label(run));
    let n = run.summary.total;
    println!(
        "🎠 AgentCarousel v{} · {} · {}",
        run.agentcarousel_version,
        skill,
        count(n as usize, "case", "cases")
    );
    println!();
    println!("{}", safe(&run_subtitle(run)));
    print_rotation_summary(run);
    if let Some(summary) = &run.summary.outcomes {
        println!("{}", summary.display(run.summary.total));
    }
    println!();

    let col_w = run
        .cases
        .iter()
        .map(|c| case_label(&c.case_id.0).chars().count())
        .max()
        .unwrap_or(0)
        .max(40);

    let not_tested = run
        .cases
        .iter()
        .filter(|c| c.status == CaseStatus::Skipped)
        .count();
    for case in &run.cases {
        if case.status == CaseStatus::Skipped && !verbose {
            continue;
        }
        let label = safe(case_label(&case.case_id.0));
        let secs = case_duration_secs(case);
        let pad = col_w.saturating_sub(label.chars().count());
        let padding = " ".repeat(pad);

        match case.status {
            CaseStatus::Passed => {
                println!("    \u{2705}  PASS  {}{}  ({:.1}s)", label, padding, secs)
            }
            CaseStatus::Failed => {
                println!("    \u{274c}  FAIL  {}{}  ({:.1}s)", label, padding, secs)
            }
            CaseStatus::Skipped => println!(
                "    {}  SKIP  {}{}  ({:.1}s)",
                style("\u{23ed}").yellow(),
                label,
                padding,
                secs
            ),
            CaseStatus::Flaky => println!(
                "    {}  FLAKY {}{}  ({:.1}s)",
                style("\u{26a0}").yellow(),
                label,
                padding,
                secs
            ),
            CaseStatus::TimedOut => println!(
                "    {}  TIMEOUT {}{}  ({:.1}s)",
                style("\u{23f1}").red(),
                label,
                padding,
                secs
            ),
            CaseStatus::NeedsHumanReview => println!(
                "    {}  REVIEW {}{}  ({:.1}s)",
                style("\u{1f50e}").yellow(),
                label,
                padding,
                secs
            ),
            CaseStatus::Error => println!(
                "    {}  ERROR {}{}  ({:.1}s)",
                style("\u{2716}").red(),
                label,
                padding,
                secs
            ),
        }

        if matches!(
            case.status,
            CaseStatus::Failed | CaseStatus::Error | CaseStatus::TimedOut
        ) || (verbose && matches!(case.status, CaseStatus::Passed))
        {
            println!();
            print_case_details(case);
        }

        if case.status == CaseStatus::NeedsHumanReview {
            if let Some(scores) = &case.eval_scores {
                for item in scores
                    .rubric_scores
                    .iter()
                    .filter(|r| r.needs_human_review())
                {
                    println!("    Review criterion  {}", safe(&item.rubric_id));
                }
            }
            if let Some(reply) = &case.trace.final_output {
                println!("    Representative reply  {reply:?}");
            }
        }
        if let Some(severity) = case.severity {
            println!("    Severity  {severity:?}");
        }
        if case.metrics.rotations_v1.is_none() {
            println!("    Diagnostics  Not recorded by this run")
        }
        if let Some(r) = &case.metrics.rotations_v1 {
            print_attempts(r);
            crate::cli::view::case(
                &serde_json::json!(r.attempts),
                case.trace.final_output.as_deref(),
                verbose,
            );
        }

        if case.metrics.runs_attempted > 1 {
            let mut stat_parts = Vec::new();
            if let Some(stddev) = case.metrics.latency_stddev_ms {
                stat_parts.push(format!("latency σ={}", fmt_duration(stddev)));
            }
            if let Some(stddev) = case.metrics.effectiveness_stddev {
                stat_parts.push(format!("effectiveness σ={stddev:.3}"));
            }
            if !stat_parts.is_empty() {
                println!(
                    "  {}",
                    style(format!("stats: {}", stat_parts.join(", "))).dim()
                );
            }
        }
    }
    if not_tested > 0 && !verbose {
        println!(
            "    {}  {} case(s) not tested (filtered out or not reached; -v to list)",
            style("\u{23ed}").yellow(),
            not_tested
        );
    }

    let s = &run.summary;
    let passed = s.passed;
    let total = s.total;
    let failed = s.failed;
    let errored = s.errored;
    let held = s.needs_human_review;

    println!();
    println!("  ──────────────────────────────────────────────────────");
    if failed > 0 || errored > 0 || held > 0 {
        let mut parts: Vec<String> = Vec::new();
        if failed > 0 {
            let fw = if failed == 1 { "failure" } else { "failures" };
            parts.push(format!("{} {}", failed, fw));
        }
        if errored > 0 {
            let ew = if errored == 1 { "error" } else { "errors" };
            parts.push(format!("{} {}", errored, ew));
        }
        if held > 0 {
            parts.push(format!("{held} held for human review"));
        }
        println!(
            "  Results   {} / {} passed   {}",
            passed,
            total,
            parts.join("   ")
        );
    } else {
        println!("  Results   {} / {} passed", passed, total);
    }

    if let Some(mean) = s.mean_effectiveness_score.filter(|_| held == 0) {
        println!(
            "  Effectiveness score  {}  {}",
            Layout::decimal(mean).unwrap_or_else(|| "Unavailable".into()),
            style("(weighted mean of rubric pass rates)").dim()
        );
    }

    if let (Some(p50), Some(p95), Some(p99)) =
        (s.latency_p50_ms, s.latency_p95_ms, s.latency_p99_ms)
    {
        println!(
            "  Latency p50/p95/p99  {} / {} / {}",
            fmt_duration(p50),
            fmt_duration(p95),
            fmt_duration(p99)
        );
    }

    if s.tokens_in.is_some() || s.tokens_out.is_some() {
        let ti = s.tokens_in.unwrap_or(0);
        let to = s.tokens_out.unwrap_or(0);
        println!();
        println!("  {}", style("Tokens").bold());
        println!(
            "    gen   {} in · {} out",
            style(fmt_tokens(s.tokens_in)).cyan(),
            style(fmt_tokens(s.tokens_out)).cyan(),
        );
        if s.judge_tokens_in.is_some() {
            println!(
                "    judge {} in · {} out",
                style(fmt_tokens(s.judge_tokens_in)).cyan(),
                style(fmt_tokens(s.judge_tokens_out)).cyan(),
            );
        }
        let total = ti + to + s.judge_tokens_in.unwrap_or(0) + s.judge_tokens_out.unwrap_or(0);
        println!("    total {}", style(fmt_tokens(Some(total))).cyan().bold());
        if let Some(cost) = s.total_cost_usd {
            println!(
                "    cost  {}",
                style(format!("${:.4}", cost)).yellow().bold()
            );
        }
        if let Some(m) = s.mean_tokens_per_judged_case {
            println!(
                "    avg   {} per judged case",
                style(fmt_tokens(Some(m))).dim()
            );
        }
    }

    if verbose
        && !run
            .cases
            .iter()
            .filter_map(|c| c.metrics.rotations_v1.as_ref())
            .flat_map(|r| &r.attempts)
            .any(|a| a.diagnostics.as_ref().is_some_and(|d| d.response.is_some()))
    {
        println!("  No individual replies in this report.");
        if run
            .cases
            .iter()
            .filter_map(|c| c.metrics.rotations_v1.as_ref())
            .flat_map(|r| &r.attempts)
            .any(|a| a.diagnostics.is_some())
        {
            println!("  See the recorded checks and response variants above.");
        }
        println!("  To retain replies locally next time, run agc carousel --capture-responses.");
    }
    if run.cases.iter().any(|case| {
        case.metrics
            .rotations_v1
            .iter()
            .flat_map(|r| &r.attempts)
            .any(|a| {
                a.diagnostics
                    .as_ref()
                    .is_some_and(|d| d.output_passed.is_some())
            })
    }) {
        println!("  {}", crate::cli::view::OUTPUT_SCOPE);
    }
    if run
        .cases
        .iter()
        .flat_map(|case| &case.metrics.rotations_v1)
        .flat_map(|r| &r.attempts)
        .any(|a| {
            !a.observed_calls.is_empty()
                || a.diagnostics
                    .as_ref()
                    .is_some_and(|d| d.required_tools_passed.is_some())
        })
    {
        println!("  {}", crate::cli::view::TOOL_SCOPE);
    }
    let issues = failed + s.errored + s.timed_out + s.flaky + held;
    if issues == 0 && passed == total && total > 0 {
        println!("  {}", style("Evaluation passed").green());
    } else {
        println!("  {}", style("Review failed or incomplete checks").red());
    }

    let id = run.id.0.as_str();
    println!("  Run  {}", safe(id));

    println!("  ──────────────────────────────────────────────────────");
}

// Match aggregation's historical population without re-rounding the stored float.
fn case_rate(run: &Run) -> String {
    let s = &run.summary;
    let eligible = s.total.saturating_sub(s.flaky).saturating_sub(s.skipped);
    Layout::stdout().rate(s.passed.into(), eligible.into())
}

/// Quiet / condensed output: banner + pass-rate line + optional provider errors.
pub fn print_terminal_summary(run: &Run) {
    if let Some(summary) = &run.summary.outcomes {
        println!("{}", summary.display(run.summary.total));
    }
    let skill = safe(&header_skill_label(run));
    println!(
        "🎠 AgentCarousel v{} · {} · {}",
        run.agentcarousel_version,
        skill,
        count(run.summary.total as usize, "case", "cases")
    );
    println!(
        "{} {} (pass rate {})",
        style("Run").bold(),
        count(run.summary.total as usize, "case", "cases"),
        case_rate(run)
    );
    if run.summary.failed > 0 || run.summary.errored > 0 || run.summary.timed_out > 0 {
        println!(
            "{} failed, {} errored, {} timed out",
            style(run.summary.failed).red(),
            style(run.summary.errored).red(),
            style(run.summary.timed_out).red()
        );
    }
    if run.summary.needs_human_review > 0 {
        println!(
            "{} held for human review",
            style(run.summary.needs_human_review).yellow()
        );
    }
    if let Some(error_line) = format_provider_errors(&run.summary.provider_errors) {
        println!("{}", style(error_line).yellow());
    }

    if run.summary.tokens_in.is_some() || run.summary.tokens_out.is_some() {
        let ti = run.summary.tokens_in.unwrap_or(0);
        let to = run.summary.tokens_out.unwrap_or(0);
        let total = ti + to;
        let mut parts = vec![
            format!("total={}", total),
            format!("in={}", ti),
            format!("out={}", to),
        ];
        if let Some(m) = run.summary.mean_tokens_per_judged_case {
            parts.push(format!("avg_per_judged={}", m));
        }
        println!(
            "{}",
            style(format!("🪙  tokens: {}", parts.join(", "))).dim()
        );
    }
}

fn format_provider_errors(errors: &crate::core::ProviderErrorMetrics) -> Option<String> {
    let mut parts = Vec::new();
    if errors.status_429 > 0 {
        parts.push(format!("429={}", errors.status_429));
    }
    if errors.status_500 > 0 {
        parts.push(format!("500={}", errors.status_500));
    }
    if errors.status_503 > 0 {
        parts.push(format!("503={}", errors.status_503));
    }
    if errors.status_504 > 0 {
        parts.push(format!("504={}", errors.status_504));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("provider errors: {}", parts.join(", ")))
    }
}

fn print_rotation_summary(run: &Run) {
    if let Some(id) = &run.summary.integration {
        println!(
            "Framework {} · target {} · model {}",
            id.framework,
            id.target,
            run.summary.generator_model.as_deref().unwrap_or("unknown")
        );
    }
    let mut passed = 0;
    let mut attempted = 0;
    for case in &run.cases {
        let Some(r) = &case.metrics.rotations_v1 else {
            continue;
        };
        let n = r.attempts.len();
        if n == 0 {
            continue;
        }
        let p = r.count(CaseStatus::Passed);
        passed += p;
        attempted += n;
    }
    if attempted > 0 {
        println!(
            "Case pass rate {} (excludes flaky and skipped cases)\nRecorded attempts passed {}",
            case_rate(run),
            Layout::stdout().rate(passed as u64, attempted as u64)
        );
    }
}

fn print_attempts(r: &crate::core::Rotations) {
    let n = r.attempts.len();
    let p = r.count(CaseStatus::Passed);
    let mut summary = vec![format!(
        "{} passed",
        Layout::stdout().rate(p as u64, n as u64)
    )];
    if r.variable() {
        summary.push("variable".to_string());
    }
    for (status, label) in [
        (CaseStatus::Failed, "failed"),
        (CaseStatus::Error, "execution errors"),
        (CaseStatus::TimedOut, "timed out"),
        (CaseStatus::NeedsHumanReview, "pending review"),
    ] {
        let count = r.count(status);
        if count > 0 {
            summary.push(format!("{count} {label}"));
        }
    }
    println!("    {}", summary.join(" · "));
    let mut observed = std::collections::BTreeMap::new();
    let mut simulated = 0;
    for attempt in &r.attempts {
        for name in &attempt.observed_calls {
            *observed.entry(name).or_insert(0usize) += 1;
        }
        simulated += attempt.simulated_results;
    }
    if !observed.is_empty() || !r.required.is_empty() || !r.forbidden.is_empty() || simulated > 0 {
        println!("    Required {:?} · forbidden {:?} · observed calls {observed:?} · {simulated} simulated results", r.required, r.forbidden);
        // Counts alone hide a premature call followed by a valid pair.
        let mut shown = std::collections::BTreeSet::new();
        for attempt in &r.attempts {
            let calls = &attempt.observed_calls;
            if calls.len() < 2 || !shown.insert(calls) {
                continue;
            }
            if shown.len() > 3 {
                println!(
                    "    More call orders recorded. See observed_calls for each attempt in JSON."
                );
                break;
            }
            println!("    Observed call order  {calls:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanize_extracts_gemini_error_message() {
        let raw = r#"live generation failed: gemini generation failed (400 Bad Request): {
  "error": {
    "code": 400,
    "message": "API key not valid. Please pass a valid API key.",
    "status": "INVALID_ARGUMENT"
  }
}"#;
        let h = humanize_error_line(raw);
        assert!(h.contains("API key not valid"));
        assert!(!h.contains("\"error\""));
    }

    #[test]
    fn humanize_pure_json_error_object() {
        let raw = r#"{"error":{"message":"Rate limited"}}"#;
        assert_eq!(humanize_error_line(raw), "Rate limited");
    }

    #[test]
    fn humanize_fallback_truncates_long_plain_text() {
        let raw = "x".repeat(400);
        let h = humanize_error_line(&raw);
        assert!(h.ends_with('…'));
        assert!(h.chars().count() <= HUMAN_ERROR_MAX + 1);
    }

    #[test]
    fn truncate_human_collapses_whitespace() {
        assert_eq!(truncate_human("  hello   world  ", 100), "hello world");
    }

    #[test]
    fn judge_overall_summary_omits_placeholder() {
        assert_eq!(
            judge_overall_summary_line(Some("judge completed without rationale")),
            None
        );
        assert_eq!(
            judge_overall_summary_line(Some("Missing registry URL in stub.")),
            Some("Missing registry URL in stub.".to_string())
        );
    }
}
