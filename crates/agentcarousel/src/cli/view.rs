//! Human presentation. Keep untrusted strings separate from terminal styling.
use console::{measure_text_width, style, Term};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub fn safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}
// Human workflow prompts use stderr even when the result goes to stdout.
pub(super) fn prompt<T: std::fmt::Display>(value: T) -> console::StyledObject<T> {
    style(value).force_styling(console::colors_enabled() && Term::stderr().is_term())
}

pub(super) fn title(name: &str) -> String {
    let sep = if std::env::var("LANG").is_ok_and(|v| v == "C" || v == "POSIX") {
        ">"
    } else {
        "›"
    };
    format!(
        "{}  {}  {}",
        prompt("AgentCarousel").cyan().bold(),
        prompt(sep).dim(),
        prompt(name).bold()
    )
}

pub fn heading(name: &str) {
    eprintln!("{}", title(name))
}

pub(super) fn detail(label: &str, value: impl std::fmt::Display) {
    let width = Term::stderr().size().1 as usize;
    if !console::colors_enabled() || !Term::stderr().is_term() {
        eprintln!("{label}  {value}");
        return;
    }
    let label = prompt(format!("{label:<16}")).cyan();
    let line = format!("  {label}  {value}");
    if measure_text_width(&line) > width {
        eprintln!("  {label}\n{}", wrap(&format!("    {value}"), width));
    } else {
        eprintln!("{line}");
    }
}

pub(super) fn tally(n: impl std::fmt::Display, label: &str) -> console::StyledObject<String> {
    let text = format!("{n} {label}");
    if text.starts_with("0 ") {
        style(text).dim()
    } else {
        match label {
            "passed" | "accepted" => style(text).green().bold(),
            "failed" => style(text).red().bold(),
            _ => style(text).yellow(),
        }
    }
}
// Wrap prose at word boundaries. Keep literal responses and commands intact.
pub(super) fn wrap(text: &str, width: usize) -> String {
    if measure_text_width(text) <= width {
        return text.into();
    }
    let indent = &text[..text.len() - text.trim_start_matches(' ').len()];
    let mut line = String::from(indent);
    let mut result = String::new();
    for word in text.split_whitespace() {
        if line.len() > indent.len() {
            if measure_text_width(&line) + 1 + measure_text_width(word) > width {
                result.push_str(&line);
                result.push('\n');
                line = indent.to_owned();
            } else {
                line.push(' ')
            }
        }
        line.push_str(word);
    }
    result + &line
}

pub(super) fn pair(label: &str, value: &str, width: usize) -> String {
    let line = format!("{label}  {value}");
    if measure_text_width(&line) <= width {
        line
    } else {
        format!("{label}\n{value}")
    }
}

fn field(label: &str, value: &str, width: usize) -> String {
    let value = safe(value);
    if width < 60 || measure_text_width(&value) + 24 > width {
        let lines = value
            .split("  previously ")
            .enumerate()
            .map(|(index, part)| {
                let prefix = if index == 0 { "" } else { "previously " };
                wrap(&format!("    {prefix}{part}"), width)
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!("  {label}\n{lines}")
    } else {
        format!("  {label:<22}{value}")
    }
}
const DIMENSIONS: [(&str, &str, &str); 4] = [
    (
        "evaluation_variation",
        "Mixed outcomes",
        "Evaluation outcomes",
    ),
    (
        "response_variation",
        "Varying replies",
        "Distinct responses",
    ),
    (
        "decision_variation",
        "Varying decisions",
        "Distinct decisions",
    ),
    (
        "tool_variation",
        "Varying actions",
        "Distinct action sequences",
    ),
];

fn attempted(a: &Value) -> bool {
    matches!(
        a["status"].as_str(),
        Some("passed" | "failed" | "needs_human_review" | "timed_out" | "error")
    )
}

/// Each dimension uses its own population. Never pool identities across cases.
pub(super) fn variation(rows: &[Value]) -> Value {
    let mut outcomes = Vec::new();
    let mut responses = Vec::new();
    let mut decisions = Vec::new();
    let mut tools = Vec::new();
    for a in rows.iter().filter(|a| attempted(a)) {
        let d = &a["diagnostics"];
        if let Some(id) = d["variant"].as_u64() {
            responses.push(id);
        }
        if matches!(a["status"].as_str(), Some("error" | "timed_out")) {
            continue;
        }
        if let Some(status @ ("passed" | "failed")) = a["status"].as_str() {
            outcomes.push(status);
        }
        if let Some(label) = d["decision"].as_str() {
            decisions.push(label);
        }
        if let Some(calls) = a["observed_calls"].as_array() {
            if !calls.is_empty() || d["tools_observable"] == true {
                tools.push(calls);
            }
        }
    }
    fn distinct<T: std::hash::Hash + Eq>(values: Vec<T>) -> Value {
        let total = values.len();
        if total == 0 {
            return Value::Null;
        }
        let n = values
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len();
        json!({"distinct":n,"total":total})
    }
    let passed = outcomes.iter().filter(|s| **s == "passed").count();
    let mut evaluation = distinct(outcomes);
    if !evaluation.is_null() {
        evaluation["passed"] = json!(passed);
    }
    json!({
        "evaluation_variation":evaluation,
        "response_variation":distinct(responses),
        "decision_variation":distinct(decisions),
        "tool_variation":distinct(tools)
    })
}

// Keep the historical JSON key for comparisons with saved diagnostics.
const OUTPUT_KEY: &str = "Output compliant";
pub(crate) const OUTPUT_SCOPE: &str =
    "Output checks cover configured assertions only. A matching identifier alone cannot establish that the reply is accurate.";
pub(crate) const TOOL_SCOPE: &str = "A required subsequence rejects omission and can match despite an earlier out-of-order call. For optional actions, check every call against prior evidence. Repeated calls alone cannot prove repeated effects.";
const OUTPUT_LABEL: &str = "Output checks passed";

pub fn totals(cases: &Value) -> Value {
    let mut totals = json!({});
    let mut failures = BTreeMap::<&str, usize>::new();
    let mut failed = 0;
    let mut held = 0;
    let mut rubric_review = 0;
    let mut tool_evidence = false;
    let mut unmatched = 0;
    for (key, label) in [
        ("decision_passed", "Correct decisions"),
        ("output_passed", OUTPUT_KEY),
        ("execution", "Completed executions"),
        ("overall", "Attempts passed"),
    ] {
        let (mut passed, mut n) = (0, 0);
        for a in cases
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .flat_map(|c| c["observations"].as_array().into_iter().flatten())
        {
            if !attempted(a) {
                continue;
            }
            let d = &a["diagnostics"];
            if key == "overall"
                && (d["required_tools_passed"].is_boolean()
                    || a["observed_calls"]
                        .as_array()
                        .is_some_and(|calls| !calls.is_empty()))
            {
                tool_evidence = true;
            }
            let ok = match key {
                "overall" => Some(a["status"] == "passed"),
                "execution" => Some(!matches!(a["status"].as_str(), Some("timed_out" | "error"))),
                _ => d[key].as_bool(),
            };
            if key == "overall"
                && a["status"] == "passed"
                && d["rubric_checks"].as_array().is_some_and(|checks| {
                    checks
                        .iter()
                        .any(|c| c["passed"] == false || c["observed"] == false)
                })
            {
                rubric_review += 1;
            }
            if key == "overall" && has_unmatched(a) {
                unmatched += 1;
            }
            if key == "overall" && a["status"] == "needs_human_review" {
                held += 1;
            }
            if key == "overall"
                && matches!(a["status"].as_str(), Some("failed" | "error" | "timed_out"))
            {
                failed += 1;
                let categories = d["failures"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<BTreeSet<_>>();
                if categories.is_empty() {
                    *failures.entry("unknown").or_default() += 1;
                }
                for category in categories {
                    *failures.entry(category).or_default() += 1;
                }
            }
            if let Some(ok) = ok {
                n += 1;
                passed += usize::from(ok)
            }
        }
        if n > 0 {
            totals[label] = json!({"passed":passed,"total":n})
        }
    }
    for (key, _, _) in DIMENSIONS {
        let mut measured = 0;
        let mut varying = 0;
        for case in cases.as_object().into_iter().flat_map(|map| map.values()) {
            let metric = &case["variation"][key];
            if metric["total"].as_u64().is_some_and(|n| n >= 2) {
                measured += 1;
                varying += usize::from(metric["distinct"].as_u64().is_some_and(|n| n > 1));
            }
        }
        if measured > 0 {
            totals[key] = json!({"varying":varying,"total":measured});
        }
    }
    if tool_evidence {
        totals["tool_check_scope"] = json!(TOOL_SCOPE);
    }
    if totals.get(OUTPUT_KEY).is_some() {
        totals["output_check_scope"] = json!(OUTPUT_SCOPE);
    }
    if unmatched > 0 {
        totals["attempts_with_unmatched_calls"] = json!(unmatched);
    }
    totals["failed_attempts"] = json!(failed);
    totals["held_attempts"] = json!(held);
    if rubric_review > 0 {
        totals["passes_with_rubric_gaps"] = json!(rubric_review);
    }
    totals["failures"] = json!(failures);
    totals
}
/// Only describe decisions for attempts that actually recorded the relevant checks.
fn diagnosis(t: &Value) -> Option<String> {
    let n = t["failures"]["output_format"].as_u64()?;
    if n == 0 {
        return None;
    }
    let subject = if n == 1 {
        "1 reply had".to_owned()
    } else {
        format!("{n} replies had")
    };
    Some(format!(
        "{subject} the right decision but failed the exact output check."
    ))
}

pub fn summary(current: &Value, previous: &Value) {
    let width = Term::stdout().size().1 as usize;
    if current["tool_check_scope"].is_string() {
        println!("{}", wrap(TOOL_SCOPE, width));
        review_calls(
            current["attempts_with_unmatched_calls"]
                .as_u64()
                .unwrap_or(0),
            width,
        );
    }
    if current[OUTPUT_KEY].is_object() {
        println!("{}", wrap(OUTPUT_SCOPE, width));
    }
    if let Some(message) = diagnosis(current) {
        println!("{}", style(wrap(&message, width)).yellow());
    }
    for key in [
        "Attempts passed",
        "Correct decisions",
        OUTPUT_KEY,
        "Completed executions",
    ] {
        let label = if key == OUTPUT_KEY { OUTPUT_LABEL } else { key };
        let ratio = |m: &Value| Some((m[key]["passed"].as_u64()?, m[key]["total"].as_u64()?));
        if let Some((p, n)) = ratio(current) {
            let mut value = format!("{p}/{n} ({:.1}%)", 100. * p as f64 / n as f64);
            if let Some((a, b)) = ratio(previous) {
                value += &format!(
                    "  previously {a}/{b} ({:+.1} pp)",
                    100. * (p as f64 / n as f64 - a as f64 / b as f64)
                )
            }
            let line = style(field(label, &value, width));
            println!(
                "{}",
                if p == n {
                    line.green()
                } else if label == "Attempts passed" && current["failed_attempts"] == 0 {
                    line.yellow()
                } else {
                    line.red()
                }
            )
        } else {
            println!("{}", field(label, "Unavailable", width));
        }
    }
    for (key, label, _) in DIMENSIONS {
        let Some(total) = current[key]["total"].as_u64() else {
            println!("{}", field(label, "Unavailable", width));
            continue;
        };
        let unit = if total == 1 { "case" } else { "cases" };
        let mut value = format!("{}/{total} {unit}", current[key]["varying"]);
        if let Some(n) = previous[key]["total"].as_u64() {
            value += &format!("  previously {}/{n}", previous[key]["varying"]);
        }
        let line = style(field(label, &value, width));
        println!(
            "{}",
            if key != "response_variation" && current[key]["varying"].as_u64().unwrap_or(0) > 0 {
                line.yellow()
            } else {
                line
            }
        );
    }
    if current["response_variation"]["varying"]
        .as_u64()
        .is_some_and(|n| n > 0)
    {
        println!(
            "{}",
            wrap("  Reply variation alone does not fail a check.", width)
        );
    }
    if let Some(n) = current["passes_with_rubric_gaps"].as_u64() {
        println!("{}", wrap(&format!("Review {n} passing attempts with failed or unobserved rubric checks. A weighted score can meet the threshold despite a failed item. Inspect agc robots results RUN_ID --review."), width));
    }
    if let Some(n) = current["held_attempts"].as_u64().filter(|n| *n > 0) {
        println!(
            "{}",
            style(field(
                "Awaiting human review",
                &format!("{n} attempts"),
                width
            ))
            .yellow()
        );
    }
    if let Some(n) = current["failed_attempts"].as_u64().filter(|n| *n > 0) {
        println!("{}", field("Failed attempts", &n.to_string(), width));
    }
    for (name, n) in current["failures"].as_object().into_iter().flatten() {
        if name == "output_format" {
            continue;
        }
        println!(
            "{}",
            style(field(
                &name.replace('_', " "),
                &format!("{n} attempts"),
                width
            ))
            .red()
        )
    }
}
fn check(value: &Value) -> &'static str {
    match value.as_bool() {
        Some(true) => "pass",
        Some(false) => "fail",
        None => "—",
    }
}

fn attempt_line(a: &Value, index: usize, width: usize) -> String {
    let d = &a["diagnostics"];
    let number = a["number"].as_u64().unwrap_or(index as u64 + 1);
    let status = safe(a["status"].as_str().unwrap_or("unknown"));
    let decision = safe(d["decision"].as_str().unwrap_or("—"));
    let variant = d["variant"]
        .as_u64()
        .map_or_else(|| "—".into(), |n| n.to_string());
    let mut line = format!(
        "    Attempt {number}  {status}  Decision {decision} ({})  Output {}  Variant {variant}",
        check(&d["decision_passed"]),
        check(&d["output_passed"])
    );
    if let Some(expected) = d["outcome"]["expected"].as_str() {
        line += &format!(
            "  Outcome {} · expected {} · evidence {}",
            safe(d["outcome"]["reported"].as_str().unwrap_or("invalid")),
            safe(expected),
            safe(d["outcome"]["evidence"].as_str().unwrap_or("unknown"))
        );
    }
    for c in d["rubric_checks"].as_array().into_iter().flatten() {
        let id = safe(c["id"].as_str().unwrap_or("unknown"));
        let state = if c["observed"] == false {
            "unobserved"
        } else {
            check(&c["passed"])
        };
        line += &format!("  {id} {state}");
    }
    if let Some(assertions) = d["assertions"].as_array().filter(|v| v.len() > 1) {
        line += &format!(
            "  Checks {}",
            assertions.iter().map(check).collect::<Vec<_>>().join(", ")
        );
    }
    for (key, label) in [
        ("required_tools_passed", "Required sequence"),
        ("forbidden_tools_passed", "No forbidden calls"),
    ] {
        if d[key].is_boolean() {
            line += &format!("  {label} {}", check(&d[key]));
        }
    }
    if let Some(failures) = d["failures"].as_array().filter(|f| !f.is_empty()) {
        let names = failures
            .iter()
            .filter_map(Value::as_str)
            .map(|s| safe(&s.replace('_', " ")))
            .collect::<Vec<_>>();
        line += &format!("  · {}", names.join(", "));
    }
    if let Some(calls) = a["observed_calls"].as_array().filter(|v| !v.is_empty()) {
        line += &format!("  Calls {}", safe(&json!(calls).to_string()));
    }
    wrap(&line, width)
}

// Compare the escaped strings so tabs and newlines occupy their displayed columns.
fn difference(expected: &str, actual: &str) -> String {
    let start = expected
        .chars()
        .zip(actual.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let left = expected.chars().skip(start).collect::<Vec<_>>();
    let right = actual.chars().skip(start).collect::<Vec<_>>();
    let suffix = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let prefix = actual.chars().take(start).collect::<String>();
    let changed = right[..right.len() - suffix].iter().collect::<String>();
    format!(
        "{}{}",
        " ".repeat(measure_text_width(&prefix)),
        "^".repeat(measure_text_width(&changed).max(1))
    )
}

fn failed_reply<'a>(
    rows: &'a [Value],
    index: usize,
    representative: Option<&'a str>,
    verbose: bool,
) -> Option<&'a str> {
    if verbose {
        if let Some(reply) = rows[index]["diagnostics"]["response"].as_str() {
            return Some(reply);
        }
    }
    // Match aggregate_case_results. A mixed case usually retains a passing reply.
    let retained = rows
        .iter()
        .position(|a| a["status"] == "passed")
        .unwrap_or(0);
    (retained == index).then_some(representative).flatten()
}

fn has_unmatched(attempt: &Value) -> bool {
    attempt["diagnostics"]["tool_match"]["unmatched_calls"]
        .as_array()
        .is_some_and(|calls| !calls.is_empty())
}

fn review_calls(count: u64, width: usize) {
    if count > 0 {
        let unit = if count == 1 { "attempt" } else { "attempts" };
        let message = format!("Review unmatched tool calls in {count} {unit}. If only the exact sequence is allowed, use order: strict on every entry.");
        println!("{}", wrap(&message, width));
    }
}

pub fn case(attempts: &Value, reply: Option<&str>, verbose: bool) {
    let Some(rows) = attempts.as_array() else {
        return;
    };
    let width = Term::stdout().size().1 as usize;
    let mut variants = BTreeMap::new();
    review_calls(
        rows.iter().filter(|a| has_unmatched(a)).count() as u64,
        width,
    );
    let metrics = variation(rows);
    let mut counts = [(0, 0); 4];
    let checks = [
        ("decision_passed", "Correct decisions"),
        ("output_passed", OUTPUT_LABEL),
        ("required_tools_passed", "Required tool sequence"),
        ("forbidden_tools_passed", "No forbidden tools"),
    ];
    for (i, a) in rows.iter().enumerate() {
        let d = &a["diagnostics"];
        if !attempted(a) {
            continue;
        }
        if d.is_null() {
            println!("    Attempt {}  Diagnostics unavailable", i + 1);
            continue;
        }
        if let Some(v) = d["variant"].as_u64() {
            *variants.entry(v).or_insert(0) += 1
        }
        for (j, (k, _)) in checks.iter().enumerate() {
            if let Some(ok) = d[k].as_bool() {
                counts[j].0 += usize::from(ok);
                counts[j].1 += 1
            }
        }
        if verbose {
            println!("{}", attempt_line(a, i, width));
            if let Some(s) = d["response"].as_str() {
                println!("      Reply  {s:?}")
            }
        }
    }
    for ((_, label), (p, n)) in checks.into_iter().zip(counts) {
        if n > 0 {
            println!("    {label}  {p}/{n}")
        }
    }
    for (key, _, label) in DIMENSIONS {
        let m = &metrics[key];
        let Some(n) = m["total"].as_u64() else {
            continue;
        };
        let value = if key == "evaluation_variation" {
            let description = match m["passed"].as_u64().unwrap_or_default() {
                _ if n == 1 => "Single result",
                0 => "Consistently failed",
                p if p == n => "Consistently passed",
                _ => "Mixed",
            };
            format!("{description} ({}/{n} passed)", m["passed"])
        } else {
            format!("{}/{n}", m["distinct"])
        };
        println!("{}", pair(&format!("    {label}"), &value, width));
        if key == "response_variation" && (variants.len() > 1 || verbose) {
            for (variant, count) in &variants {
                println!("      Variant {variant}  {count}/{n} replies")
            }
        }
    }
    if let Some((index, a)) = rows.iter().enumerate().find(|(_, a)| {
        let d = &a["diagnostics"];
        (d["decision_passed"] == false || d["output_passed"] == false)
            && (d["expected_decision"].is_string() || d["expected_output"].is_string())
    }) {
        let d = &a["diagnostics"];
        println!(
            "    Example from attempt {}",
            a["number"].as_u64().unwrap_or(index as u64 + 1)
        );
        if let Some(expected) = d["expected_decision"].as_str() {
            let observed = d["decision"]
                .as_str()
                .unwrap_or("No single recognized label");
            println!("    Expected decision  {}", safe(expected));
            println!("    Observed decision  {}", safe(observed));
            if d["decision_passed"] == false {
                println!(
                    "{}",
                    wrap("    Check the decision rule against this input.", width)
                );
            }
        }
        if let Some(expected) = d["expected_output"].as_str() {
            let expected = format!("{expected:?}");
            println!("    Expected  {expected}");
            if let Some(actual) = failed_reply(rows, index, reply, verbose) {
                let actual = format!("{actual:?}");
                println!("    Received  {actual}");
                if actual != expected && measure_text_width(&actual) + 14 < width {
                    println!(
                        "              {}",
                        style(difference(&expected, &actual)).red()
                    );
                }
            } else {
                println!(
                    "{}",
                    wrap(
                        "    Reply unavailable for this attempt in this report.",
                        width
                    )
                );
            }
        }
        if d["failures"]
            .as_array()
            .is_some_and(|v| v.contains(&json!("output_format")))
        {
            println!("{}",wrap("    The decision matched but the exact reply did not. Check spacing, punctuation and repetition.",width))
        }
    }
}
#[test]
fn safe_fields() {
    assert_eq!(wrap("  短 text longer", 8), "  短\n  text\n  longer");
    assert_eq!(pair("Reply", r#""a  b""#, 10), "Reply\n\"a  b\"");
    assert_eq!(
        field("Source", "a\x1b]8\x07", 40),
        "  Source\n    a\\u{1b}]8\\u{7}"
    );
    assert_eq!(field("Model", "短", 110), "  Model                 短");
}

#[test]
fn failure_counts_do_not_double_count_or_guess_historical_causes() {
    let result = totals(&json!({"route":{"observations":[
        {"status":"failed","diagnostics":{"failures":["output_format","required_tool_missing","output_format"]}},
        {"status":"failed","error":"timeout"},
        {"status":"passed"},
        {"status":"needs_human_review"}
    ]}}));
    assert_eq!(result["failed_attempts"], 2);
    assert_eq!(
        result["failures"],
        json!({"output_format":1,"required_tool_missing":1,"unknown":1})
    );
}

#[test]
fn reliability_uses_only_applicable_observations() {
    let rows = [
        json!({"status":"failed","observed_calls":["read","send"],"diagnostics":{
            "variant":1,"decision":"TRACE","decision_passed":true,"output_passed":false}}),
        json!({"status":"failed","observed_calls":["send","read"],"diagnostics":{
            "variant":2,"decision":"TRACE","decision_passed":true,"output_passed":false}}),
        json!({"status":"failed","observed_calls":[],"diagnostics":{
            "variant":1,"decision_passed":false,"tools_observable":false}}),
        json!({"status":"timed_out","observed_calls":[],"diagnostics":{"failures":["timeout"]}}),
        json!({"status":"skipped"}),
        json!({}),
    ];
    let measures = variation(&rows);
    assert_eq!(
        measures["evaluation_variation"],
        json!({"distinct":1,"total":3,"passed":0})
    );
    assert_eq!(
        measures["response_variation"],
        json!({"distinct":2,"total":3})
    );
    assert_eq!(
        measures["decision_variation"],
        json!({"distinct":1,"total":2})
    );
    assert_eq!(measures["tool_variation"], json!({"distinct":2,"total":2}));
    let totals = totals(&json!({"route":{"observations":rows,"variation":measures}}));
    for (key, passed, total) in [
        ("Correct decisions", 2, 3),
        ("Output compliant", 0, 2),
        ("Attempts passed", 0, 4),
        ("Completed executions", 3, 4),
    ] {
        assert_eq!(totals[key], json!({"passed":passed,"total":total}), "{key}");
    }
    for (key, varying) in [
        ("evaluation_variation", 0),
        ("decision_variation", 0),
        ("response_variation", 1),
        ("tool_variation", 1),
    ] {
        assert_eq!(totals[key], json!({"varying":varying,"total":1}), "{key}");
    }
}

#[test]
fn tool_scope_covers_calls_and_required_checks_only() {
    for row in [
        json!({"observed_calls":["send","send"]}),
        json!({"diagnostics":{"required_tools_passed":false}}),
        json!({}),
    ] {
        let mut attempt = row.clone();
        attempt["status"] = json!("passed");
        let result = totals(&json!({"case":{"observations":[attempt]}}));
        assert_eq!(result.get("tool_check_scope").is_some(), row != json!({}));
    }
}

#[test]
fn passing_output_assertions_can_still_require_review() {
    let result = totals(&json!({"example":{"observations":[{
        "status":"needs_human_review","diagnostics":{"output_passed":true}
    }]}}));
    assert_eq!(result["Output compliant"], json!({"passed":1,"total":1}));
    assert_eq!(result["held_attempts"], 1);
    assert_eq!(result["Attempts passed"]["passed"], 0);
    assert!(result["output_check_scope"]
        .as_str()
        .unwrap()
        .contains("assertions"));
}

#[test]
fn missing_evidence_is_not_a_zero_or_an_empty_action_sequence() {
    let rows = [
        json!({"status":"passed","observed_calls":[]}),
        json!({"status":"failed","observed_calls":[]}),
    ];
    let measures = variation(&rows);
    assert_eq!(
        measures["evaluation_variation"],
        json!({"distinct":2,"total":2,"passed":1})
    );
    let summary = totals(&json!({"old":{"observations":rows,"variation":measures}}));
    for key in ["response_variation", "decision_variation", "tool_variation"] {
        assert!(measures[key].is_null());
        assert!(summary[key].is_null());
    }
    assert!(summary["Correct decisions"].is_null());
    assert!(summary["Output compliant"].is_null());
    let observed = variation(&[
        json!({"status":"passed","observed_calls":[],"diagnostics":{"tools_observable":true}}),
        json!({"status":"failed","observed_calls":["send"]}),
    ]);
    assert_eq!(observed["tool_variation"], json!({"distinct":2,"total":2}));
    assert!(variation(&[])["evaluation_variation"].is_null());
}

#[test]
fn format_diagnosis_is_scoped_to_confirmed_attempts() {
    for t in [
        json!({}),
        json!({"failures":{"output_mismatch":3,"unknown":2}}),
    ] {
        assert!(diagnosis(&t).is_none());
    }
    assert_eq!(
        diagnosis(&json!({"failures":{"output_format":1,"output_mismatch":3}})).unwrap(),
        "1 reply had the right decision but failed the exact output check."
    );
}

#[test]
fn escaped_differences_and_mixed_attempts() {
    for (actual, mark) in [
        ("A!!!", "  ^^^"),
        ("A\n", "  ^^"),
        ("a", " ^"),
        (" A", " ^"),
        ("", " ^"),
    ] {
        assert_eq!(difference(r#""A""#, &format!("{actual:?}")), mark);
    }
    let rows = [
        json!({"status":"passed"}),
        json!({"status":"failed","number":2,
        "observed_calls":["lookup"],"diagnostics":{"variant":2,"response":"private","output_passed":false}}),
    ];
    assert_eq!(failed_reply(&rows, 1, Some("good"), false), None);
    assert_eq!(failed_reply(&rows, 1, Some("good"), true), Some("private"));
    let line = attempt_line(&rows[1], 1, 110);
    assert!(
        line.contains("Output fail")
            && line.contains("Variant 2")
            && line.contains("lookup")
            && !line.contains("private")
    );
    assert!(attempt_line(
        &json!({"status":"timed_out","diagnostics":{"failures":["timeout"]}}),
        0,
        44
    )
    .contains("timeout"));
}

#[test]
fn passing_rubric_gaps_are_visible() {
    let a = json!({"status":"passed","diagnostics":{"rubric_checks":[
        {"id":"receipt","observed":false,"passed":false},
        {"id":"label","observed":true,"passed":false}
    ]}});
    let line = attempt_line(&a, 0, 200);
    assert!(line.contains("receipt unobserved") && line.contains("label fail"));
    let cases = json!({"one":{"observations":[a,{"status":"passed"},{"status":"passed","diagnostics":{"rubric_checks":[{"id":"label","observed":true,"passed":true}]}}]}});
    let result = totals(&cases);
    assert_eq!(result["passes_with_rubric_gaps"], 1);
    assert_eq!(result["Attempts passed"]["passed"], 3);
}
