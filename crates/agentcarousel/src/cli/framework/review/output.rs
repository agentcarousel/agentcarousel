//! Resolve one pending output question before individual acceptance.
use super::{ask, checked, heading, json, safe, BTreeSet, Draft, Link, Pending, Value};
use std::{fs, io::Write};

#[derive(PartialEq)]
pub(super) enum Action {
    Continue,
    Quit,
}

pub(super) fn clarify(pending: &mut [Pending], issue: &str) -> Result<Action, String> {
    let group: Vec<_> = pending
        .iter()
        .filter(|p| p.2.issue.as_deref() == Some(issue))
        .collect();
    heading("Clarify requirements");
    eprintln!(
        "1 question affects {} proposed scenarios.\nOutput conflict  {}",
        group.len(),
        safe(issue)
    );
    let mut details = BTreeSet::new();
    let lines = group
        .first()
        .and_then(|p| p.2.register())
        .and_then(|reg| super::super::discover::review_evidence(reg, None).ok())
        .unwrap_or_default();
    for (_, _, draft) in group {
        if let Some(a) = &draft.analysis {
            for location in a["conflicting_sources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let source = lines
                    .iter()
                    .find(|line| line.split_once(' ').is_some_and(|(loc, _)| loc == location));
                details.insert(safe(source.map_or(location, String::as_str)));
            }
        }
        for r in draft.linked().filter(|r| {
            draft.candidate.links.iter().any(|l| {
                matches!(l.method.as_str(), "equals" | "contains" | "decision")
                    && r["id"] == l.requirement
            })
        }) {
            details.insert(format!(
                "{}  {}",
                safe(r["id"].as_str().unwrap_or_default()),
                safe(r["interpretation"].as_str().unwrap_or_default())
            ));
        }
    }
    for line in details {
        eprintln!("  {line}");
    }
    eprintln!("What should this skill return?\n  1  The exact decision code\n  2  A repeated decision with a specified format\n  3  A custom expected response\n  S  Leave unresolved\n  Q  Quit");
    let updates = loop {
        let choice = match ask("Choose an option")?.to_ascii_lowercase().as_str() {
            "1" => "exact",
            "2" => "repeated",
            "3" => "custom",
            "q" => return Ok(Action::Quit),
            "s" => return Ok(Action::Continue),
            _ => continue,
        };
        let value = if choice == "exact" {
            None
        } else {
            let hint = if choice == "repeated" {
                "Include {label} at least twice."
            } else {
                "Use {label} for each decision."
            };
            let input = ask(&format!(
            "Enter the entire reply as a JSON string, including quotes. {hint} Use \\n for each newline."
        ))?;
            let Ok(value) = serde_json::from_str::<String>(&input) else {
                eprintln!("Expected a quoted JSON string. Choose again, skip or quit.");
                continue;
            };
            Some(value)
        };
        match plan(pending, issue, choice, value.as_deref()) {
            Ok(updates) => break updates,
            Err(error) => eprintln!("{} Choose again, skip or quit.", safe(&error)),
        }
    };
    for update in &updates {
        let (id, _, draft) = &pending[update.index];
        let c = &draft.candidate;
        eprintln!("  {}  ({})", safe(&c.id), safe(id));
        if let Some(reply) = &c.equals {
            eprintln!("    Was exact   {reply:?}");
        } else if !c.contains.is_empty() {
            eprintln!("    Contained   {:?}", c.contains);
        } else {
            eprintln!("    No exact reply required");
        }
        if let Some(reply) = &update.next.candidate.equals {
            eprintln!("    New exact   {reply:?}");
        }
        for conflict in &update.conflicts {
            eprintln!("    Still needs review  {}", safe(conflict));
        }
    }
    match ask("Apply these changes to pending drafts? [y/N/Q]")?
        .to_ascii_lowercase()
        .as_str()
    {
        "yes" | "y" => apply(pending, updates)?,
        "q" => return Ok(Action::Quit),
        _ => (),
    }
    Ok(Action::Continue)
}

pub(super) struct Update {
    index: usize,
    next: Draft,
    conflicts: Vec<String>,
}

pub(super) fn preview(pending: &[Pending], updates: &[Update]) -> Vec<Value> {
    updates
        .iter()
        .map(|u| {
            let (id, _, draft) = &pending[u.index];
            let c = &draft.candidate;
            json!({
                "id": id,
                "before": {"equals": c.equals, "contains": c.contains},
                "after": {"equals": u.next.candidate.equals},
                "remaining_conflicts": u.conflicts
            })
        })
        .collect()
}

pub(super) fn plan(
    pending: &[Pending],
    issue: &str,
    choice: &str,
    value: Option<&str>,
) -> Result<Vec<Update>, String> {
    let template = match (choice, value) {
        ("exact", None) => "{label}",
        ("repeated", Some(s)) if s.matches("{label}").count() >= 2 => s,
        ("repeated", _) => {
            return Err(
                "Supply the complete repeated format with at least two {label} placeholders".into(),
            )
        }
        ("custom", Some(s)) if !s.trim().is_empty() => s,
        _ => return Err("Use --choice exact or --choice custom --value '…'".into()),
    };
    let mut updates = vec![];
    for (index, (id, _, draft)) in pending
        .iter()
        .enumerate()
        .filter(|(_, p)| p.2.issue.as_deref() == Some(issue))
    {
        let mut next: Draft = serde_json::from_value(json!(draft)).map_err(|e| e.to_string())?;
        next.original.get_or_insert_with(|| json!(draft.candidate));
        let c = &mut next.candidate;
        let label = if let Some(d) = &c.decision {
            d.value.clone()
        } else if template.contains("{label}") {
            let text = c
                .equals
                .as_deref()
                .ok_or("Edit the proposal to specify its decision first")?;
            let mut tokens = text
                .split(|ch: char| ch.is_whitespace() || "!.,?;:".contains(ch))
                .filter(|s| !s.is_empty());
            let first = tokens.next().ok_or("Missing label")?;
            if first
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
                && tokens.all(|s| s == first)
            {
                first.to_string()
            } else if text.starts_with("WAIT ") && text[5..].parse::<u32>().is_ok() {
                text.into()
            } else {
                return Err(
                    "Set the expected decision in Edit before applying a shared format".into(),
                );
            }
        } else {
            String::new()
        };
        if template
            .matches("{label}")
            .count()
            .saturating_mul(label.len())
            > 1024 * 1024
        {
            return Err(format!("Updated draft {id} exceeds 1 MiB"));
        }
        c.equals = Some(template.replace("{label}", &label));
        c.contains.clear();
        if next.register().is_some() {
            let c = &mut next.candidate;
            if !c.links.iter().any(|l| l.method == "equals") {
                let ids: BTreeSet<_> = c
                    .links
                    .iter()
                    .filter(|l| matches!(l.method.as_str(), "decision" | "contains"))
                    .map(|l| l.requirement.clone())
                    .collect();
                if ids.len() != 1 {
                    return Err(
                        "Use the JSON editor to link the new exact response to one requirement"
                            .into(),
                    );
                }
                c.links.push(Link {
                    method: "equals".into(),
                    index: 0,
                    requirement: ids.into_iter().next().unwrap(),
                    justification: "Reviewer selected a shared output template".into(),
                });
            }
            c.links.retain(|l| l.method != "contains");
            next.validate_links(false)?;
        }
        next.issue = None;
        next.resolution = Some(
            json!({"issue":issue,"choice":choice,"template":template,"reviewed_equals":next.candidate.equals}),
        );
        next.fixture()?;
        next.candidate
            .check_decision()
            .map_err(|e| format!("{id}: {e}"))?;
        next.refresh_support();
        let conflicts = next.rule_conflicts()?;
        if serde_json::to_vec_pretty(&next)
            .map_err(|e| e.to_string())?
            .len()
            > 1024 * 1024
        {
            return Err(format!("Updated draft {id} exceeds 1 MiB"));
        }
        updates.push(Update {
            index,
            next,
            conflicts,
        });
    }
    if updates.is_empty() {
        return Err("Unknown issue. Check agc review --list".into());
    }
    Ok(updates)
}

// Stage every replacement and backup before replacing the first draft.
pub(super) fn apply(pending: &mut [Pending], updates: Vec<Update>) -> Result<(), String> {
    let stage = |path: &std::path::Path, bytes: &[u8]| -> std::io::Result<_> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(bytes)?;
        Ok(file)
    };
    let mut staged = vec![];
    for u in &updates {
        let (id, path, _) = &pending[u.index];
        checked(path)?;
        let bytes = serde_json::to_vec_pretty(&u.next).map_err(|e| e.to_string())?;
        let original = fs::read(path).map_err(|e| e.to_string())?;
        let mut current: Draft = serde_json::from_slice(&original).map_err(|e| e.to_string())?;
        current.refresh_support();
        if json!(current) != json!(pending[u.index].2) {
            return Err(format!(
                "Draft {id} changed during review. Run agc review again."
            ));
        }
        staged.push((
            path,
            stage(path, &bytes).map_err(|e| e.to_string())?,
            stage(path, &original).map_err(|e| e.to_string())?,
        ));
    }
    let mut backups: Vec<(&std::path::PathBuf, tempfile::NamedTempFile)> = vec![];
    for (path, file, backup) in staged {
        if let Err(error) = file.persist(path) {
            let mut message = error.to_string();
            for (target, previous) in backups {
                if let Err(e) = previous.persist(target) {
                    message.push_str(&format!("; rollback failed for {}: {e}", target.display()));
                }
            }
            return Err(message);
        }
        backups.push((path, backup));
    }
    for u in updates {
        pending[u.index].2 = u.next;
    }
    Ok(())
}
