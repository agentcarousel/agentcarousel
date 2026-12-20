//! Proposals use a deliberately narrower language than runnable fixtures.
use super::super::view::{heading, safe};
use super::{checked, discover::ask, valid_id};
use crate::evaluators::diagnostics::Decision;
use crate::fixtures::{load_fixture, validate_fixture_value, MockStub, SchemaLocation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, clap::Args)]
pub struct ReviewArgs {
    /// Confirm the interpretation and inferred checks for a requirement ID (repeatable).
    #[arg(long, requires = "accept")]
    confirm: Vec<String>,
    /// Resolve REGISTER.REQUIREMENT across all pending scenarios.
    #[arg(long,requires_all=["decision","reason"],conflicts_with_all=["accept","reject","list","resolve","discovery"])]
    clarify: Option<String>,
    #[arg(long, requires = "clarify")]
    decision: Option<String>,
    #[arg(long, requires = "clarify")]
    reason: Option<String>,
    /// Resolve one discovery group before accepting its scenarios.
    #[arg(long,requires="choice",conflicts_with_all=["accept","reject","list"])]
    resolve: Option<String>,
    #[arg(long,requires="resolve",value_parser=["exact","custom"])]
    choice: Option<String>,
    /// Exact custom output. Use {label} wherever the decision should appear.
    #[arg(long, requires = "choice")]
    value: Option<String>,
    /// Rename a JSON user input field across one pending discovery.
    #[arg(long, requires="rename_field",conflicts_with_all=["resolve","list","accept","reject"])]
    discovery: Option<String>,
    /// Use OLD=NEW or /nested/field=NEW (JSON pointer to the old key).
    #[arg(long, requires = "discovery")]
    rename_field: Option<String>,
    /// List pending proposals as JSON without accepting any.
    #[arg(long,conflicts_with_all=["accept","reject"])]
    list: bool,
    /// Accept a pending proposal by review ID (repeatable).
    #[arg(long, conflicts_with = "reject")]
    accept: Vec<String>,
    /// Explain why one scenario requires exact wording or literal fragments.
    #[arg(long, requires = "accept")]
    literal_reason: Option<String>,
    /// Confirm that one accepted proposal deliberately tests invalid input.
    #[arg(long, requires = "accept")]
    negative_input: bool,
    /// Reject a pending proposal by review ID (repeatable).
    #[arg(long)]
    reject: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: String,
    content: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldCheck {
    field: String,
    value: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    pub method: String,
    pub index: usize,
    pub requirement: String,
    pub justification: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    pub id: String,
    description: String,
    messages: Vec<Message>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    forbidden: Vec<String>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    behavior: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fields: Vec<FieldCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    equals: Option<String>,
    #[serde(default)]
    pub(super) tags: Vec<String>,
    #[serde(default)]
    pub(super) mocks: Vec<Value>,
    severity: String,
    why: String,
    pub(super) source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decision: Option<Decision>,
    pub(super) basis: String,
}

fn names(items: &[String], separator: &str) -> String {
    items
        .iter()
        .map(|s| safe(s))
        .collect::<Vec<_>>()
        .join(separator)
}

fn string_list(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(safe)
        .collect::<Vec<_>>()
        .join(", ")
}

fn display_value(value: &Value) -> String {
    match value {
        Value::String(text) => format!("{text:?}"),
        Value::Object(map) if map.len() == 1 => "1 field".into(),
        Value::Array(items) if items.len() == 1 => "1 item".into(),
        Value::Object(map) => format!("{} fields", map.len()),
        Value::Array(items) => format!("{} items", items.len()),
        _ => value.to_string(),
    }
}

fn show_mock(mock: &Value) {
    let (kind, value) = match mock.get("response") {
        Some(response) => ("result", response),
        None => ("error", &mock["error"]),
    };
    eprintln!(
        "Simulated {kind} for {}  {}",
        safe(mock["tool"].as_str().unwrap_or_default()),
        display_value(value)
    );
    let mut fields = std::collections::BTreeMap::new();
    super::inputs::fields(value, "", &mut fields);
    for (path, field) in fields {
        eprintln!("  {}  {}", safe(&path), display_value(field));
    }
}

impl Candidate {
    fn show_reply_examples(&self) {
        if let Some(d) = &self.decision {
            eprintln!(
                "Decision  {:?}  ·  Allowed labels  {}",
                d.value,
                names(&d.allowed, ", ")
            );
            if let Some(other) = d
                .allowed
                .iter()
                .find(|v| d.classify(v).1 == Some("decision_mismatch"))
            {
                eprintln!("  Wrong decision  {other:?}");
            }
        }
        if let Some(reply) = &self.equals {
            eprintln!("Exact response  {reply:?}");
            if self
                .decision
                .as_ref()
                .is_some_and(|d| d.classify(reply).1.is_some())
            {
                eprintln!("  This response fails the decision check. Edit before accepting.");
                return;
            }
            let repeated = format!("{reply} {reply}");
            let extra_space = format!("{reply} ");
            for (example, change) in [
                (repeated, "repeated reply"),
                (extra_space, "trailing space"),
            ] {
                let reason = match &self.decision {
                    Some(d) if d.classify(&example).1.is_some() => continue,
                    Some(_) => "Correct decision, wrong format",
                    None => "Fails exact match",
                };
                eprintln!("  {reason}  {example:?}  ({change})");
            }
        }
    }

    fn checks(&self) -> BTreeSet<(&'static str, usize)> {
        let c = self;
        let mut checks = BTreeSet::new();
        for (k, n) in [
            ("equals", usize::from(c.equals.is_some())),
            ("decision", usize::from(c.decision.is_some())),
            ("required", c.required.len()),
            ("forbidden", c.forbidden.len()),
            ("fields", c.fields.len()),
            ("behavior", c.behavior.len()),
            ("contains", c.contains.len()),
        ] {
            for i in 0..n {
                checks.insert((k, i));
            }
        }
        checks
    }

    pub(super) fn decision_missing(&self) -> bool {
        self.decision.is_none()
    }
    fn literal(&self) -> bool {
        self.equals.is_some() || !self.contains.is_empty()
    }

    fn methods(&self) -> Vec<&'static str> {
        let mut methods = Vec::new();
        if self.decision.is_some() {
            methods.push("Decision checks recognize listed labels and repetitions with supported punctuation. Prose is rejected.");
        }
        if !self.required.is_empty() || !self.forbidden.is_empty() {
            methods.push("Check actions against tool traces. Simulated calls cannot establish real behavior.");
        }
        if !self.fields.is_empty() {
            methods.push("JSON field values match as text. Other fields may vary. This does not validate types or prose.");
        }
        if !self.behavior.is_empty() {
            methods.push("Behavior criteria allow paraphrases. Rules leave meaning for human review. A model judge requires explicit opt-in and can be wrong.");
        }
        if self.equals.is_some() {
            methods.push("Exact output includes case, punctuation and whitespace. Require this only for a literal contract.");
        }
        if !self.contains.is_empty() {
            methods.push("Literal fragments can miss paraphrases and match negations. They do not establish meaning.");
        }
        methods
    }

    fn confirm_literal(&self, reason: Option<&str>) -> Result<(), String> {
        if self.literal() && reason.is_none_or(|r| r.trim().is_empty()) {
            return Err("Explain why the wording is required with --literal-reason REASON, or edit the proposal to use behavior criteria.".into());
        }
        if !self.literal() && reason.is_some() {
            return Err("This proposal has no literal check. Omit --literal-reason.".into());
        }
        if let (Some(rule), Some(reply)) = (&self.decision, &self.equals) {
            if rule.classify(reply).1.is_some() {
                return Err("The exact reply contradicts the decision check. Edit the proposal before accepting.".into());
            }
        }
        Ok(())
    }

    pub(super) fn propose_decision(&mut self, allowed: &[String]) {
        if self.decision.is_some() {
            return;
        }
        let Some(reply) = &self.equals else { return };
        if let Ok(label) = Decision::recognize(allowed, reply) {
            self.decision = Some(Decision {
                value: label.to_owned(),
                allowed: allowed.to_vec(),
            });
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Value>,
    pub agent: String,
    pub tools: BTreeSet<String>,
    pub candidate: Candidate,
}
// Name presence is necessary for a source-backed proposal. The reviewer
// still checks whether the name belongs to the output and has the right type.
fn field_mentioned(field: &str, excerpts: &[&str]) -> bool {
    if excerpts.is_empty() {
        return false;
    }
    let pointer = field.starts_with('/');
    let parts: Vec<_> = if pointer {
        field[1..].split('/').collect()
    } else {
        vec![field]
    };
    parts.into_iter().all(|part| {
        let name = part.replace("~1", "/").replace("~0", "~");
        if pointer && name.parse::<usize>().is_ok() {
            return true;
        }
        if name.is_empty() {
            return false;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        excerpts.iter().any(|text| {
            text.match_indices(&name).any(|(i, _)| {
                !text[..i].ends_with(word) && !text[i + name.len()..].starts_with(word)
            })
        })
    })
}

#[test]
fn proposed_fields_need_source_names_even_inside_arrays() {
    let excerpts = [
        "prompt.md:1 Return JSON with items and status_code".into(),
        "prompt.md:2 Include missing".into(),
    ];
    let lines = super::requirements::cited(&json!({"sources":["prompt.md:1"]}), &excerpts);
    assert!(field_mentioned("/items/0/status_code", &lines));
    for invented in [
        "status",
        "prompt",
        "/requirements/0/conditions",
        "/items/0/missing",
    ] {
        assert!(!field_mentioned(invented, &lines));
    }
}

impl Draft {
    // A documented requirement does not automatically document every check
    // linked to it. Keep these inferences local to the individual proposal.
    pub(super) fn assess_links(&mut self, lines: &[String]) {
        use super::requirements::same_instruction;
        let Some(reg) = self.analysis.as_mut().and_then(|a| a.get_mut("register")) else {
            return;
        };
        super::requirements::check_support(reg, lines);
        let c = &self.candidate;
        let mut inferred = Vec::new();
        let mut unresolved = false;
        for r in self.linked() {
            if r["classification"] == "developer-defined" {
                continue;
            }
            if super::requirements::pending_action(r)
                || matches!(
                    r["classification"].as_str(),
                    Some("unresolved" | "conflicting")
                )
            {
                unresolved = true;
                continue;
            }
            let interpretation = r["interpretation"].as_str().unwrap_or_default();
            for l in c.links.iter().filter(|l| l.requirement == r["id"]) {
                let direct = !super::requirements::conditional(interpretation)
                    && match l.method.as_str() {
                        "behavior" => c
                            .behavior
                            .get(l.index)
                            .is_some_and(|v| same_instruction(interpretation, v)),
                        "required" => self.observes(l, r),
                        "forbidden" => c.forbidden.get(l.index).is_some_and(|tool| {
                            same_instruction(interpretation, &format!("Never call {tool}"))
                                || same_instruction(interpretation, &format!("Do not call {tool}"))
                        }),
                        // Choosing a specific value for an input requires judgment,
                        // even when the value appears in the list of allowed labels.
                        _ => false,
                    };
                if !direct || r["classification"] == "inferred" {
                    inferred.push(json!({"requirement":l.requirement,"method":l.method,"index":l.index,"sources":r["sources"]}));
                }
            }
        }
        if unresolved {
            self.candidate.basis = "unresolved".into();
        } else if !inferred.is_empty() && c.basis == "documented" {
            self.candidate.basis = "inferred".into();
        }
        self.analysis.as_mut().unwrap()["inferred_checks"] = json!(inferred);
    }

    fn needs_confirmation(&self, r: &Value) -> bool {
        r["classification"] == "inferred"
            || (r["classification"] == "documented"
                && self.analysis.as_ref().is_some_and(|a| {
                    a["inferred_checks"]
                        .as_array()
                        .is_some_and(|links| links.iter().any(|l| l["requirement"] == r["id"]))
                }))
    }

    fn refresh_support(&mut self) {
        if let Some(reg) = self.register() {
            if let Ok(lines) = super::discover::review_evidence(reg, None) {
                self.assess_links(&lines);
            }
        }
    }

    fn register(&self) -> Option<&Value> {
        self.analysis.as_ref()?.get("register")
    }
    fn linked(&self) -> impl Iterator<Item = &Value> {
        self.register()
            .and_then(|r| r["requirements"].as_array())
            .into_iter()
            .flatten()
            .filter(|r| {
                self.candidate
                    .links
                    .iter()
                    .any(|l| l.requirement == r["id"])
            })
    }
    pub(super) fn observes(&self, link: &Link, requirement: &Value) -> bool {
        let expected = requirement["observation"].as_str();
        let tools = match link.method.as_str() {
            "required" => &self.candidate.required,
            "forbidden" => &self.candidate.forbidden,
            _ => return expected == Some("reply"),
        };
        tools.get(link.index).is_some_and(|tool| {
            expected.and_then(|s| s.split_once(':')) == Some((link.method.as_str(), tool.as_str()))
        })
    }

    fn link_issue(link: &Link, requirement: &Value) -> Option<String> {
        if super::requirements::hidden_action(requirement) {
            return Some(super::requirements::ACTION_GAP.into());
        }
        // Other requirements can provide context. Flag only explicit ID
        // references that omit the linked requirement entirely.
        static ID: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"\bR[0-9]{2,5}\b").unwrap());
        let mut ids = ID.find_iter(&link.justification).map(|m| m.as_str());
        let first = ids.next()?;
        if first == link.requirement || ids.any(|id| id == link.requirement) {
            return None;
        }
        Some(format!(
            "Justification cites {first} instead of {}. Edit the explanation or correct the link.",
            safe(&link.requirement)
        ))
    }

    fn supports_field(&self, index: usize, r: &Value, lines: &[String]) -> bool {
        r["classification"] == "developer-defined"
            || self.candidate.fields.get(index).is_some_and(|field| {
                field_mentioned(
                    &field.field,
                    &super::requirements::output_declarations(r, lines),
                )
            })
    }

    // A correct tool link must not hide a reply check for the same obligation.
    pub(super) fn covers_requirement(&self, requirement: &Value, lines: &[String]) -> bool {
        if super::requirements::pending_action(requirement) {
            return false;
        }
        if requirement["classification"] == "unresolved"
            && requirement["observation"]
                .as_str()
                .is_some_and(|s| s.starts_with("required:"))
        {
            return false;
        }
        let mut found = false;
        for link in &self.candidate.links {
            if link.requirement == requirement["id"] {
                if Self::link_issue(link, requirement).is_some()
                    || !self.observes(link, requirement)
                    || (link.method == "fields"
                        && !self.supports_field(link.index, requirement, lines))
                {
                    return false;
                }
                found = true;
            }
        }
        found
    }

    // Each credited check needs a matching observation. At least one of
    // the two sequence links must trace back to this particular rule.
    pub(super) fn conditional_checks(
        &self,
        location: &str,
        before: &str,
        tool: &str,
        lines: &[String],
    ) -> (bool, bool) {
        let c = &self.candidate;
        let mapped = |method: &str, index: usize| {
            let link = c
                .links
                .iter()
                .find(|l| l.method == method && l.index == index)?;
            let r = self.register()?["requirements"]
                .as_array()?
                .iter()
                .find(|r| r["id"] == link.requirement && self.covers_requirement(r, lines))?;
            Some(r["sources"].as_array()?.iter().any(|s| s == location))
        };
        let forbidden = !c.required.iter().any(|name| name == before)
            && c.forbidden
                .iter()
                .enumerate()
                .any(|(i, name)| name == tool && mapped("forbidden", i) == Some(true));
        let ordered = c
            .required
            .iter()
            .position(|name| name == tool)
            .is_some_and(|end| {
                let Some(cites_tool) = mapped("required", end) else {
                    return false;
                };
                c.required[..end].iter().enumerate().any(|(i, name)| {
                    name == before
                        && mapped("required", i)
                            .is_some_and(|cites_before| cites_tool || cites_before)
                })
            });
        (forbidden, ordered)
    }

    pub(super) fn observation_errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for r in self.linked() {
            for link in self
                .candidate
                .links
                .iter()
                .filter(|l| l.requirement == r["id"])
            {
                if let Some(reason) = Self::link_issue(link, r) {
                    errors.push(format!(
                        "{} #{} cannot verify {}. {reason}",
                        safe(&link.method),
                        link.index.saturating_add(1),
                        safe(&link.requirement)
                    ));
                }
                if !self.observes(link, r) {
                    let reason = match r["observation"].as_str() {
                        Some("unavailable") => "needs evidence unavailable to this test. Add instrumentation or leave the requirement unverified".to_string(),
                        Some(kind) => format!("needs {kind}. Edit the check or link it to a separate requirement"),
                        None => "has no recorded observation. Run agc discover again".to_string(),
                    };
                    errors.push(format!(
                        "{} #{} cannot verify {}. This requirement {reason}",
                        safe(&link.method),
                        link.index + 1,
                        safe(&link.requirement)
                    ));
                }
            }
        }
        errors
    }

    pub(super) fn validate_links(&self, accepting: bool) -> Result<(), String> {
        let Some(reg) = self.register() else {
            return Ok(());
        };
        let c = &self.candidate;
        if !self.analysis.as_ref().unwrap()["execution_id"]
            .as_str()
            .unwrap_or_default()
            .strip_prefix("case-")
            .is_some_and(|id| id.parse::<ulid::Ulid>().is_ok())
        {
            return Err("Keep the generated opaque case ID".into());
        }
        if c.messages
            .last()
            .is_none_or(|message| message.role != "user")
        {
            return Err(
                "End the proposed conversation with a user request, leaving the reply to the agent"
                    .into(),
            );
        }
        let mut checks = c.checks();
        if checks.is_empty() {
            return Err("Missing observable check".into());
        }
        for l in &c.links {
            let key = format!("{}[{}]", safe(&l.method), l.index);
            if !checks.remove(&(l.method.as_str(), l.index)) {
                return Err(format!("Duplicate or absent check {key}"));
            }
            if l.justification.trim().is_empty() {
                return Err(format!("Missing justification for {key}"));
            }
            self.linked()
                .find(|r| r["id"] == l.requirement)
                .ok_or_else(|| format!("Unknown requirement reference for {key}"))?;
        }
        if !checks.is_empty() {
            return Err(format!("Missing check mappings {checks:?}"));
        }
        if accepting {
            if let Some(error) = self.observation_errors().into_iter().next() {
                return Err(error);
            }
            for r in self.linked() {
                let id = r["id"].as_str().unwrap_or_default();
                if super::requirements::pending_action(r) {
                    return Err(format!("{} Resolve {id} at {} with agc review --clarify {}.{id} --decision TEXT --reason TEXT",safe(r["action_review"].as_str().unwrap_or_default()),r["sources"],reg["id"].as_str().unwrap_or_default()));
                }
                if self.needs_confirmation(r) {
                    if !reg["confirmed"]
                        .as_array()
                        .is_some_and(|a| a.contains(&r["id"]))
                    {
                        return Err(format!("Check the interpretation and proposed checks for {id} against {}. Confirm the inference with --confirm {id} or edit the proposal.",r["sources"]));
                    }
                } else if !matches!(
                    r["classification"].as_str(),
                    Some("documented" | "developer-defined")
                ) {
                    return Err(format!("Resolve {id} at {} with agc review --clarify {}.{id} --decision TEXT --reason TEXT",r["sources"],reg["id"].as_str().unwrap_or_default()));
                }
            }
        }
        let data = json!([c.messages, c.mocks]).to_string().to_lowercase();
        if [
            "rubric_id",
            "expected answer",
            "expected_output",
            "evaluator instructions",
            "judge score",
            "grading rubric",
            "golden answer",
        ]
        .iter()
        .any(|k| data.contains(k))
        {
            return Err("Evaluator guidance in executable data".into());
        }
        Ok(())
    }

    pub(super) fn input_assumptions(&self) -> Vec<String> {
        let Some(analysis) = &self.analysis else {
            return vec![];
        };
        self.candidate
            .messages
            .iter()
            .filter(|m| m.role == "user")
            .enumerate()
            .flat_map(|(i, m)| {
                let Some((prefix, input)) = super::inputs::review_input(analysis, &m.content) else {
                    return vec![];
                };
                let mut notes = super::inputs::assumptions(analysis, &input);
                if !prefix.is_empty() {
                    notes.insert(0, "Text precedes the required JSON object. Edit the message or review it as a negative test.".into());
                }
                notes.into_iter()
                    .map(|note| format!("Input {}  {note}", i + 1))
                    .collect()
            })
            .collect()
    }

    pub(super) fn rule_conflicts(&self) -> Result<Vec<String>, String> {
        self.check_rules(false)
    }
    fn check_rules(&self, negative_input: bool) -> Result<Vec<String>, String> {
        let Some(rules) = self.analysis.as_ref().and_then(|a| a.get("rules")) else {
            if self.register().is_some() {
                return Ok(vec![
                    "Missing discovery rules. Run agc discover again".into()
                ]);
            }
            return Ok(vec![]);
        };
        let rules: super::requirements::Rules = serde_json::from_value(rules.clone())
            .map_err(|_| "Invalid discovery rules. Run agc discover again")?;
        let mut conflicts = rules.check(
            self.candidate
                .messages
                .iter()
                .filter(|m| !negative_input && m.role == "user")
                .map(|m| m.content.as_str()),
            &self.candidate.required,
        );
        if let (Some((loc, allowed)), Some(reply)) = (&rules.bare_labels, &self.candidate.equals) {
            // A reviewer may explicitly resolve a shared format while retaining
            // one identifiable source decision. Never exempt arbitrary prose.
            let custom = self.resolution.as_ref().is_some_and(|r| {
                r["choice"] == "custom"
                    && r["template"].as_str().is_some_and(|template| {
                        Decision::recognize(allowed, reply)
                            .is_ok_and(|label| template.replace("{label}", label) == *reply)
                    })
            });
            if !allowed.contains(reply) && !custom {
                conflicts.push(format!(
                    "{loc} requires one exact label from [{}]. Edit equals to match the required reply.",
                    allowed.join(", ")
                ));
            }
        }
        if let Some(reg) = self.register() {
            let c = &self.candidate;
            // Recheck saved rules even for drafts created before the reader
            // reconciled its observations with explicit prohibitions.
            for r in self.linked() {
                for loc in r["sources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let observation = r["observation"].as_str().unwrap_or_default();
                    if let Some(reason) = rules.conditional_conflict(loc, observation) {
                        conflicts.push(format!("{} {reason}", r["id"]));
                    }
                    if let Some(tool) = rules.prohibition(loc) {
                        let expected = format!("forbidden:{tool}");
                        if observation != "unavailable" && observation != expected {
                            conflicts.push(format!("{loc} requires {expected} for {}. Run agc discover again with separate requirements.",r["id"]));
                        }
                    }
                }
            }
            for link in &c.links {
                let reason = link.justification.trim();
                let citation = reason.rsplit_once(':').is_some_and(|(file, line)| {
                    line.parse::<usize>().is_ok()
                        && (reg["sources"].get(file).is_some()
                            || (!file.contains(char::is_whitespace) && file.contains('.')))
                });
                if citation || reason == c.source || reason == link.requirement {
                    conflicts.push(format!(
                        "Explain how {} #{} tests {} in the JSON editor. A reference alone cannot justify a check.",
                        link.method, link.index.saturating_add(1), link.requirement
                    ));
                }
            }
            {
                let fixture = self.fixture()?;
                let edited = self
                    .original
                    .as_ref()
                    .map(|_| (&fixture, c.mocks.as_slice()));
                match super::discover::review_evidence(reg, edited) {
                    Err(error) => conflicts.push(error),
                    Ok(lines) => {
                        for line in &lines {
                            if let Some((loc, text)) = line.split_once(' ') {
                                if let Some(tool) = super::requirements::mandatory_call(text) {
                                    if text.starts_with("Always call ")
                                        && c.forbidden.iter().any(|name| name == tool)
                                    {
                                        conflicts.push(format!(
                                            "{loc} requires {tool} but this test forbids it"
                                        ));
                                    }
                                }
                            }
                        }
                        for (i, field) in c.fields.iter().enumerate() {
                            let requirement = c
                                .links
                                .iter()
                                .find(|l| l.method == "fields" && l.index == i)
                                .and_then(|link| {
                                    self.linked().find(|r| r["id"] == link.requirement)
                                });
                            let supported =
                                requirement.is_some_and(|r| self.supports_field(i, r, &lines));
                            if !supported {
                                conflicts.push(format!("Output field {:?} has no supporting source name in a linked output declaration. Edit it or clarify its requirement",field.field));
                            }
                        }
                    }
                }
            }
        }
        Ok(conflicts)
    }
    fn ensure_resolved(&self, negative_input: bool) -> Result<(), String> {
        if let Some(issue) = &self.issue {
            return Err(format!("Unresolved output format. Run agc review --resolve {issue} --choice exact or choose custom with --value"));
        }
        let conflicts = self.check_rules(negative_input)?;
        if !conflicts.is_empty() {
            return Err(format!("Source conflict {conflicts:?}. Resolve the listed conflicts in agc review before acceptance."));
        }
        if self.candidate.basis == "unresolved" {
            return Err("resolve this rule via Edit before accepting".into());
        }
        Ok(())
    }
    pub fn fixture(&self) -> Result<Value, String> {
        let c = &self.candidate;
        if !valid_id(&self.agent)
            || !valid_id(&c.id)
            || c.id.len() > 96
            || c.description.trim().is_empty()
            || c.why.trim().is_empty()
            || c.source.trim().is_empty()
            || !matches!(c.basis.as_str(), "inferred" | "documented" | "unresolved")
            || c.messages.is_empty()
            || c.messages.iter().any(|m| {
                m.content.trim().is_empty() || !matches!(m.role.as_str(), "user" | "assistant")
            })
        {
            return Err("invalid candidate ID, rationale, basis or messages".into());
        }
        if c.required
            .iter()
            .chain(&c.forbidden)
            .any(|name| !self.tools.contains(name))
            || c.required.iter().any(|name| c.forbidden.contains(name))
            || c.contains.iter().any(|s| s.trim().is_empty())
        {
            return Err("unknown tool, contradictory requirement or empty assertion".into());
        }
        let mut mocked = BTreeSet::new();
        for mock in &c.mocks {
            let stub: MockStub =
                serde_json::from_value(mock.clone()).map_err(|_| "invalid mock")?;
            if mock.as_object().is_none_or(|m| {
                m.keys()
                    .any(|k| !matches!(k.as_str(), "tool" | "response" | "error"))
            }) || !self.tools.contains(&stub.tool)
                || !mocked.insert(stub.tool)
                || stub.error.is_some() == stub.response.is_some()
            {
                return Err("ambiguous or unknown mock".into());
            }
        }
        let mut expected = json!({});
        if let Some(d) = &c.decision {
            d.validate()?;
            expected["decision"] = json!(d);
        }
        if let Some(value) = &c.equals {
            if value.trim().is_empty() || !c.contains.is_empty() {
                return Err("Use a single nonempty equals value or contains checks".into());
            }
            expected["output"] = json!([{"kind":"equals","value":value}]);
        }
        if !c.required.is_empty() {
            expected["tool_sequence"] = json!(c
                .required
                .iter()
                .map(|t| json!({"tool":t}))
                .collect::<Vec<_>>());
        }
        if !c.forbidden.is_empty() {
            expected["forbidden_tools"] = json!(c.forbidden);
        }
        if !c.contains.is_empty() {
            expected["output"] = json!(c
                .contains
                .iter()
                .map(|s| json!({"kind":"contains","value":s}))
                .collect::<Vec<_>>());
        }
        if !c.fields.is_empty() {
            if c.literal() || c.decision.is_some() {
                return Err(
                    "Use JSON fields separately from whole-reply text and decision label checks"
                        .into(),
                );
            }
            let mut seen = BTreeSet::new();
            if c.fields.len() > 12
                || c.fields.iter().any(|f| {
                    f.field.trim().is_empty() || f.value.trim().is_empty() || !seen.insert(&f.field)
                })
            {
                return Err(
                    "Use up to 12 distinct JSON fields with nonempty expected values".into(),
                );
            }
            expected["output"] = json!(c
                .fields
                .iter()
                .map(|f| json!({"kind":"equals","field":f.field,"value":f.value}))
                .collect::<Vec<_>>());
        }
        if !c.behavior.is_empty() {
            let mut seen = BTreeSet::new();
            if c.behavior.len() > 12
                || c.behavior
                    .iter()
                    .any(|v| v.trim().is_empty() || !seen.insert(v.trim()))
            {
                return Err("Use up to 12 distinct nonempty behavior criteria".into());
            }
            let weight = 1.0 / c.behavior.len() as f64;
            expected["rubric"] = json!(c.behavior.iter().enumerate().map(|(i,criterion)|
                json!({"id":format!("behavior-{}",i+1),"description":criterion,"weight":weight})
            ).collect::<Vec<_>>());
        }
        if expected == json!({}) && c.basis != "unresolved" {
            return Err("at least one assertion is required".into());
        }
        let severity = match c.severity.as_str() {
            "critical" => "P0",
            "high" => "P1",
            "medium" => "P2",
            "low" => "P3",
            _ => return Err("invalid severity".into()),
        };
        let suite = self.agent.to_ascii_lowercase().replace('_', "-");
        if !super::super::fixture_utils::is_kebab_case(&suite) {
            return Err("Use a kebab-case agent name".into());
        }
        let execution_id = self
            .analysis
            .as_ref()
            .and_then(|a| a["execution_id"].as_str())
            .unwrap_or(&c.id);
        let value = json!({"schema_version":1,"skill_or_agent":suite,"cases":[{"id":format!("{}/{}",suite,execution_id),"description":c.description,"tags":c.tags,"severity":severity,"input":{"messages":c.messages},"expected":expected}]});
        if !validate_fixture_value(&value, SchemaLocation::Default)
            .map_err(|e| e.to_string())?
            .is_empty()
        {
            return Err("candidate failed embedded fixture schema".into());
        }
        serde_json::from_value::<crate::core::models::FixtureFile>(value.clone())
            .map_err(|e| e.to_string())?;
        Ok(value)
    }
}

pub(super) fn persist(path: &Path, body: &impl Serialize, replace: bool) -> Result<(), String> {
    checked(path)?;
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temp, body).map_err(|e| e.to_string())?;
    if replace {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}

const DRAFTS: &str = ".agc/drafts";
// Compare formatting only within a single linked requirement. Different
// labels alone are expected. Whether variation is allowed needs review.
fn flag_format_differences(id: &str, drafts: &mut [Draft]) {
    let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (index, draft) in drafts.iter().enumerate() {
        let c = &draft.candidate;
        let Some(reply) = &c.equals else { continue };
        let Some(link) = c.links.iter().find(|l| l.method == "equals") else {
            continue;
        };
        let Some(label) = c.decision.as_ref().map(|d| d.value.as_str()).or_else(|| {
            let first = reply
                .split(|ch: char| !ch.is_ascii_uppercase() && ch != '_')
                .next()?;
            (!first.is_empty()
                && reply
                    .replace(first, "")
                    .chars()
                    .all(|ch| ch.is_whitespace() || "!.,?".contains(ch)))
            .then_some(first)
        }) else {
            continue;
        };
        if !label.is_empty() && reply.contains(label) {
            groups
                .entry(link.requirement.clone())
                .or_default()
                .push((index, reply.replace(label, "{label}")));
        }
    }
    for (rid, cases) in groups {
        if cases.iter().all(|(_, shape)| shape == &cases[0].1) {
            continue;
        }
        for (index, _) in cases {
            let draft = &mut drafts[index];
            draft.issue = Some(format!("{id}-{rid}-output"));
            let sources = draft
                .linked()
                .find(|r| r["id"] == rid)
                .map(|r| r["sources"].clone())
                .unwrap_or_default();
            if let Some(a) = &mut draft.analysis {
                a["conflicting_sources"] = sources;
            }
        }
    }
}

pub(super) fn save(id: &str, drafts: &mut [Draft], conflict: bool) -> Result<Vec<String>, String> {
    if !conflict {
        flag_format_differences(id, drafts);
    }
    let mut saved = Vec::with_capacity(drafts.len());
    let dir = Path::new(DRAFTS).join(id);
    checked(&dir)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (n, draft) in drafts.iter_mut().enumerate() {
        if conflict && (draft.candidate.literal() || draft.candidate.decision.is_some()) {
            draft.issue = Some(format!("{id}-output"));
        }
        let draft_id = format!("{id}-{n}");
        persist(&dir.join(format!("{draft_id}.draft")), draft, false)?;
        saved.push(draft_id);
    }
    Ok(saved)
}

fn accept(draft: &Draft, id: &str, negative_input: bool) -> Result<(), String> {
    draft.ensure_resolved(negative_input)?;
    draft.validate_links(true)?;
    let fixture = draft.fixture()?;
    let fixtures = Path::new(".agc/fixtures");
    let mocks = Path::new(".agc/mocks");
    for dir in [fixtures, mocks] {
        checked(dir)?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        for item in walkdir::WalkDir::new(dir) {
            let entry = item.map_err(|e| e.to_string())?;
            let path = entry.path();
            checked(path)?;
            if !entry.file_type().is_file() {
                continue;
            }
            match path.extension().and_then(|x| x.to_str()) {
                Some("yaml" | "yml" | "toml") if dir == fixtures => {
                    if load_fixture(path)
                        .map_err(|e| e.to_string())?
                        .cases
                        .iter()
                        .any(|case| {
                            case.id.0 == fixture["cases"][0]["id"]
                                || (draft.register().is_some()
                                    && json!(case.input.messages)
                                        == json!(draft.candidate.messages))
                        })
                    {
                        return Err(
                            "case ID already accepted. Edit the proposal or keep the existing case"
                                .into(),
                        );
                    }
                }
                Some("json") if dir == mocks => {
                    let existing: Vec<MockStub> =
                        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                            .map_err(|e| e.to_string())?;
                    if existing
                        .iter()
                        .any(|stub| draft.candidate.mocks.iter().any(|m| m["tool"] == stub.tool))
                    {
                        return Err("existing mock for this tool. Edit to remove overlap".into());
                    }
                }
                _ => (),
            }
        }
    }
    let mock = mocks.join(format!("{id}.json"));
    if !draft.candidate.mocks.is_empty() {
        persist(&mock, &draft.candidate.mocks, false)?;
    }
    // JSON is also YAML. Keep exactly the reviewed types, including literal strings.
    let result = persist(&fixtures.join(format!("{id}.yaml")), &fixture, false);
    if result.is_err() && !draft.candidate.mocks.is_empty() {
        fs::remove_file(mock).map_err(|e| e.to_string())?;
    }
    result
}

fn external(draft: &mut Draft, path: &Path) -> Result<(), String> {
    let editor = std::env::var("EDITOR").map_err(|_| "set EDITOR to an editor executable")?;
    let mut temp = tempfile::Builder::new()
        .suffix(".json")
        .tempfile()
        .map_err(|e| e.to_string())?;
    temp.write_all(&serde_json::to_vec_pretty(&draft.candidate).unwrap())
        .map_err(|e| e.to_string())?;
    if !std::process::Command::new(editor)
        .arg(temp.path())
        .status()
        .map_err(|e| e.to_string())?
        .success()
    {
        return Err("editor exited unsuccessfully".into());
    }
    draft.original.get_or_insert_with(|| json!(draft.candidate));
    draft.candidate = serde_json::from_slice(&fs::read(temp.path()).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    draft.validate_links(false)?;
    draft.fixture()?;
    persist(path, draft, true)
}

enum ReviewAction {
    Accept,
    Edit,
    Reject,
    Skip,
    Quit,
}

fn review_action(draft: &Draft) -> Result<ReviewAction, String> {
    loop {
        let choice = ask("[A]ccept [E]dit [R]eject [S]kip [V]iew JSON [Q]uit")?;
        match choice.to_ascii_lowercase().as_str() {
            "a" => return Ok(ReviewAction::Accept),
            "e" => return Ok(ReviewAction::Edit),
            "r" => return Ok(ReviewAction::Reject),
            "s" => return Ok(ReviewAction::Skip),
            "q" => return Ok(ReviewAction::Quit),
            "v" => eprintln!("{:#}", json!(draft)),
            "" => continue,
            _ => eprintln!("Choose one of the letters in brackets."),
        }
    }
}

pub(super) fn load_pending() -> Result<Vec<Pending>, String> {
    checked(Path::new(DRAFTS))?;
    if !Path::new(DRAFTS).try_exists().map_err(|e| e.to_string())? {
        return Ok(vec![]);
    }
    let mut pending: Vec<(String, PathBuf, Draft)> = vec![];
    for entry in walkdir::WalkDir::new(DRAFTS)
        .max_depth(2)
        .sort_by_file_name()
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        checked(path)?;
        if !entry.file_type().is_file() || !path.extension().is_some_and(|x| x == "draft") {
            continue;
        }
        let id = path
            .file_stem()
            .unwrap()
            .to_str()
            .ok_or("invalid draft ID")?
            .to_owned();
        if !valid_id(&id)
            || pending.iter().any(|p| p.0 == id)
            || entry.metadata().map_err(|e| e.to_string())?.len() > 1024 * 1024
        {
            return Err("invalid draft file".into());
        }
        let mut draft: Draft = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        draft.fixture()?;
        draft.refresh_support();
        pending.push((id, path.to_owned(), draft));
    }
    Ok(pending)
}

pub fn run(args: ReviewArgs, json_mode: bool) -> Result<(), String> {
    let skill = super::skill_name()?;
    let project = if skill.is_none() {
        Some(super::load()?)
    } else {
        None
    };
    checked(Path::new(DRAFTS))?;
    if !Path::new(DRAFTS).exists() {
        if args.clarify.is_some()
            || args.discovery.is_some()
            || args.resolve.is_some()
            || !args.accept.is_empty()
            || !args.reject.is_empty()
        {
            return Err("No pending scenarios. Run agc discover".into());
        }
        println!("[]");
        return Ok(());
    }
    let mut pending = load_pending()?;
    for (_, _, draft) in &pending {
        if let Some(name) = &skill {
            if &draft.agent != name || !draft.tools.is_empty() {
                return Err("Expected output-only proposals for this skill".into());
            }
        } else if !project
            .as_ref()
            .is_some_and(|p| p.agents.contains_key(&draft.agent))
        {
            return Err("draft belongs to an unknown agent".into());
        }
    }
    if let Some(key) = args.clarify {
        let (group, rid) = key.split_once('.').ok_or("Expected REGISTER.REQUIREMENT")?;
        let decision = args.decision.unwrap();
        let reason = args.reason.unwrap();
        if reason.trim().is_empty() || decision.trim().is_empty() {
            return Err("Record a decision and rationale".into());
        }
        let mut updates = vec![];
        for (_, path, d) in &mut pending {
            if !d.register().is_some_and(|r| r["id"] == group) {
                continue;
            }
            let reg = &mut d.analysis.as_mut().unwrap()["register"];
            let r = reg["requirements"]
                .as_array_mut()
                .ok_or("Invalid register")?
                .iter_mut()
                .find(|r| r["id"] == rid)
                .ok_or("Unknown requirement")?;
            let previous = r.clone();
            r["previous"] = previous;
            r["classification"] = json!("developer-defined");
            r["interpretation"] = json!(decision);
            r["rationale"] = json!(reason);
            if d.candidate.basis == "unresolved"
                && d.candidate.links.iter().any(|l| l.requirement == rid)
                && d.linked().all(|r| {
                    matches!(
                        r["classification"].as_str(),
                        Some("documented" | "developer-defined" | "inferred")
                    )
                })
            {
                d.candidate.basis = "inferred".into()
            }
            d.validate_links(false)?;
            d.fixture()?;
            d.rule_conflicts()?;
            updates.push((path, d));
        }
        if updates.is_empty() {
            return Err("No matching pending register".into());
        }
        for (path, d) in &updates {
            persist(path, d, true)?
        }
        println!("{}", json!({"updated":updates.len(),"requirement":key}));
        return Ok(());
    }
    if let Some(group) = args.discovery {
        let (old, new) = args
            .rename_field
            .as_deref()
            .and_then(|s| s.split_once('='))
            .filter(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty() && a != b)
            .ok_or("Use --rename-field OLD=NEW with two different field names")?;
        let mut changed = Vec::new();
        for (id, path, draft) in &mut pending {
            if path
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                != Some(&group)
            {
                continue;
            }
            let before = json!(draft.candidate);
            let mut edited = false;
            for message in &mut draft.candidate.messages {
                if message.role != "user" {
                    continue;
                }
                let Some((prefix, mut input)) = super::inputs::review_input(
                    draft.analysis.as_ref().unwrap_or(&Value::Null),
                    &message.content,
                ) else {
                    continue;
                };
                if !super::inputs::rename(&mut input, old, new).map_err(|e| format!("{id}: {e}"))? {
                    continue;
                }
                message.content = format!("{prefix}{input}");
                edited = true;
            }
            if edited {
                draft.original.get_or_insert(before);
                draft.fixture()?;
                changed.push((id, path, draft));
            }
        }
        if changed.is_empty() {
            return Err("No matching JSON user input fields. Check agc review --list".into());
        }
        for (_, path, draft) in &changed {
            persist(path, draft, true)?;
        }
        println!(
            "{}",
            json!({"discovery":group,"updated":changed.len(),"from":old,"to":new})
        );
        return Ok(());
    }
    let interactive = !json_mode
        && args.accept.is_empty()
        && args.reject.is_empty()
        && args.resolve.is_none()
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var_os("CI").is_none();
    if let Some(issue) = args.resolve.as_deref() {
        let n = resolve(
            &mut pending,
            issue,
            args.choice.as_deref().unwrap(),
            args.value.as_deref(),
            false,
        )?;
        println!("{}", json!({"resolved":issue,"updated":n}));
        return Ok(());
    }
    if interactive && !args.list {
        let issues = pending
            .iter()
            .filter_map(|p| p.2.issue.clone())
            .collect::<BTreeSet<_>>();
        for issue in issues {
            let group = pending
                .iter()
                .filter(|p| p.2.issue.as_ref() == Some(&issue))
                .collect::<Vec<_>>();
            heading("Clarify requirements");
            eprintln!("{} scenarios need review for possible output format conflicts at {}. Choose the reviewed format.",group.len(),string_list(&group[0].2.analysis.as_ref().unwrap_or(&Value::Null)["conflicting_sources"]));
            let choice = ask("1  Exact label  2  Custom format  S  Skip  Q  Quit")?;
            let value = match choice.to_lowercase().as_str() {
                "q" => return Ok(()),
                "1" => None,
                "2" => Some(ask(
                    "Exact template with {label} placeholders (JSON string for newlines)",
                )?),
                _ => continue,
            };
            let value = value.map(|s| serde_json::from_str::<String>(&s).unwrap_or(s));
            resolve(
                &mut pending,
                &issue,
                if value.is_some() { "custom" } else { "exact" },
                value.as_deref(),
                true,
            )?;
        }
    }
    if args.list || (!interactive && args.accept.is_empty() && args.reject.is_empty()) {
        println!(
            "{}",
            json!(pending
                .iter()
                .map(|(id, _, draft)| Ok(
                    json!({"id":id,"provenance":if draft.register().is_some(){"register"}else{"unavailable"},"linked":draft.linked().collect::<Vec<_>>(),"draft":draft,"tool_check_scope":(!draft.tools.is_empty()).then_some(super::super::view::TOOL_SCOPE),"observation_errors":draft.observation_errors(),"methods":draft.candidate.methods(),"requires_literal_reason":draft.candidate.literal(),"input_assumptions":draft.input_assumptions(),"rule_conflicts":draft.rule_conflicts()?})
                ))
                .collect::<Result<Vec<_>, String>>()?)
        );
        return Ok(());
    }
    if args.literal_reason.is_some() && args.accept.len() != 1 {
        return Err("Use --literal-reason with exactly one --accept ID".into());
    }
    if args.negative_input && args.accept.len() != 1 {
        return Err("Use --negative-input with exactly one --accept ID".into());
    }
    for key in args.accept.iter().chain(&args.reject) {
        if !pending.iter().any(|p| p.0 == *key) {
            return Err(format!("unknown review ID {key:?}. Run agc review --list"));
        }
    }
    // A short requirement ID is meaningful only within its own register.
    if !args.confirm.is_empty() {
        let selected: Vec<_> = pending
            .iter()
            .filter(|(id, _, _)| args.accept.contains(id))
            .map(|(_, _, d)| d)
            .collect();
        let registers: BTreeSet<_> = selected
            .iter()
            .filter_map(|d| d.register()?["id"].as_str())
            .collect();
        if registers.len() != 1 {
            return Err("Use --confirm with proposals from one register at a time".into());
        }
        for id in &args.confirm {
            if !selected.iter().any(|d| {
                d.linked()
                    .any(|r| d.needs_confirmation(r) && r["id"] == *id)
            }) {
                return Err(format!(
                    "No linked inference {id:?} in the selected proposals"
                ));
            }
        }
    }
    for (id, _, draft) in &mut pending {
        if args.accept.contains(id) {
            if draft.register().is_some() {
                let confirmed: Vec<_> = draft
                    .linked()
                    .filter(|r| {
                        draft.needs_confirmation(r) && args.confirm.iter().any(|id| r["id"] == *id)
                    })
                    .map(|r| r["id"].clone())
                    .collect();
                draft.analysis.as_mut().unwrap()["register"]["confirmed"] = json!(confirmed);
                draft.validate_links(true)?;
            }
            draft.ensure_resolved(args.negative_input)?;
            draft
                .candidate
                .confirm_literal(args.literal_reason.as_deref())?
        }
    }
    let mut changes = vec![];
    let total = pending.len();
    'scenarios: for (index, (id, path, mut draft)) in pending.into_iter().enumerate() {
        let mut negative_input = args.negative_input;
        let mut reason = args.literal_reason.clone();
        let decision = if interactive {
            loop {
                let c = &draft.candidate;
                heading(&format!("Review  {} of {total}", index + 1));
                eprintln!(
                    "{}\nPriority  {}\nBasis  {}\nSource  {} {}\nWhy this matters  {}",
                    safe(&c.description),
                    safe(&c.severity),
                    safe(&c.basis),
                    safe(&c.source),
                    match draft.source_verified {
                        Some(true) => "(location found, verify the interpretation)",
                        _ => "(unverified)",
                    },
                    safe(&c.why)
                );
                if draft.register().is_none() {
                    eprintln!("Requirement provenance unavailable")
                }
                for r in draft.linked() {
                    eprintln!(
                        "Requirement  {}  {}",
                        safe(r["id"].as_str().unwrap_or_default()),
                        safe(r["interpretation"].as_str().unwrap_or_default())
                    );
                    for (key, label) in [
                        ("classification", "Basis"),
                        ("conditions", "When"),
                        ("rationale", "Reason"),
                        ("observation", "Observe"),
                    ] {
                        if let Some(text) = r[key].as_str().filter(|s| !s.is_empty()) {
                            eprintln!("  {label}  {}", safe(text));
                        }
                    }
                    if draft.needs_confirmation(r) {
                        eprintln!("  Confirm that the cited instructions support these checks.");
                    }
                    let refs = string_list(&r["sources"]);
                    if !refs.is_empty() {
                        eprintln!("  Sources  {refs}");
                    }
                }
                for l in &c.links {
                    eprintln!(
                        "{} {} #{}  {}",
                        safe(&l.requirement),
                        safe(&l.method),
                        l.index + 1,
                        safe(&l.justification)
                    )
                }
                if let Some(issue) = &draft.issue {
                    eprintln!("Unresolved  {}", safe(issue))
                }
                for error in draft.observation_errors() {
                    eprintln!("Unverified  {}", safe(&error));
                }
                for note in draft.input_assumptions() {
                    eprintln!("Input structure inferred  {}", safe(&note));
                }
                for conflict in draft.rule_conflicts()? {
                    eprintln!(
                        "Source conflict  {}. Edit before accepting.",
                        safe(&conflict)
                    )
                }
                for m in &c.messages {
                    eprintln!("Given  {}", safe(&m.role));
                    if let Ok(input @ (Value::Object(_) | Value::Array(_))) =
                        serde_json::from_str(&m.content)
                    {
                        eprintln!(
                            "  {}  {}",
                            super::discover::json_type(&input),
                            display_value(&input)
                        );
                        let mut fields = std::collections::BTreeMap::new();
                        super::inputs::fields(&input, "", &mut fields);
                        eprintln!("Confirm input fields and types. To rename a field across this group, quit and run agc review --discovery {} --rename-field OLD=NEW",safe(path.parent().and_then(Path::file_name).and_then(|v|v.to_str()).unwrap_or_default()));
                        for (k, v) in fields {
                            let kind = super::discover::json_type(v);
                            let analysis = draft.analysis.as_ref().unwrap_or(&Value::Null);
                            let note = safe(&super::inputs::field_note(analysis, &k, kind).1);
                            eprintln!("  {}  {}  ({kind}, {note})", safe(&k), display_value(v))
                        }
                    } else {
                        eprintln!("  {}", safe(&m.content));
                    }
                }
                for method in c.methods() {
                    eprintln!(
                        "{}",
                        super::super::view::wrap(method, console::Term::stderr().size().1 as usize)
                    );
                }
                for f in &c.fields {
                    eprintln!("JSON field  {:?} must equal {:?}", f.field, f.value);
                }
                for criterion in &c.behavior {
                    eprintln!("Behavior  {}", safe(criterion));
                }
                c.show_reply_examples();
                for v in &c.contains {
                    eprintln!("Must contain  {v:?}")
                }
                if !c.required.is_empty() {
                    eprintln!("Required calls in order  {}", names(&c.required, " → "))
                }
                if !draft.tools.is_empty() {
                    eprintln!("{}", super::super::view::TOOL_SCOPE)
                }
                if !c.forbidden.is_empty() {
                    eprintln!("Forbidden calls  {}", names(&c.forbidden, ", "))
                }
                for m in &c.mocks {
                    show_mock(m);
                }
                match review_action(&draft)? {
                    ReviewAction::Edit => edit(&mut draft, &path)?,
                    ReviewAction::Accept => {
                        if !draft.rule_conflicts()?.is_empty()
                            && draft.check_rules(true)?.is_empty()
                        {
                            negative_input = matches!(
                                ask(
                                    "Keep this invalid input as a deliberate negative test? [y/N]"
                                )?
                                .to_lowercase()
                                .as_str(),
                                "y" | "yes"
                            );
                            if !negative_input {
                                continue;
                            }
                        }
                        reason = if c.literal() {
                            Some(ask("Why must the wording match literally? Leave blank to keep reviewing.")?)
                        } else {
                            None
                        };
                        if let Err(message) = c.confirm_literal(reason.as_deref()) {
                            eprintln!("{message}");
                            continue;
                        }
                        let inferred = draft
                            .linked()
                            .filter(|r| draft.needs_confirmation(r))
                            .map(|r| r["id"].clone())
                            .collect::<Vec<_>>();
                        if !inferred.is_empty() {
                            if !matches!(
                                ask(&format!(
                                    "Confirm inferred requirements and checks for {}? [y/N]",
                                    json!(inferred)
                                ))?
                                .to_lowercase()
                                .as_str(),
                                "y" | "yes"
                            ) {
                                continue;
                            }
                            draft.analysis.as_mut().unwrap()["register"]["confirmed"] =
                                json!(inferred);
                        }
                        if let Err(e) = draft.validate_links(true) {
                            eprintln!("{e}");
                            continue;
                        }
                        break Some("accepted");
                    }
                    ReviewAction::Reject => break Some("rejected"),
                    ReviewAction::Skip => break None,
                    ReviewAction::Quit => break 'scenarios,
                }
            }
        } else if args.accept.contains(&id) {
            Some("accepted")
        } else if args.reject.contains(&id) {
            Some("rejected")
        } else {
            None
        };
        if let Some(action) = decision {
            let archive = path.with_extension(action);
            checked(&archive)?;
            if archive.exists() {
                return Err("review record already exists".into());
            }
            if action == "accepted" {
                if negative_input {
                    draft.ensure_resolved(true)?;
                    if draft.rule_conflicts()?.is_empty() {
                        return Err("No input schema conflict. Omit --negative-input".into());
                    }
                    draft.analysis.as_mut().unwrap()["reviewed_negative_input"] = json!(true);
                    persist(&path, &draft, true)?;
                }
                draft.candidate.confirm_literal(reason.as_deref())?;
                if let Some(reason) = reason {
                    let analysis = draft
                        .analysis
                        .get_or_insert_with(|| json!({}))
                        .as_object_mut()
                        .ok_or("Invalid draft analysis")?;
                    analysis.insert("reviewed_literal_reason".into(), json!(reason.trim()));
                    persist(&path, &draft, true)?;
                }
                if draft.register().is_some() {
                    let fixture = draft.fixture()?;
                    let digest = super::discover::reader::hash(
                        serde_json::to_vec_pretty(&fixture).map_err(|e| e.to_string())?,
                    );
                    draft.analysis.as_mut().unwrap()["fixture_sha256"] = json!(digest);
                    persist(&path, &draft, true)?;
                }
                accept(&draft, &id, negative_input)?;
            }
            fs::rename(path, archive).map_err(|e| e.to_string())?;
            changes.push(json!({"id":id,"decision":action}));
        }
    }
    if interactive {
        heading("Review summary");
        let accepted = changes
            .iter()
            .filter(|c| c["decision"] == "accepted")
            .count();
        eprintln!(
            "{accepted} accepted · {} rejected · {} pending",
            changes.len() - accepted,
            total - changes.len()
        );
        if total > changes.len() {
            eprintln!("Resume pending scenarios with agc review.");
        }
        if accepted > 0 {
            let runs = super::super::profile::resolve("generator", None, None)?.runs;
            let attempts = accepted * runs as usize;
            eprintln!("Review saved. New scenarios × rotations  {accepted} × {runs} = {attempts} attempts. Next  agc carousel");
        } else if total == changes.len() {
            eprintln!("No new tests accepted. Run agc discover to propose more or agc carousel to run existing tests.");
        }
    } else {
        println!("{}", json!({"changes":changes}));
    }
    Ok(())
}

type Pending = (String, PathBuf, Draft);
fn resolve(
    pending: &mut [Pending],
    issue: &str,
    choice: &str,
    value: Option<&str>,
    interactive: bool,
) -> Result<usize, String> {
    let template = match (choice, value) {
        ("exact", None) => "{label}",
        ("custom", Some(s)) if !s.trim().is_empty() => s,
        _ => return Err("Use --choice exact or --choice custom --value '…'".into()),
    };
    let mut updates = vec![];
    for (index, (_, _, draft)) in pending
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
        next.resolution = Some(json!({"issue":issue,"choice":choice,"template":template}));
        next.fixture()?;
        if interactive {
            eprintln!(
                "{}  {:?} → {:?}",
                safe(&draft.candidate.id),
                draft.candidate.equals,
                next.candidate.equals
            )
        }
        updates.push((index, next));
    }
    if updates.is_empty() {
        return Err("Unknown issue. Check agc review --list".into());
    }
    let count = updates.len();
    if interactive
        && !matches!(
            ask("Apply these changes? [y/N]")?.to_lowercase().as_str(),
            "yes" | "y"
        )
    {
        return Ok(0);
    }
    for (i, draft) in updates {
        persist(&pending[i].1, &draft, true)?;
        pending[i].2 = draft;
    }
    Ok(count)
}
fn edit(draft: &mut Draft, path: &Path) -> Result<(), String> {
    let mut next: Draft = serde_json::from_value(json!(draft)).map_err(|e| e.to_string())?;
    next.original.get_or_insert_with(|| json!(draft.candidate));
    let c = &mut next.candidate;
    let tools = if draft.tools.is_empty() {
        ""
    } else {
        " 4 Required tools  5 Forbidden tools  6 Simulated responses"
    };
    let list = |label| {
        ask(label).map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    };
    match ask(&format!(
        "1 Input  2 Decision  3 Exact response{tools}  7 Priority  8 JSON editor  9 Replace wording with behavior  10 Remove literal checks"
    ))?
    .as_str()
    {
        "1" => c.messages[0].content = ask("First message")?,
        "2" => {
            let value = ask("Expected decision (enter - to remove the decision check)")?;
            if value == "-" {
                c.decision = None;
            } else {
                let allowed = list("Allowed labels, comma separated")?;
                c.decision = Some(Decision { value, allowed });
            }
        }
        "3" => {
            c.equals = Some(ask("Exact response")?);
            c.contains.clear()
        }
        "4" if !tools.is_empty() => c.required = list("Tools in order, comma separated")?,
        "5" if !tools.is_empty() => c.forbidden = list("Forbidden tools, comma separated")?,
        "6" if !tools.is_empty() => {
            let tool = ask("Tool name")?;
            let response = ask("Simulated response")?;
            c.mocks.retain(|m| m["tool"] != tool);
            c.mocks.push(json!({"tool":tool,"response":response}))
        }
        "7" => c.severity = ask("low, medium, high or critical")?,
        "8" => return external(draft, path),
        "9" => {
            let criterion = ask("What must the reply accomplish? Wording may vary.")?;
            if criterion.is_empty() {
                return Ok(());
            }
            c.behavior.push(criterion);
            c.equals = None;
            c.contains.clear();
        }
        "10" => {
            if c.decision.is_none() && c.behavior.is_empty() && c.fields.is_empty()
                && c.required.is_empty() && c.forbidden.is_empty()
            {
                eprintln!("Keep at least one check. Choose 9 to describe the intended behavior.");
                return Ok(());
            }
            c.equals = None;
            c.contains.clear();
        }
        _ => return Ok(()),
    }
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
        // Reordering tools changes the observation even when the count stays the same.
        let checks = c.checks();
        c.links.retain(|l| {
            checks.contains(&(l.method.as_str(), l.index))
                && !(l.method == "required" && c.required != draft.candidate.required)
                && !(l.method == "forbidden" && c.forbidden != draft.candidate.forbidden)
                && !(l.method == "equals" && c.equals != draft.candidate.equals)
                && !(l.method == "decision" && json!(c.decision) != json!(draft.candidate.decision))
        });
        for (method, index) in checks {
            if !c
                .links
                .iter()
                .any(|l| l.method == method && l.index == index)
            {
                let requirement = ask(&format!(
                    "Supporting requirement ID for {method} #{}",
                    index + 1
                ))?;
                let justification = ask("Why does this check establish the requirement?")?;
                c.links.push(Link {
                    method: method.into(),
                    index,
                    requirement,
                    justification,
                });
            }
        }
        next.validate_links(false)?;
    }
    next.refresh_support();
    next.fixture()?;
    persist(path, &next, true)?;
    *draft = next;
    Ok(())
}

#[test]
fn wording_requires_independent_confirmation_and_a_consistent_decision() {
    let mut c: Candidate = serde_json::from_value(json!({
        "id":"deliver","description":"Route","messages":[],"severity":"medium","why":"model suggested",
        "source":"prompt.md:1","basis":"documented","contains":["deliver"]
    })).unwrap();
    assert!(c.confirm_literal(None).is_err());
    assert!(c.confirm_literal(Some("required token")).is_ok());
    c.contains.clear();
    c.decision = Some(Decision {
        value: "TRACE".into(),
        allowed: vec!["TRACE".into(), "WAIT".into()],
    });
    c.equals = Some("WAIT".into());
    assert!(c.confirm_literal(Some("code required")).is_err());
    c.equals = None;
    assert!(c.confirm_literal(None).is_ok());
}

#[test]
fn action_observations_bind_the_method_and_exact_indexed_tool() {
    let draft: Draft = serde_json::from_value(json!({
        "agent":"support","tools":["lookup","open"],
        "candidate":{"id":"check","description":"Check","messages":[],"severity":"high",
        "why":"policy","source":"policy.md:1","basis":"documented","forbidden":["lookup","open"]}
    }))
    .unwrap();
    let link = Link {
        method: "forbidden".into(),
        index: 1,
        requirement: "R01".into(),
        justification: "Observe calls".into(),
    };
    assert!(draft.observes(&link, &json!({"observation":"forbidden:open"})));
    for observation in ["required:open", "forbidden:lookup", "unavailable", "reply"] {
        assert!(!draft.observes(&link, &json!({"observation":observation})));
    }
    let reply = Link {
        method: "behavior".into(),
        index: 0,
        ..link
    };
    assert!(!draft.observes(&reply, &json!({"observation":"unavailable"})));
    assert!(!draft.observes(&reply, &json!({})));
}
