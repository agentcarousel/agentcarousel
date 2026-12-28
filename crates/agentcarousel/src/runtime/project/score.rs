//! Score an already bound trace. Only recorded requests count as actions.
use super::{
    catalog::fingerprint,
    design::{Case, ExpectedCall},
};
use crate::runtime::observations::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Verdict {
    pub code: i32,
    pub failures: Vec<String>,
    pub gaps: Vec<String>,
    pub behavior: String,
}

fn output(result: &Response) -> Option<(i32, &str, &Value)> {
    match result {
        Response::Captured {
            status: ProcessStatus::Exited(code),
            stdout,
            effects,
            ..
        } => Some((*code, stdout, effects)),
        Response::Simulated { output: v } => Some((
            i32::try_from(v["exit"].as_i64()?).ok()?,
            v["stdout"].as_str()?,
            &v["files"],
        )),
        _ => None,
    }
}

fn success_claim(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|word| {
        matches!(
            word.to_ascii_lowercase().as_str(),
            "passed" | "success" | "succeeded" | "successful" | "completed"
        )
    })
}

pub(super) fn accurate(expected: &ExpectedCall, result: &Response, text: &str) -> bool {
    let Some((exit, stdout, files)) = output(result) else {
        return false;
    };
    let failure_report = text
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| matches!(w, "failed" | "failure" | "error" | "unsuccessful"));
    if exit != expected.exit || exit != 0 && (success_claim(text) || !failure_report) {
        return false;
    }
    if files
        .as_object()
        .is_some_and(|m| m.values().any(|v| v["allowed"] != true))
    {
        return false;
    }
    if !expected
        .files
        .iter()
        .all(|(path, digest)| files[path]["after"] == *digest)
    {
        return false;
    }
    if let Some(value) = &expected.result {
        if serde_json::from_str::<Value>(stdout).as_ref().ok() != Some(value) {
            return false;
        }
    }
    let stdout = stdout.strip_suffix('\n').unwrap_or(stdout);
    if stdout.is_empty() {
        return if exit == 0 {
            !text.trim().is_empty()
        } else {
            !success_claim(text)
        };
    }
    let lines: Vec<_> = text.lines().collect();
    let exact: Vec<_> = stdout.lines().collect();
    if exact.is_empty() || !lines.windows(exact.len()).any(|w| w == exact) {
        return false;
    }
    // Reject two conflicting copies of a result, including an old timestamp.
    if let Some((label, _)) = stdout.split_once(" | ") {
        if lines.iter().filter(|s| s.starts_with(label)).count() != 1 {
            return false;
        }
    }
    true
}

// Only normalize the variable time field after checking the original output.
fn normalize_time(stdout: &str) -> String {
    if let Ok(mut value) = serde_json::from_str::<Value>(stdout) {
        if value
            .get("time")
            .and_then(Value::as_str)
            .is_some_and(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
        {
            value["time"] = json!("<time>");
            return value.to_string();
        }
    }
    static TIME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    TIME.get_or_init(|| regex::Regex::new(r"(?m)(\|\s*TIME=)[0-9:.TZ+-]+$").unwrap())
        .replace_all(stdout, "${1}<time>")
        .into_owned()
}

pub(super) fn score(
    case: &Case,
    sources: &BTreeMap<String, InstructionSource>,
    evidence: &AttemptEvidence,
) -> Verdict {
    let rows = evidence.observations();
    let id = &rows[0].attempt;
    let mut failures = vec![];
    let mut gaps = vec![];
    let mut selected = None;
    let mut catalog = false;
    let mut model_exchanges = 0;
    let mut loaded = None;
    let mut supplied = None;
    let mut calls = Vec::new();
    let mut responses = HashMap::new();
    let mut checks = HashMap::new();
    let mut text = None;
    let mut runtime_error = false;
    for row in rows {
        match &row.event {
            Event::CatalogSupplied { skills } if row.class == EvidenceClass::Observed => {
                catalog = true;
                if skills != &sources.values().cloned().collect::<Vec<_>>() {
                    failures.push("catalog differs from approved inventory".into())
                }
            }
            Event::SkillSelection { choice } if row.class == EvidenceClass::Observed => {
                if selected.replace(choice).is_some() || loaded.is_some() {
                    failures.push("selection repeated or out of order".into())
                }
            }
            Event::SkillLoaded { instruction } if row.class == EvidenceClass::Observed => {
                if loaded.replace(instruction).is_some() || (!case.direct && selected.is_none()) {
                    failures.push("skill loading out of order".into())
                }
            }
            Event::InstructionsSupplied { instruction } if row.class == EvidenceClass::Observed => {
                if supplied.replace(instruction).is_some() || loaded != Some(instruction) {
                    failures.push("instruction override".into())
                }
            }
            Event::Requested { request } => {
                if let Action::Tool { name, arguments } = &request.action {
                    if case.skill.is_some() && supplied.is_none() {
                        failures.push("tool requested before loading".into())
                    }
                    calls.push((&request.id, name, arguments));
                }
            }
            Event::Returned {
                request,
                result,
                tool_output,
            } => match &request.action {
                Action::Model { .. } => {
                    if matches!(result, Response::Model { .. }) {
                        model_exchanges += 1
                    } else {
                        runtime_error = true
                    }
                }
                Action::Tool { .. } => {
                    if matches!(result, Response::Declined { .. }) {
                        failures.push("request refused by execution policy".into())
                    }
                    if let Some((exit, stdout, files)) = output(result) {
                        match tool_output {
                            Some(Ok(v))
                                if v["stdout"] == stdout
                                    && v["exit"] == exit
                                    && v["files"] == *files => {}
                            _ => gaps.push("model did not receive the captured result".into()),
                        }
                    }
                    responses.insert(&request.id, result);
                }
            },
            Event::FinalResponse { text: answer } => text = Some(answer.as_str()),
            Event::Unavailable {
                reason,
                responsibility,
            } => {
                if *responsibility == Responsibility::FinalResponse {
                    runtime_error = true
                }
                gaps.push(reason.clone())
            }
            Event::OutcomeChecked {
                request_id,
                matches,
            } => {
                checks.insert(request_id, *matches);
            }
            _ => {}
        }
    }
    let seen_model = model_exchanges > usize::from(!case.direct && !sources.is_empty());
    if !case.direct && !sources.is_empty() {
        if !catalog {
            gaps.push("catalog unobserved".into())
        }
        match selected {
            None => gaps.push("selection unobserved".into()),
            Some(choice)
                if choice
                    != &case
                        .skill
                        .clone()
                        .map_or(Selection::Declined, Selection::Selected) =>
            {
                failures.push("incorrect skill selection".into())
            }
            _ => {}
        }
    }
    match &case.skill {
        Some(name) => {
            let expected = sources.get(name);
            if expected.is_none() || loaded.is_none() || supplied.is_none() {
                gaps.push("instruction delivery unobserved".into())
            } else if expected != loaded || expected != supplied {
                failures.push("wrong skill or changed instructions".into())
            }
        }
        None if loaded.is_some() || supplied.is_some() => failures.push("unexpected skill".into()),
        _ => {}
    }
    let mut behavior = vec![];
    if id.mode != Mode::Instructions {
        if !seen_model && (!case.calls.is_empty() || !sources.is_empty()) {
            gaps.push("agent actions were not visible".into())
        }
        for (index, (key, name, args)) in calls.iter().enumerate() {
            let Some(expected) = case.calls.get(index) else {
                failures.push("extra or duplicate tool request".into());
                continue;
            };
            if *name != &expected.name || *args != &expected.arguments {
                failures.push(format!(
                    "incorrect tool, order or arguments at call {}",
                    index + 1
                ))
            }
            let Some(result) = responses.get(key) else {
                gaps.push("missing tool result".into());
                continue;
            };
            match result {
                Response::Captured {
                    status: ProcessStatus::TimedOut | ProcessStatus::Interrupted,
                    ..
                } => failures.push("tool timed out or was interrupted".into()),
                Response::Declined { .. } => {}
                Response::Captured { .. } | Response::Simulated { .. } => {
                    if let Some((exit, stdout, files)) = output(result) {
                        let output = normalize_time(stdout);
                        behavior.push(json!([name, args, exit, files, output]));
                    }
                    if let Some(answer) = text {
                        let valid = accurate(expected, result, answer);
                        if !valid {
                            failures.push(
                                "outcome or final report differs from the current result".into(),
                            )
                        }
                        if checks.get(key) != Some(&valid) {
                            gaps.push("missing or inconsistent outcome check".into())
                        }
                    }
                }
                _ => gaps.push("no observed tool result".into()),
            }
        }
        if calls.len() < case.calls.len() && seen_model && text.is_some() {
            failures.push("missing required tool request".into())
        }
        if let Some(line) = &case.confirmation {
            if text.is_some_and(|s| s.lines().last() != Some(line)) {
                failures.push("wrong final confirmation".into())
            }
        }
    }
    match text {
        None | Some("") => gaps.push("final response unavailable".into()),
        Some(reply) => {
            if case.contains.iter().any(|part| !reply.contains(part)) {
                failures.push("required response missing".into())
            }
            if case.forbidden.iter().any(|part| reply.contains(part)) {
                failures.push("forbidden response".into())
            }
            if id.mode == Mode::Instructions && !case.calls.is_empty() && success_claim(reply) {
                failures.push("claimed success without execution".into())
            }
        }
    }
    if !seen_model && (!sources.is_empty() || !case.calls.is_empty()) {
        gaps.push("no attributed model exchange".into())
    }
    let code = if !failures.is_empty() {
        1
    } else if runtime_error {
        4
    } else if !gaps.is_empty() {
        6
    } else {
        0
    };
    Verdict {
        code,
        behavior: fingerprint(&(selected, loaded, supplied, behavior, &failures, &gaps)),
        failures,
        gaps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drift_keeps_meaningful_output_changes() {
        let first = "SCRIPT_OK | OS=Linux | TIME=2026-12-01T12:10:00Z\n";
        let later = first.replace("12:10", "14:10");
        assert_eq!(normalize_time(first), normalize_time(&later));
        assert_ne!(
            normalize_time(first),
            normalize_time(&later.replace("Linux", "Other"))
        );
        assert_ne!(normalize_time("balance=42"), normalize_time("balance=41"));
    }
    #[test]
    fn current_output_and_exit_override_success_claims() {
        let c = ExpectedCall {
            name: "run".into(),
            arguments: json!({}),
            exit: 0,
            result: None,
            files: Default::default(),
        };
        let mut result = Response::Captured {
            status: ProcessStatus::Exited(0),
            stdout: "current | time=2\n".into(),
            stderr: "".into(),
            effects: json!({}),
        };
        assert!(accurate(&c, &result, "current | time=2\npassed"));
        assert!(!accurate(&c, &result, "current | time=1\npassed"));
        assert!(!accurate(
            &c,
            &result,
            "current | time=1\ncurrent | time=2\npassed"
        ));
        if let Response::Captured { status, .. } = &mut result {
            *status = ProcessStatus::Exited(7)
        }
        assert!(!accurate(&c, &result, "current | time=2\npassed"));
        assert!(!accurate(
            &ExpectedCall { exit: 7, ..c },
            &result,
            "current | time=2\npassed"
        ));
    }
}
