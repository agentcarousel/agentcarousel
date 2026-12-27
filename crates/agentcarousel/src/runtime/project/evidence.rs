//! Check an untrusted record without contacting a provider or executing any code.
use super::{
    attempt::{check_outcomes, identity, Attempt},
    catalog::{fingerprint, hash},
    design::Case,
    pipeline::modes,
    report::view,
    review::{load, Kind},
    run::{Record, Run},
    score::score,
};
use crate::{
    core::FileDigest,
    runtime::{
        contracts::{ChatMessage, ModelRequest},
        observations::*,
        permissions::FileAccess,
    },
};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

#[derive(Parser)]
struct Inspect {
    file: PathBuf,
    #[arg(long)]
    sha256: Option<String>,
    #[arg(long)]
    json: bool,
}
pub(super) fn inspect(argv: &[String]) -> Option<i32> {
    let robot = argv.get(1)?.as_str() == "robots" && argv.get(2)?.as_str() == "runtime";
    if !robot && !(argv[1] == "verify" && argv.get(2)?.as_str() == "--runtime") {
        return None;
    }
    let input = match Inspect::try_parse_from(argv[2..].iter()) {
        Ok(a) => a,
        Err(e) => {
            let _ = e.print();
            return Some(e.exit_code());
        }
    };
    let result = load::<Record>(&input.file).and_then(|record| {
        record.check()?;
        if input.sha256.as_ref().is_some_and(|s| s != &record.digest) {
            return Err("external digest does not match".into());
        }
        Ok(record)
    });
    match result {
        Ok(r) => {
            let code = if robot { r.summary.exit } else { 0 };
            if robot || input.json {
                let mut body = view(&r);
                body["valid"] = json!(true);
                body["evaluation_exit"] = json!(r.summary.exit);
                body["exit"] = json!(code);
                println!("{body}")
            } else {
                println!(
                    "Verified {}. Evaluation exit {}. {}",
                    r.run.id, r.summary.exit, r.digest
                )
            }
            Some(code)
        }
        Err(message) => {
            println!("{}", json!({"valid":false,"error":message,"exit":4}));
            Some(4)
        }
    }
}
fn valid_hash(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|v| {
        v.len() == 64
            && v.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
fn manifest(run: &Run) -> Result<Option<String>, String> {
    let items = run.manifest.as_array().ok_or("invalid plan list")?;
    let specs = run
        .policy
        .agent
        .iter()
        .chain(run.policy.tools.iter().map(|rule| &rule.spec))
        .collect::<Vec<_>>();
    if items.is_empty() && !specs.is_empty() && run.grants.execution.is_none() {
        return Ok(None);
    }
    if items.len() != specs.len() {
        return Err("missing execution mapping".into());
    }
    let mut digests = vec![];
    for (item, spec) in items.iter().zip(specs) {
        spec.validate().map_err(|e| e.to_string())?;
        let mut spec = spec.clone();
        spec.files.sort_by(|a, b| a.path.cmp(&b.path));
        let inputs: Vec<FileDigest> =
            serde_json::from_value(item["inputs"].clone()).map_err(|_| "invalid inputs")?;
        let paths = spec
            .files
            .iter()
            .filter(|f| f.access != FileAccess::Create)
            .map(|f| &f.path);
        let digest = fingerprint(&("agc-docker-plan-v1", &spec, &inputs));
        if !paths.eq(inputs.iter().map(|f| &f.path))
            || inputs.iter().any(|file| {
                !valid_hash(&file.sha256)
                    || run
                        .catalog
                        .files
                        .get(&file.path)
                        .is_some_and(|s| s != &file.sha256)
            })
            || item != &json!({"spec":spec,"inputs":inputs,"digest":digest})
        {
            return Err("execution manifest does not match the reviewed mapping".into());
        }
        digests.push(digest)
    }
    Ok(Some(fingerprint(&digests)))
}

fn verify_policy(r: &Run, case: &Case, a: &Attempt) -> Result<(), String> {
    let mut target = if r.catalog.skills.is_empty() {
        Some("agent")
    } else {
        None
    };
    let mut tried = BTreeMap::new();
    let mut completed = HashSet::new();
    for row in &a.observations {
        if let Event::SkillLoaded { instruction } = &row.event {
            target = Some(instruction.skill.as_str());
        }
        let Event::Returned {
            request,
            result,
            tool_output,
        } = &row.event
        else {
            continue;
        };
        let Action::Tool { name, arguments } = &request.action else {
            continue;
        };
        if matches!(result, Response::Unavailable { .. }) {
            continue;
        }
        let mut matches = r.policy.tools.iter().filter(|rule| {
            let s = &rule.spec.scope;
            Some(s.target.as_str()) == target && s.tool == *name && s.arguments == *arguments
        });
        let count = tried.entry(name).or_insert(0usize);
        let rule = matches.next().filter(|rule| {
            matches.next().is_none()
                && rule.prerequisites.iter().all(|s| completed.contains(s))
                && *count < usize::from(rule.max_calls)
        });
        if matches!(result, Response::Declined { .. }) {
            if !matches!(tool_output, Some(Err(_))) {
                return Err("invalid denial".into());
            }
            continue;
        }
        let rule = rule.ok_or("tool result without an allowed request")?;
        *count += 1;
        let output = match result {
            Response::Simulated { output } => {
                if output != rule.mocks.get(&case.id).unwrap_or(&rule.simulated) {
                    return Err("changed simulated result".into());
                }
                output.clone()
            }
            Response::Captured {
                status: ProcessStatus::Exited(code),
                stdout,
                stderr,
                effects,
            } => {
                for (path, change) in effects.as_object().ok_or("invalid file effects")? {
                    let access = if change["before"].is_null() {
                        FileAccess::Create
                    } else {
                        FileAccess::Modify
                    };
                    let permitted = !change["after"].is_null()
                        && rule
                            .spec
                            .files
                            .iter()
                            .any(|f| f.path == *path && f.access == access);
                    if change["allowed"] != permitted
                        || !change["after"].is_null()
                            && !change["after"].as_str().is_some_and(valid_hash)
                    {
                        return Err("inconsistent file change".into());
                    }
                }
                json!({"exit":code,"stdout":stdout,"stderr":stderr,"result":serde_json::from_str::<Value>(stdout).ok(),"files":effects})
            }
            Response::Captured {
                status: ProcessStatus::TimedOut | ProcessStatus::Interrupted,
                ..
            } if matches!(tool_output, Some(Err(_))) => continue,
            _ => return Err("unattributed tool result".into()),
        };
        if tool_output.as_ref() != Some(&Ok(output.clone())) {
            return Err("returned data differs from capture".into());
        }
        if output["exit"] == 0 {
            completed.insert(name);
        }
    }
    Ok(())
}

fn verify_exchanges(run: &Run, case: &Case, a: &Attempt) -> Result<(), String> {
    let rows = &a.observations;
    let model_rows = rows
        .iter()
        .filter_map(|row| match &row.event {
            Event::Returned {
                request:
                    Request {
                        action: Action::Model { input_sha256 },
                        ..
                    },
                result,
                ..
            } => Some((input_sha256, result)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let answered = a.exchanges.iter().filter(|e| e.answer.is_some()).count();
    if a.exchanges.len() != model_rows.len()
        || a.usage.len() < answered
        || a.usage.len() > model_rows.len()
    {
        return Err("inconsistent model exchange count".into());
    }
    let mut calls = vec![];
    let first = usize::from(!case.direct && !run.catalog.skills.is_empty());
    let selection = rows.iter().find_map(|o| {
        if let Event::SkillSelection { choice } = &o.event {
            Some(choice)
        } else {
            None
        }
    });
    if first == 1 {
        if let Some(reply) = a.exchanges.first().and_then(|x| x.answer.as_ref()) {
            let selected: Value =
                serde_json::from_str(&reply.text).map_err(|_| "invalid selection")?;
            let choice = selected["skill"]
                .as_str()
                .map_or(Selection::Declined, |s| Selection::Selected(s.into()));
            if selection != Some(&choice) {
                return Err("selection differs from provider".into());
            }
        }
    } else if selection.is_some() {
        return Err("unrequested selection".into());
    }
    let instruction = rows.iter().find_map(|o| {
        if let Event::InstructionsSupplied { instruction } = &o.event {
            Some(instruction)
        } else {
            None
        }
    });
    let mut last: Option<(&[ChatMessage], &crate::runtime::contracts::AssistantTurn)> = None;
    for exchange in a.exchanges.iter().skip(first) {
        if let Some(i) = instruction {
            let skill = run
                .catalog
                .skills
                .get(&i.skill)
                .ok_or("unknown delivered skill")?;
            if skill.source != *i
                || !matches!(exchange.messages.first(),Some(ChatMessage::System(system)) if system.contains(&skill.text))
            {
                return Err("delivered instructions missing from exchange".into());
            }
        }
        if let Some((messages, reply)) = last {
            if !exchange.messages.starts_with(messages)
                || !matches!(exchange.messages.get(messages.len()),Some(ChatMessage::Assistant(answer)) if answer==reply)
            {
                return Err("model history is discontinuous".into());
            }
        }
        for message in &exchange.messages {
            if let ChatMessage::Tool { id, name, output } = message {
                if !rows.iter().any(|row|matches!(&row.event,Event::Returned{request:Request{id:key,action:Action::Tool{name:n,..}},tool_output:Some(value),..} if &key.0==id && n==name && value==output)){
                    return Err("model received a different tool response".into())
                }
            }
        }
        last = exchange
            .answer
            .as_ref()
            .map(|answer| (exchange.messages.as_slice(), answer));
    }
    if run.config.runtime == Kind::Builtin {
        if let Some((_, answer)) = last {
            if rows
                .iter()
                .any(|row| matches!(&row.event,Event::FinalResponse{text} if text!=&answer.text))
            {
                return Err("final answer differs from provider".into());
            }
        }
    }
    for (exchange, (input, result)) in a.exchanges.iter().zip(model_rows) {
        let request = ModelRequest {
            messages: &exchange.messages,
            tools: &exchange.tools,
        };
        if &fingerprint(&request) != input
            || !matches!(exchange.messages.get(1),Some(ChatMessage::User(prompt)) if prompt==&case.prompt)
            || (a.id.mode == Mode::Instructions && !exchange.tools.is_empty())
        {
            return Err("inconsistent model input".into());
        }
        match (&exchange.answer, result) {
            (Some(answer), Response::Model { output_sha256 })
                if &fingerprint(answer) == output_sha256 =>
            {
                calls.extend(
                    answer
                        .requests
                        .iter()
                        .map(|t| (&t.id, &t.name, &t.arguments)),
                );
            }
            (None, Response::Unavailable { .. }) => {}
            _ => return Err("model reply does not match the observed request".into()),
        }
    }
    let proposals = rows.iter().filter_map(|row| match &row.event {
        Event::Requested {
            request:
                Request {
                    id,
                    action: Action::Tool { name, arguments },
                },
        } if row.source == Source::Provider => Some((&id.0, name, arguments)),
        _ => None,
    });
    if !proposals.eq(calls) {
        return Err("tool requests differ from model output".into());
    }
    Ok(())
}

pub(super) fn verify_run(r: &Run) -> Result<(), String> {
    let g = &r.grants;
    let expected = fingerprint(&("expectations-v1", &r.suite));
    let requests = fingerprint(&(
        "requests-v2",
        &r.config,
        &g.destination,
        &expected,
        &r.policy,
        &r.catalog,
    ));
    if r.version.is_empty()
        || ulid::Ulid::from_string(&r.id).is_err()
        || !(1..=1000).contains(&r.runs)
        || r.config.model.validate().is_err()
        || !valid_hash(&g.destination)
        || requests != g.requests
        || g.external && r.config.runtime != Kind::Http
        || g.expectations.as_ref().is_some_and(|s| s != &expected)
        || r.suite.inventory != fingerprint(&r.catalog)
        || r.suite.requirements.is_empty()
        || r.suite.requirements.iter().any(|line| {
            line.line == 0
                || line.quote.trim().is_empty()
                || r.catalog.files.get(&line.path) != Some(&line.digest)
        })
    {
        return Err("inconsistent review, model or scenario identity".into());
    }
    r.suite.validate_cases(&r.catalog)?;
    let mut sources = BTreeMap::new();
    for (name, skill) in &r.catalog.skills {
        let source = &skill.source;
        if name != &source.skill
            || source.sha256 != hash(&skill.text)
            || r.catalog.files.get(&source.path) != Some(&source.sha256)
            || r.suite
                .requirements
                .iter()
                .filter(|s| s.path == source.path)
                .any(|s| skill.text.lines().nth(s.line - 1) != Some(&s.quote))
        {
            return Err("invalid skill identity or source link".into());
        }
        sources.insert(name.clone(), source.clone());
    }
    let plan = manifest(r)?;
    if let Some(receipt) = &g.execution {
        if plan.is_none()
            || g.bindings.len() != r.manifest.as_array().unwrap().len()
            || g.bindings.iter().any(|s| !valid_hash(s))
            || *receipt != fingerprint(&("permission-v1", &r.policy, &g.bindings))
        {
            return Err("invalid execution receipt".into());
        }
    } else if !g.bindings.is_empty() {
        return Err("unapproved execution bindings".into());
    }
    let requested: Vec<_> = r.modes.iter().map(|g| g.mode).collect();
    if !(requested.len() == 1 || requested == modes("all")) {
        return Err("invalid mode list".into());
    }
    let runtime = fingerprint(&(
        "runtime-v1",
        &r.config,
        &r.policy,
        &r.manifest,
        &r.suite.inventory,
        &r.version,
    ));
    let model = ModelIdentity::Known {
        provider: "ollama".into(),
        model: r.config.model.id.clone(),
        digest: r.config.model.digest.clone(),
    };
    let mut invocations = HashSet::new();
    let mut attempts = r.attempts.iter();
    for gate in &r.modes {
        let base = g.gate(
            gate.mode,
            &r.config.runtime,
            plan.is_some() && (r.config.runtime == Kind::Builtin || r.policy.agent.is_some()),
        );
        if *gate != base
            && !(base.code == 0
                && matches!(gate.code, 3 | 5)
                && gate.blocked.as_ref().is_some_and(|s| !s.is_empty()))
        {
            return Err("inconsistent review gate".into());
        }
        if gate.code != 0 {
            continue;
        }
        for case in &r.suite.cases {
            for n in 1..=r.runs {
                let a = attempts.next().ok_or("missing attempt")?;
                let id = &a.id;
                if id.run_id.0 != r.id
                    || id.case_id.0 != case.id
                    || id.attempt.get() != n
                    || id.mode != gate.mode
                    || id.runtime.name != identity(&r.config.runtime)
                    || id.runtime.digest != runtime
                    || id.model != model
                    || id.runtime.sandbox_plan.as_ref()
                        != if gate.mode == Mode::Real {
                            plan.as_ref()
                        } else {
                            None
                        }
                    || ulid::Ulid::from_string(&id.invocation_id).is_err()
                    || !invocations.insert(&id.invocation_id)
                {
                    return Err("duplicate or misbound attempt".into());
                }
                let raw = a
                    .observations
                    .iter()
                    .filter(|o| !matches!(o.event, Event::OutcomeChecked { .. }))
                    .cloned()
                    .collect();
                let trace = AttemptEvidence::bind(id, raw).map_err(|e| e.to_string())?;
                let checked = check_outcomes(case, id, trace)?;
                if checked.observations() != a.observations
                    || score(case, &sources, &checked) != a.verdict
                {
                    return Err("verdict differs from observed actions".into());
                }
                verify_exchanges(r, case, a)?;
                verify_policy(r, case, a)?;
            }
        }
    }
    if attempts.next().is_some() {
        return Err("extra attempts".into());
    }
    Ok(())
}
