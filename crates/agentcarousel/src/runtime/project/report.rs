//! One data model for terminal, JSON, HTML and history.
use super::{
    attempt::Attempt,
    command::*,
    review::{load, write_bytes, Store},
    run::Record,
};
use crate::runtime::observations::*;
use serde_json::{json, Value};
use std::fmt::Write;
use std::path::Path;

pub(super) fn rotation(a: &Attempt) -> Value {
    let mut classes = json!({});
    let mut calls = vec![];
    let mut selection = None;
    let mut selecting = false;
    let mut final_answer = None;
    for key in [
        "catalog",
        "selection",
        "skill_loading",
        "instructions",
        "model",
        "request",
        "result",
        "outcome",
        "final_response",
    ] {
        let excluded =
            a.id.mode == Mode::Instructions && matches!(key, "request" | "result" | "outcome");
        classes[key] = json!(if excluded {
            EvidenceClass::NotTested
        } else {
            EvidenceClass::Unobserved
        });
    }
    for row in &a.observations {
        let key = match &row.event {
            Event::CatalogSupplied { .. } => {
                selecting = true;
                "catalog"
            }
            Event::SkillSelection { choice } => {
                selection = Some(choice);
                "selection"
            }
            Event::SkillLoaded { .. } => "skill_loading",
            Event::InstructionsSupplied { .. } => "instructions",
            Event::Requested { request } => match &request.action {
                Action::Tool { .. } => {
                    calls.push(request);
                    "request"
                }
                _ => continue,
            },
            Event::Returned { request, .. } => match &request.action {
                Action::Tool { .. } => "result",
                Action::Model { .. } if selecting => {
                    selecting = false;
                    "selector_model"
                }
                Action::Model { .. } => "model",
            },
            Event::OutcomeChecked { .. } => "outcome",
            Event::FinalResponse { text } => {
                final_answer = Some(text);
                "final_response"
            }
            _ => continue,
        };
        classes[key] = json!(row.class);
    }
    json!({"mode":a.id.mode,"case":a.id.case_id,"rotation":a.id.attempt,"invocation":a.id.invocation_id,
        "exit":a.verdict.code,"failures":a.verdict.failures,"gaps":a.verdict.gaps,"evidence":classes,
        "selection":selection,"requests":calls,"response":final_answer,"usage":a.usage})
}

pub(super) fn view(r: &Record) -> Value {
    let mut result = json!(r.summary);
    result["run"] = json!(r.run.id);
    result["version"] = json!(r.run.version);
    result["digest"] = json!(r.digest);
    result["model"] = json!(r.run.config.model);
    result["runtime"] = json!(r.run.config.runtime);
    result["rotations"] = json!(r.run.attempts.iter().map(rotation).collect::<Vec<_>>());
    result
}
// Mask only the runtime's connection metadata. Changing a case, a tool
// argument or the original request would misrepresent what is approved.
pub(super) fn hide_local_details(v: &mut Value) {
    if let Some(history) = v.get_mut("history").and_then(Value::as_array_mut) {
        for run in history {
            hide_local_details(run);
        }
    }
    if let Some(review) = v.get_mut("review") {
        if let Some(obj) = review.as_object_mut() {
            obj.remove("plan");
        }
        hide_local_details(review);
    }
    if let Some(installed) = v.get_mut("installed").and_then(Value::as_array_mut) {
        for pin in installed {
            mask_pin(pin);
        }
    }
    if let Some(pin) = v.get_mut("model") {
        mask_pin(pin);
    }
    if v["body"]["model"].is_string() {
        v["body"]["model"] = json!("<configured model>");
    }
    for (field, label) in [("destination", "model"), ("agent", "agent")] {
        if v[field].is_string() {
            v[field] = json!(format!("<{label} endpoint>"));
        }
    }
}

fn mask_pin(pin: &mut Value) {
    if pin.is_object() {
        pin["id"] = json!("<configured model>");
        pin["digest"] = json!("<hidden>");
    }
}

pub(super) fn label(n: &Value) -> &'static str {
    match n.as_i64() {
        Some(0) => "PASS",
        Some(1) => "FAIL",
        Some(2) => "INVALID",
        Some(3) => "SETUP REQUIRED",
        Some(4) => "ERROR",
        Some(5) => "UNAVAILABLE",
        Some(6) => "REVIEW REQUIRED",
        _ => "UNKNOWN",
    }
}
pub(super) fn safe(v: &Value) -> String {
    match v.as_str() {
        Some(s) => crate::cli::view::safe(s),
        None => crate::cli::view::safe(&v.to_string()),
    }
}
/// Use the stored attempt population, never infer missing checks or change the record.
pub(super) fn passed_rate(ui: crate::cli::view::Layout, row: &Value) -> String {
    match (row["passed"].as_u64(), row["attempts"].as_u64()) {
        (Some(p), Some(n)) => ui.rate(p, n),
        _ => "Unavailable".into(),
    }
}
pub(super) fn text(v: &Value) -> String {
    if let Some(history) = v["history"].as_array() {
        return history.iter().map(text).collect::<Vec<_>>().join("\n");
    }
    if !v["rotations"].is_array() {
        if v["reliability"].is_object() {
            return crate::cli::results::render(
                &v["reliability"],
                crate::cli::view::Layout::plain(80),
            );
        }
        return serde_json::to_string_pretty(v).unwrap_or_default();
    }
    let ui = crate::cli::view::Layout::plain(80);
    let mut s = format!(
        "AgentCarousel {}    {}    {} checks passed\nRun {}    {}\n",
        safe(&v["version"]),
        label(&v["exit"]),
        passed_rate(ui, v),
        safe(&v["run"]),
        safe(&v["runtime"])
    );
    if v["reliability"].is_object() {
        let _ = writeln!(s, "{}", crate::cli::results::render(&v["reliability"], ui));
    }
    if v["provisional"] == true {
        s.push_str("Provisional results. Review pending decisions before using this run.\n")
    }
    for m in v["modes"].as_array().into_iter().flatten() {
        let _ = writeln!(
            s,
            "\n{}    {}    {}    baseline {}",
            safe(&m["mode"]),
            passed_rate(ui, m),
            label(&m["exit"]),
            safe(&m["comparison"])
        );
        if let Some(reason) = m["blocked"].as_str() {
            let _ = writeln!(s, "  {}", crate::cli::view::safe(reason));
        }
        if m["changed"].as_array().is_some_and(|a| !a.is_empty()) {
            let _ = writeln!(s, "  Changed attempts {}", m["changed"]);
        }
        for a in v["rotations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|a| a["mode"] == m["mode"])
        {
            let _ = writeln!(
                s,
                "  {} #{}    {}    {}",
                safe(&a["case"]),
                a["rotation"],
                label(&a["exit"]),
                safe(&a["invocation"])
            );
            for message in ["failures", "gaps"]
                .iter()
                .flat_map(|key| a[*key].as_array().into_iter().flatten())
            {
                let _ = writeln!(s, "    {}", safe(message));
            }
            let _ = writeln!(
                s,
                "    Selected {}    Calls {}",
                safe(&a["selection"]),
                safe(&a["requests"])
            );
            let _ = writeln!(s, "    Evidence {}", safe(&a["evidence"]));
            let _ = writeln!(s, "    Response {}", safe(&a["response"]));
        }
    }
    let _ = writeln!(
        s,
        "\nEvidence digest {}\nDecision {} (exit {})",
        safe(&v["digest"]),
        label(&v["exit"]),
        v["exit"]
    );
    s
}
fn html(v: &Value) -> String {
    let content = text(v)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;");
    format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>AgentCarousel results</title><style>body{{margin:3% auto;max-width:78rem;padding:1rem;color:#183448;background:#f6f9fc}}pre{{white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.55}}pre::first-line{{font-size:1.3rem;font-weight:bold}}</style><body><pre>{content}</pre></body></html>"#
    )
}
pub(super) fn save_html(path: &Path, v: &Value) -> ResultCode<()> {
    write_bytes(path, html(v).as_bytes()).map_err(error(4))
}
pub(super) fn history(store: &Store) -> Answer {
    let mut history = vec![];
    for entry in std::fs::read_dir(store.state.join("history"))
        .map_err(|_| (4, "cannot read history".to_owned()))?
    {
        let path = entry
            .map_err(|_| (4, "invalid history entry".to_owned()))?
            .path();
        if path.extension().is_some_and(|s| s == "json") {
            let record: Record = load(&path).map_err(error(4))?;
            record.check().map_err(error(4))?;
            if path.file_stem().and_then(|s| s.to_str()) != Some(record.run.id.as_str()) {
                return Err((4, "misnamed history record".into()));
            }
            history.push(view(&record));
        }
    }
    history.sort_by(|a, b| b["run"].as_str().cmp(&a["run"].as_str()));
    Ok((0, json!({"history":history})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_details_stay_out_of_previews_and_history() {
        let pin = json!({"id":"private-name","digest":"private-pin"});
        let mut data = json!({
            "installed":[pin], "history":[{"model":pin}],
            "review":{"destination":"private-url","agent":"private-service","model":pin},
            "body":{"model":"private-name","messages":[{"content":"Hello"}]},
            "sha256":"approval"
        });
        hide_local_details(&mut data);
        assert!(!data.to_string().contains("private-"));
        assert_eq!(data["body"]["messages"][0]["content"], "Hello");
        assert_eq!(data["sha256"], "approval");
    }
    #[test]
    fn a_catalog_exchange_does_not_reveal_an_app_model() {
        use super::super::score::Verdict;
        use crate::core::{CaseId, RunId};
        use std::num::NonZeroU32;
        let id = AttemptIdentity {
            run_id: RunId("r".into()),
            case_id: CaseId("greet".into()),
            attempt: NonZeroU32::MIN,
            invocation_id: "i".into(),
            mode: Mode::Simulated,
            model: ModelIdentity::Unavailable,
            runtime: RuntimeIdentity {
                name: "http".into(),
                digest: "fixture".into(),
                sandbox_plan: None,
            },
        };
        let event = Event::Returned {
            request: Request {
                id: RequestId("model/1".into()),
                action: Action::Model {
                    input_sha256: "input".into(),
                },
            },
            result: Response::Model {
                output_sha256: "output".into(),
            },
            tool_output: None,
        };
        let observations = [
            Event::CatalogSupplied { skills: vec![] },
            event,
            Event::FinalResponse {
                text: "claimed success".into(),
            },
        ]
        .into_iter()
        .enumerate()
        .map(|(i, event)| Observation {
            attempt: id.clone(),
            turn: NonZeroU32::MIN,
            sequence: NonZeroU32::new(i as u32 + 1).unwrap(),
            source: Source::Runtime,
            class: EvidenceClass::Observed,
            event,
        })
        .collect();
        let a = Attempt {
            id,
            observations,
            exchanges: vec![],
            usage: vec![],
            verdict: Verdict {
                code: 6,
                failures: vec![],
                gaps: vec![],
                behavior: "fixture".into(),
            },
        };
        let report = rotation(&a);
        assert_eq!(report["evidence"]["selector_model"], "observed");
        assert_eq!(report["evidence"]["model"], "unobserved");
        assert_eq!(report["evidence"]["request"], "unobserved");
    }
    #[test]
    fn escape_agent_text_in_terminal_and_static_html() {
        let data = json!({"passed":1999,"attempts":2000,"rotations":[{"mode":"real","response":"<script>\u{1b}[1m & \"example\"","exit":1}],"modes":[{"mode":"real","exit":1}],"exit":1});
        assert!(!text(&data).contains('\u{1b}'));
        let page = html(&data);
        assert!(page.contains("&lt;script&gt;") && page.contains("&amp;") && page.contains("FAIL"));
        assert!(!page.contains("<script>"));
        assert!(page.contains("1999/2000 [&lt;100%]"));
    }
}
