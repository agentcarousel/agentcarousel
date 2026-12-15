//! Byte-stable, offline rendering. All dynamic text passes through escape.
use super::{Counts, Runs};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}
fn text(v: &Value) -> &str {
    v.as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("unknown")
}
fn number(v: &Value) -> String {
    v.as_u64()
        .map_or_else(|| "unknown".into(), |n| n.to_string())
}
fn row(fields: &[String]) -> String {
    let mut out = String::from("<tr>");
    for field in fields {
        out.push_str(&format!("<td>{}</td>", escape(field)))
    }
    out.push_str("</tr>");
    out
}
fn items(lines: Vec<String>, empty: &str) -> String {
    if lines.is_empty() {
        return format!("<p>{empty}</p>");
    }
    let mut out = String::from("<ul>");
    for line in lines {
        out.push_str(&format!("<li>{}</li>", escape(&line)))
    }
    out.push_str("</ul>");
    out
}

pub(super) fn render(
    index: &Value,
    runs: &Runs,
    reviewed: &BTreeMap<&str, BTreeMap<String, String>>,
    signed: bool,
) -> String {
    let summary = &index["summary"];
    let attempts = row(
        &["planned", "executed", "completed", "errors", "unexecuted"].map(|k| number(&summary[k])),
    );
    let mut cases = String::new();
    for status in [
        "passed",
        "failed",
        "error",
        "timed_out",
        "not_tested",
        "flaky",
        "needs_human_review",
    ] {
        cases.push_str(&row(&[
            status.replace('_', " "),
            number(&summary["original"][status]),
            number(&summary["reviewed"][status]),
        ]));
    }
    let mut dates = BTreeSet::new();
    let mut limits = BTreeSet::new();
    let mut groups: Vec<Vec<&str>> = Vec::new();
    for (rid, run) in runs {
        let e = &run.entry;
        dates.insert(text(&e["started_at"]).split('T').next().unwrap());
        if text(&e["finished_at"]) == "unknown" {
            limits.insert("Finish time unknown for at least one run.".to_string());
        }
        for l in e["limitations"].as_array().unwrap() {
            limits.insert(text(&l["detail"]).to_string());
        }
        if let Some(group) = groups.iter_mut().find(|g| {
            let first = &runs[g[0]].entry;
            first["subject"] == e["subject"] && first["mode"] == e["mode"]
        }) {
            group.push(rid)
        } else {
            groups.push(vec![rid])
        }
    }
    for l in index["plan"]["limitations"].as_array().unwrap() {
        limits.insert(text(&l["detail"]).to_string());
    }
    let mut configs = String::new();
    let mut consistency = Vec::new();
    for (n, ids) in groups.iter().enumerate() {
        let e = &runs[ids[0]].entry;
        let cfg = &e["subject"]["configuration"];
        let model = text(&cfg["model"]["name"]);
        let label = format!(
            "#{} · {} · {} / {} · {} · {}",
            n + 1,
            text(&e["subject"]["agent"]["id"]),
            text(&cfg["model"]["provider"]),
            model,
            text(&cfg["test_suite"]["id"]),
            text(&e["mode"])
        );
        let mut counts = Counts::new(None);
        let mut observations: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for &rid in ids {
            let r = &runs[rid];
            counts
                .record(r, &reviewed[rid])
                .expect("validated outcomes");
            for (cid, status) in &r.cases {
                if status != "not_tested" {
                    observations
                        .entry(cid)
                        .or_default()
                        .push((status, &reviewed[rid][cid]));
                }
            }
        }
        configs.push_str(&row(&[
            label,
            ids.len().to_string(),
            counts.errors.to_string(),
            counts.original.values().sum::<u64>().to_string(),
            counts.original["passed"].to_string(),
            counts.reviewed["passed"].to_string(),
            counts.reviewed["failed"].to_string(),
        ]));
        let repeated: Vec<_> = observations.values().filter(|v| v.len() > 1).collect();
        if !repeated.is_empty() && model != "unknown" {
            let original = repeated
                .iter()
                .filter(|v| v.iter().any(|pair| pair.0 != v[0].0))
                .count();
            let after = repeated
                .iter()
                .filter(|v| v.iter().any(|pair| pair.1 != v[0].1))
                .count();
            consistency.push(format!("#{} · Repeated cases {} · Varied originally {original} · Varied after review {after}",n+1,repeated.len()));
        }
    }
    let reviews = index["reviews"]["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let provenance = d["provenance"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{} / {} · {} → {} · {} · {} · Source: {}",
                text(&d["run_id"]),
                text(&d["case_id"]),
                text(&d["original"]),
                text(&d["revised"]),
                text(&d["method"]),
                text(&d["rationale"]),
                if provenance.is_empty() {
                    "unknown"
                } else {
                    &provenance
                }
            )
        })
        .collect();
    let values = [
        escape(text(&index["plan"]["scope"])),
        escape(&dates.into_iter().collect::<Vec<_>>().join(", ")),
        attempts,
        cases,
        configs,
        items(consistency, "Unknown. No comparable repeated observations."),
        items(reviews, "No decisions supplied."),
        items(
            limits.into_iter().collect(),
            "No additional limitations supplied.",
        ),
        escape(text(&index["id"])),
        if signed {
            "present, unchecked"
        } else {
            "absent"
        }
        .to_string(),
    ];
    let mut parts = include_str!("../../../schemas/assurance/carousel/0.1/report.html").split("@@");
    let mut html = parts.next().unwrap().to_string();
    for value in values {
        html.push_str(&value);
        html.push_str(parts.next().unwrap())
    }
    html
}
