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
    let mut measured = 0;
    let mut varying = 0;
    for case in cases.as_object().into_iter().flat_map(|map| map.values()) {
        let variants = case["observations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["diagnostics"]["variant"].as_u64())
            .collect::<Vec<_>>();
        if variants.len() > 1 {
            measured += 1;
            varying += usize::from(variants.iter().any(|v| *v != variants[0]));
        }
    }
    if measured > 0 {
        totals["response_variation"] = json!({"varying":varying,"total":measured});
    }
    totals["failed_attempts"] = json!(failed);
    totals["failures"] = json!(failures);
    totals
}
pub fn summary(current: &Value, previous: &Value) {
    let width = Term::stdout().size().1 as usize;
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
        }
    }
    if let Some(total) = current["response_variation"]["total"].as_u64() {
        let mut value = format!("{}/{total} cases", current["response_variation"]["varying"]);
        if let Some(n) = previous["response_variation"]["total"].as_u64() {
            value += &format!(
                "  previously {}/{n}",
                previous["response_variation"]["varying"]
            );
        }
        println!("{}", field("Varying replies", &value, width));
    }
    if let Some(n) = current["failed_attempts"].as_u64().filter(|n| *n > 0) {
        println!("{}", field("Failed attempts", &n.to_string(), width));
    }
    for (name, n) in current["failures"].as_object().into_iter().flatten() {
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
    let mut decisions = BTreeSet::new();
    let mut tools = BTreeSet::new();
    let mut counts = [(0, 0); 2];
    for (i, a) in rows.iter().enumerate() {
        let d = &a["diagnostics"];
        if d.is_null() {
            println!("    Diagnostics  Not recorded by this run");
            return;
        }
        if let Some(v) = d["variant"].as_u64() {
            *variants.entry(v).or_insert(0) += 1
        }
        if let Some(v) = d["decision"].as_str() {
            decisions.insert(v);
        }
        tools.insert(a["observed_calls"].to_string());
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
    if !variants.is_empty() {
        println!("    Distinct responses  {}", variants.len());
        if variants.len() > 1 || verbose {
            for (variant, count) in variants {
                println!("      Variant {variant} occurred {count} time(s)")
            }
        }
    }
    if !decisions.is_empty() {
        println!("    Distinct decisions  {}", decisions.len())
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
    if tools.len() > 1 {
        println!("    Distinct action sequences  {}", tools.len())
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
