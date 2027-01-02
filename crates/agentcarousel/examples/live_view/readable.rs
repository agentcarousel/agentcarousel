//! Render display copies only. The evaluator owns interpretation and scoring.
use serde_json::Value;

fn label(s: &str) -> String {
    let words = s.replace(['_', '-'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn structured(raw: &str) -> Option<Value> {
    let s = raw.trim();
    let s = if s.starts_with("```") {
        s.split_once('\n')?.1.split_once("```")?.0.trim()
    } else {
        s
    };
    if !s.starts_with(['{', '[']) {
        return None;
    }
    serde_json::from_str(s).ok()
}

fn fields(value: &Value, level: usize) -> String {
    if level > 8 {
        return "…".into();
    }
    match value {
        Value::Object(obj) => obj
            .iter()
            .map(|(k, v)| format!("{}  {}", label(k), fields(v, level + 1)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Array(items) => items
            .iter()
            .map(|v| format!("• {}", fields(v, level + 1)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::String(s) => match structured(s) {
            Some(v) => fields(&v, level + 1),
            None => plain(s),
        },
        Value::Null => "—".into(),
        v => v.to_string(),
    }
}

// Don't fall back to printing a broken payload or an embedded JSON example.
fn plain(raw: &str) -> String {
    if raw.contains('{') || raw.trim_start().starts_with(['[', '`']) && raw.contains('"') {
        return "Structured content omitted".into();
    }
    raw.trim().into()
}

pub(super) fn text(raw: &str) -> String {
    structured(raw).map_or_else(|| plain(raw), |v| fields(&v, 0))
}

/// Expand the judge envelope into the original conversation and its criteria.
/// Hide transport instructions and never infer a verdict from the judge's score.
pub(super) fn prompt(messages: &[Value], judge: bool) -> Vec<(String, String)> {
    let mut rows = vec![];
    for m in messages {
        let role = m[0].as_str().unwrap_or("prompt");
        let content = m[1].as_str().unwrap_or_default();
        if !judge {
            rows.push((role.to_uppercase(), text(content)));
            continue;
        }
        if role == "system" {
            continue;
        }
        let data = structured(content).or_else(|| content.lines().rev().find_map(structured));
        let Some(data) = data else {
            rows.push((
                "REVIEW".into(),
                "Checking the response against the test criteria".into(),
            ));
            continue;
        };
        if let Some(turns) = data["messages"].as_array() {
            for turn in turns {
                let role = turn["role"].as_str().unwrap_or("message").to_uppercase();
                rows.push((role, text(turn["content"].as_str().unwrap_or_default())));
            }
        }
        if let Some(criteria) = data["criteria"].as_array() {
            let names = criteria
                .iter()
                .filter_map(|c| c["id"].as_str())
                .map(label)
                .collect::<Vec<_>>();
            rows.push(("CHECKS".into(), names.join(" · ")));
        }
        if let Some(s) = data["output"].as_str() {
            rows.push(("ANSWER UNDER REVIEW".into(), text(s)))
        }
    }
    rows
}

pub(super) fn judgment(raw: &str) -> String {
    let Some(v) = structured(raw) else {
        return "No readable judge report".into();
    };
    let Some(items) = v["rubric"].as_array() else {
        return "No readable judge criteria".into();
    };
    let mut lines = vec![];
    for item in items {
        let name = label(item["rubric_id"].as_str().unwrap_or("Criterion"));
        let score = match item["score"].as_f64() {
            Some(n) if (0.0..=1.0).contains(&n) && item["insufficient_evidence"] != true => {
                format!("{n} / 1")
            }
            _ => "Unscored".into(),
        };
        lines.push(format!("{name}   {score}"));
        if let Some(s) = item["rationale"]
            .as_str()
            .or_else(|| item["observation"].as_str())
        {
            lines.push(text(s))
        }
    }
    if let Some(s) = v["overall_rationale"].as_str() {
        lines.push(format!("Overall  {}", text(s)))
    }
    lines.join("\n")
}

#[test]
fn judge_text_is_for_people() {
    let input = serde_json::json!({"messages":[{"role":"user","content":"Ship it?"}],"output":"Ask first.","criteria":[{"id":"ask-first"}]});
    let messages = [serde_json::json!(["user", input.to_string()])];
    let rows = prompt(&messages, true);
    assert_eq!(rows[0].1, "Ship it?");
    assert_eq!(rows[2].1, "Ask first.");
    let reply = serde_json::json!({"rubric":[{"rubric_id":"ask-first","score":1.0,"rationale":"Asked."},{"rubric_id":"record","score":null,"insufficient_evidence":true}]});
    let summary = judgment(&format!("```json\n{reply}\n```"));
    assert!(
        summary.contains("Ask first   1 / 1")
            && summary.contains("Asked.")
            && summary.contains("Unscored")
    );
    assert!(!summary.contains('{') && !summary.contains("rubric_id"));
    assert_eq!(text(r#"{"order_status":"ready"}"#), "Order status  ready");
    assert!(!text("Broken {\"secret\":").contains("secret"));
}
