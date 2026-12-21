use super::*;

fn external(candidate: &Candidate) -> Result<Candidate, String> {
    let editor = std::env::var("EDITOR").map_err(|_| "set EDITOR to an editor executable")?;
    let mut temp = tempfile::Builder::new()
        .suffix(".json")
        .tempfile()
        .map_err(|e| e.to_string())?;
    temp.write_all(&serde_json::to_vec_pretty(candidate).unwrap())
        .map_err(|e| e.to_string())?;
    if !std::process::Command::new(editor)
        .arg(temp.path())
        .status()
        .map_err(|e| e.to_string())?
        .success()
    {
        return Err("editor exited unsuccessfully".into());
    }
    serde_json::from_slice(&fs::read(temp.path()).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

fn menu(draft: &Draft) -> Result<String, String> {
    let c = &draft.candidate;
    heading("Edit scenario");
    eprintln!("  1  Input message");
    if c.fields.is_empty() {
        eprintln!("  2  Expected decision\n  3  Exact response (replaces fragments)");
    }
    if !draft.tools.is_empty() {
        eprintln!("  4  Required tools\n  5  Forbidden tools\n  6  Simulated responses");
        eprintln!(
            "     Available tools  {}",
            names(&draft.tools.iter().cloned().collect::<Vec<_>>(), ", ")
        );
    }
    eprintln!("  7  Priority\n  8  Advanced JSON editor");
    if c.literal() {
        eprintln!("  9  Replace literal checks with behavior");
        if c.decision.is_some()
            || !c.behavior.is_empty()
            || !c.required.is_empty()
            || !c.forbidden.is_empty()
        {
            eprintln!(" 10  Remove literal checks");
        }
    }
    if draft.register().is_some() && !c.checks().is_empty() {
        eprintln!(" 11  Requirement link and justification");
    }
    if c.fields.is_empty() {
        eprintln!(" 12  Required fragment (replaces exact response)");
    }
    if !c.literal() && c.decision.is_none() {
        eprintln!(" 13  JSON output field");
    }
    eprintln!(" 14  Behavior criterion");
    ask("Choose a number, or press Enter to cancel.")
}

fn select(count: usize, prompt: &str) -> Result<usize, String> {
    ask(prompt)?
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&i| i < count)
        .ok_or_else(|| format!("Choose a number from 1 to {count}."))
}

fn edit_item<T>(
    items: &mut Vec<T>,
    read: impl FnOnce() -> Result<T, String>,
) -> Result<(), String> {
    let i = if items.is_empty() {
        0
    } else {
        select(
            items.len() + 1,
            &format!("Item number to replace, or {} to add", items.len() + 1),
        )?
    };
    let value = read()?;
    if i == items.len() {
        items.push(value);
    } else {
        items[i] = value;
    }
    Ok(())
}

fn list(prompt: &str) -> Result<Vec<String>, String> {
    Ok(ask(prompt)?
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

fn edit_mock(c: &mut Candidate) -> Result<(), String> {
    let tool = ask("Tool name")?;
    let kind = ask("Simulated response: 1 Text  2 JSON  3 Error  4 Remove")?;
    c.mocks.retain(|m| m["tool"] != tool);
    let value = match kind.as_str() {
        "1" => json!({"tool":tool,"response":ask("Response text")?}),
        "2" => {
            let response: Value =
                serde_json::from_str(&ask("JSON response")?).map_err(|e| e.to_string())?;
            json!({"tool":tool,"response":response})
        }
        "3" => json!({"tool":tool,"error":ask("Error message")?}),
        "4" => return Ok(()),
        _ => return Err("Choose a response type.".into()),
    };
    c.mocks.push(value);
    Ok(())
}

fn show_requirements(draft: &Draft) {
    let Some(reg) = draft.register() else { return };
    let lines = crate::cli::framework::discover::review_evidence(reg, None);
    if let Err(error) = &lines {
        eprintln!("Source unavailable. {}", safe(error));
    }
    for r in reg["requirements"].as_array().into_iter().flatten() {
        let text = |key: &str| safe(r[key].as_str().unwrap_or_default());
        eprintln!(
            "{}  {}  [{}]\n  When  {}  Observe  {}",
            text("id"),
            text("interpretation"),
            string_list(&r["sources"]),
            text("conditions"),
            text("observation")
        );
        if let Ok(lines) = &lines {
            for excerpt in crate::cli::framework::requirements::cited(r, lines) {
                eprintln!("  Original instruction  {}", safe(excerpt));
            }
        }
    }
}

fn repair_links(draft: &Draft, c: &mut Candidate, relink: bool) -> Result<(), String> {
    let old = &draft.candidate;
    let checks = c.checks();
    let selected = if relink {
        for (n, (method, index)) in checks.iter().enumerate() {
            eprintln!("  {}  {method} #{}", n + 1, index + 1);
        }
        let n = if checks.len() == 1 {
            0
        } else {
            select(checks.len(), "Which check needs a different link?")?
        };
        checks.iter().nth(n).copied()
    } else {
        None
    };
    c.links.retain(|l| {
        let key = (l.method.as_str(), l.index);
        checks.contains(&key)
            && Some(key) != selected
            && match key.0 {
                "required" => c.required == old.required,
                "forbidden" => c.forbidden == old.forbidden,
                "equals" => c.equals == old.equals,
                "decision" => json!(c.decision) == json!(old.decision),
                "behavior" => c.behavior.get(l.index) == old.behavior.get(l.index),
                "contains" => c.contains.get(l.index) == old.contains.get(l.index),
                "fields" => json!(c.fields.get(l.index)) == json!(old.fields.get(l.index)),
                _ => false,
            }
    });
    let mut shown = false;
    let values = json!(c);
    for (method, index) in checks {
        if c.links
            .iter()
            .any(|l| l.method == method && l.index == index)
        {
            continue;
        }
        if !shown {
            show_requirements(draft);
            shown = true;
        }
        let expected = match method {
            "equals" | "decision" => &values[method],
            _ => &values[method][index],
        };
        for m in &c.messages {
            eprintln!("  {}  {}", safe(&m.role), safe(&m.content));
        }
        eprintln!(
            "  Check  {method} #{}  {}",
            index + 1,
            safe(&expected.to_string())
        );
        if let Some(link) = old
            .links
            .iter()
            .find(|l| l.method == method && l.index == index)
        {
            eprintln!(
                "  Previous link  {}  {}",
                safe(&link.requirement),
                safe(&link.justification)
            );
        }
        let requirement = ask(&format!(
            "Supporting requirement ID for {method} #{}",
            index + 1
        ))?;
        let justification = ask("Why does this check establish the requirement for this input?")?;
        c.links.push(Link {
            method: method.into(),
            index,
            requirement,
            justification,
        });
    }
    Ok(())
}

pub(super) fn edit(draft: &mut Draft, path: &Path) -> Result<(), String> {
    let choice = menu(draft)?;
    let mut next: Draft = serde_json::from_value(json!(draft)).map_err(|e| e.to_string())?;
    let c = &mut next.candidate;
    match choice.as_str() {
        "1" => {
            let i = if c.messages.len() == 1 {
                0
            } else {
                for (n, m) in c.messages.iter().enumerate() {
                    eprintln!("  {}  {}  {}", n + 1, safe(&m.role), safe(&m.content));
                }
                select(c.messages.len(), "Message number")?
            };
            c.messages[i].content = ask("New message")?;
        }
        "2" if c.fields.is_empty() => {
            let value = ask("Expected decision (enter - to remove the decision check)")?;
            c.decision = if value == "-" {
                None
            } else {
                Some(Decision {
                    value,
                    allowed: list("Allowed labels, comma separated")?,
                })
            };
        }
        "3" if c.fields.is_empty() => {
            c.equals = Some(ask("Exact response")?);
            c.contains.clear();
        }
        "4" if !draft.tools.is_empty() => c.required = list("Tools in order, comma separated")?,
        "5" if !draft.tools.is_empty() => c.forbidden = list("Forbidden tools, comma separated")?,
        "6" if !draft.tools.is_empty() => edit_mock(c)?,
        "7" => c.severity = ask("low, medium, high or critical")?,
        "8" => *c = external(c)?,
        "9" if c.literal() => {
            let criterion = ask("What must the reply accomplish? Wording may vary.")?;
            if criterion.is_empty() {
                return Ok(());
            }
            c.behavior.push(criterion);
            c.equals = None;
            c.contains.clear();
        }
        "10" if c.literal() => {
            c.equals = None;
            c.contains.clear();
        }
        "11" if draft.register().is_some() && !c.checks().is_empty() => {}
        "12" if c.fields.is_empty() => {
            edit_item(&mut c.contains, || ask("Required fragment"))?;
            c.equals = None;
        }
        "13" if !c.literal() && c.decision.is_none() => edit_item(&mut c.fields, || {
            Ok(FieldCheck {
                field: ask("Field name or JSON pointer")?,
                value: ask("Expected text")?,
            })
        })?,
        "14" => edit_item(&mut c.behavior, || ask("What must the reply accomplish?"))?,
        _ => return Ok(()),
    }
    if choice != "8" {
        if c.basis == "unresolved"
            && matches!(
                ask("Does this edit resolve the uncertain rule? [y/N]")?
                    .to_lowercase()
                    .as_str(),
                "y" | "yes"
            )
        {
            c.basis = "inferred".into();
        }
        if draft.register().is_some() {
            repair_links(draft, c, choice == "11")?;
        }
    }
    if json!(c) == json!(draft.candidate) {
        return Ok(());
    }
    if c.source != draft.candidate.source {
        next.source_verified = None;
    }
    next.original.get_or_insert_with(|| json!(draft.candidate));
    next.validate_links(false)?;
    next.refresh_support();
    next.fixture()?;
    // Source conflicts can require more than one edit. Review displays them
    // again and blocks acceptance until the reviewer resolves them.
    next.rule_conflicts()?;
    persist(path, &next, true)?;
    *draft = next;
    Ok(())
}
