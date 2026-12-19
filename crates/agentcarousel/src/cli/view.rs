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
pub fn heading(name: &str) {
    let sep = if std::env::var("LANG").is_ok_and(|v| v == "C" || v == "POSIX") {
        ">"
    } else {
        "›"
    };
    eprintln!(
        "{}",
        style(format!("AgentCarousel  {sep}  {name}")).cyan().bold()
    )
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

pub fn totals(cases: &Value) -> Value {
    let mut totals = json!({});
    let mut failures = BTreeMap::<&str, usize>::new();
    let mut failed = 0;
    for (key, label) in [
        ("decision_passed", "Correct decisions"),
        ("output_passed", "Output compliant"),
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
            let ok = match key {
                "overall" => Some(a["status"] == "passed"),
                "execution" => Some(!matches!(a["status"].as_str(), Some("timed_out" | "error"))),
                _ => d[key].as_bool(),
            };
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
    totals["failed_attempts"] = json!(failed);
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
    if let Some(message) = diagnosis(current) {
        println!("{}", style(wrap(&message, width)).yellow());
    }
    for label in [
        "Attempts passed",
        "Correct decisions",
        "Output compliant",
        "Completed executions",
    ] {
        let ratio = |m: &Value| Some((m[label]["passed"].as_u64()?, m[label]["total"].as_u64()?));
        if let Some((p, n)) = ratio(current) {
            let mut value = format!("{p}/{n} ({:.1}%)", 100. * p as f64 / n as f64);
            if let Some((a, b)) = ratio(previous) {
                value += &format!(
                    "  previously {a}/{b} ({:+.1} pp)",
                    100. * (p as f64 / n as f64 - a as f64 / b as f64)
                )
            }
            let line = style(field(label, &value, width));
            println!("{}", if p == n { line.green() } else { line.red() })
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
            if current[key]["varying"].as_u64().unwrap_or(0) > 0 {
                line.yellow()
            } else {
                line
            }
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
pub fn case(attempts: &Value, reply: Option<&str>, verbose: bool) {
    let Some(rows) = attempts.as_array() else {
        return;
    };
    let width = Term::stdout().size().1 as usize;
    let mut variants = BTreeMap::new();
    let metrics = variation(rows);
    let mut counts = [(0, 0); 2];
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
        for (j, k) in ["decision_passed", "output_passed"].iter().enumerate() {
            if let Some(ok) = d[k].as_bool() {
                counts[j].0 += usize::from(ok);
                counts[j].1 += 1
            }
        }
        if verbose {
            println!(
                "    Attempt {}  {}  decision {}  output {}  variant {}  checks {}  failures {}",
                i + 1,
                a["status"],
                d["decision"],
                d["output_passed"],
                d["variant"],
                d["assertions"],
                d["failures"]
            );
            if let Some(s) = d["response"].as_str() {
                println!("      Reply  {s:?}")
            }
        }
    }
    for (label, (p, n)) in ["Correct decisions", "Output compliant"]
        .into_iter()
        .zip(counts)
    {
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
    if let Some(d) = rows
        .iter()
        .map(|a| &a["diagnostics"])
        .find(|d| d["decision_passed"] == false)
    {
        let observed = d["decision"]
            .as_str()
            .map(safe)
            .unwrap_or_else(|| "No single recognized label".into());
        println!(
            "{}",
            pair(
                &format!("    Expected decision  {}", d["expected_decision"]),
                &format!("Observed  {observed}"),
                width
            )
        );
        println!(
            "{}",
            wrap("    Check the decision rule against this input.", width)
        );
    }
    if let Some(d) = rows
        .iter()
        .map(|a| &a["diagnostics"])
        .find(|d| d["output_passed"] == false)
    {
        if let Some(expected) = d["expected_output"].as_str() {
            println!("    Expected  {expected:?}");
            if let Some(s) = reply {
                println!(
                    "{}",
                    pair("    Representative reply", &format!("{s:?}"), width)
                )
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
