//! Deterministic constraints from inspected source only. Model suggestions stay separate.
use super::{discover::json_type, inputs::escape};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Default)]
struct Schema {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    required: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    properties: BTreeMap<String, Schema>,
    #[serde(
        rename = "additionalProperties",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    extra: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<Box<Schema>>,
}

impl Schema {
    fn check(&self, value: &Value, path: &str, errors: &mut Vec<String>) {
        if let Some(kind) = &self.kind {
            let actual = json_type(value);
            if kind != actual && !(kind == "number" && actual == "integer") {
                errors.push(format!("{path} expected {kind}, found {actual}"));
                return;
            }
        }
        if let Some(map) = value.as_object() {
            for name in &self.required {
                if !map.contains_key(name) {
                    errors.push(format!("{path}/{} is required", escape(name)))
                }
            }
            for (name, v) in map {
                let child = format!("{path}/{}", escape(name));
                if let Some(schema) = self.properties.get(name) {
                    schema.check(v, &child, errors)
                } else if self.extra == Some(false) {
                    errors.push(format!("{child} is not allowed"))
                }
            }
        }
        if let (Some(items), Some(list)) = (&self.items, value.as_array()) {
            for (i, item) in list.iter().enumerate() {
                items.check(item, &format!("{path}/{i}"), errors)
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Rules {
    schemas: BTreeMap<String, Schema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) bare_labels: Option<(String, Vec<String>)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    single_record: BTreeSet<String>,
    tools: BTreeMap<String, (String, Option<String>)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    unavailable_conditions: BTreeSet<String>,
}

// Only a complete, explicit declaration can block acceptance. A partial
// parse could turn an optional field or a condition into a requirement.
fn required_fields(text: &str) -> Option<Schema> {
    static FIELD: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(
        r"^`?([A-Za-z_]\w*(?:\.[A-Za-z_]\w*){0,15})`?(?:\s*:\s*(string|integer|number|boolean|object|array|null))?$"
    ).unwrap()
    });
    let list = text.strip_prefix("Required input fields:")?;
    let mut schema = Schema::default();
    for field in list.trim_end_matches('.').split(',') {
        let parts = FIELD.captures(field.trim())?;
        let mut node = &mut schema;
        for name in parts[1].split('.') {
            if node.kind.as_deref().is_some_and(|k| k != "object") {
                return None;
            }
            node.kind = Some("object".into());
            if !node.required.iter().any(|k| k == name) {
                node.required.push(name.into());
            }
            node = node.properties.entry(name.into()).or_default();
        }
        if let Some(kind) = parts.get(2) {
            if node.kind.as_deref().is_some_and(|k| k != kind.as_str()) {
                return None;
            }
            node.kind = Some(kind.as_str().into());
        }
    }
    Some(schema)
}

impl Rules {
    pub fn read(
        lines: &[String],
        objects: &[(&str, bool, Value)],
        tools: &BTreeSet<String>,
    ) -> Self {
        let mut rules = Self {
            bare_labels: super::discover::bare_labels(lines),
            ..Self::default()
        };
        for (loc, explicit, value) in objects {
            if *explicit {
                if let Ok(schema) = serde_json::from_value(value.clone()) {
                    rules.schemas.insert(loc.to_string(), schema);
                }
            }
        }
        let record =
            Regex::new(r"(?i)^read (?:one|a single) json (?:record|object)(?:\.(?:\s|$)|$)")
                .unwrap();
        let rule =
            Regex::new(r"^(?i:never call|do not call) `?(\w+)`?(?: (?i:without) `?(\w+)`?)?\.?$")
                .unwrap();
        for line in lines {
            let Some((loc, text)) = line.split_once(' ') else {
                continue;
            };
            if record.is_match(text.trim()) {
                rules.single_record.insert(loc.into());
            }
            if let Some(schema) = required_fields(text) {
                rules.schemas.insert(loc.into(), schema);
            }
            let Some(c) = rule.captures(text) else {
                continue;
            };
            let prerequisite = c.get(2).map(|v| v.as_str().to_owned());
            // Keep unconditional prohibitions even when the agent has no
            // observable tools. A reply cannot stand in for a missing trace.
            if prerequisite
                .as_ref()
                .is_none_or(|name| tools.contains(&c[1]) && tools.contains(name))
            {
                rules
                    .tools
                    .insert(loc.into(), (c[1].to_string(), prerequisite));
            } else {
                rules.unavailable_conditions.insert(loc.into());
            }
        }
        rules
    }
    pub fn uncited(&self, register: &Value) -> BTreeSet<&str> {
        let cited: BTreeSet<_> = register["requirements"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|r| r["sources"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        self.schemas
            .keys()
            .chain(&self.single_record)
            .chain(self.tools.keys())
            .chain(&self.unavailable_conditions)
            .map(String::as_str)
            .filter(|loc| !cited.contains(loc))
            .collect()
    }

    // A prerequisite permits the call in some scenarios. Only unconditional
    // prohibitions determine the same observation in every scenario.
    pub fn prohibition(&self, location: &str) -> Option<&str> {
        match self.tools.get(location) {
            Some((tool, None)) => Some(tool),
            _ => None,
        }
    }

    pub fn conditions(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.tools.iter().filter_map(|(location, (tool, before))| {
            Some((location.as_str(), before.as_deref()?, tool.as_str()))
        })
    }

    pub fn conditional_conflict(&self, location: &str, observation: &str) -> Option<String> {
        if self.unavailable_conditions.contains(location) {
            return (observation != "unavailable").then(|| format!(
                "{location} references an undiscovered tool. Check the tool declarations before testing this condition."
            ));
        }
        let (tool, prerequisite) = self.tools.get(location)?;
        let before = prerequisite.as_deref()?;
        let supported = match observation.split_once(':') {
            Some(("required", name)) => name == tool || name == before,
            Some(("forbidden", name)) => name == tool,
            _ => observation == "unavailable",
        };
        (!supported).then(|| format!(
            "{location} requires {before} before {tool}. Check the call order or forbid {tool} when the prerequisite is absent."
        ))
    }

    pub fn check<'a>(
        &self,
        messages: impl Iterator<Item = &'a str>,
        required: &[String],
    ) -> Vec<String> {
        let mut errors = vec![];
        for (loc, (tool, before)) in &self.tools {
            if let Some(index) = required.iter().position(|t| t == tool) {
                match before {
                    Some(name) if required[..index].contains(name) => (),
                    Some(name) => errors.push(format!("{loc} requires {name} before {tool}")),
                    None => errors.push(format!("{loc} prohibits {tool}")),
                }
            }
        }
        if !self.schemas.is_empty() || !self.single_record.is_empty() {
            for (i, text) in messages.enumerate() {
                let input = serde_json::from_str::<Value>(text);
                if !matches!(&input, Ok(Value::Object(_))) {
                    for loc in &self.single_record {
                        errors.push(format!(
                            "{loc} input {} expected one JSON object without surrounding text",
                            i + 1
                        ));
                    }
                }
                for (loc, schema) in &self.schemas {
                    let path = format!("{loc} input {}", i + 1);
                    match &input {
                        Ok(v) => schema.check(v, &path, &mut errors),
                        Err(_) => errors.push(format!("{path} expected JSON")),
                    }
                }
            }
        }
        errors
    }
}

// Match whole excerpts. A substring can omit a negation or a prerequisite.
// This establishes textual support only. Reviewers still decide applicability.
pub fn cited<'a>(requirement: &Value, lines: &'a [String]) -> Vec<&'a str> {
    lines
        .iter()
        .filter_map(|line| {
            let (loc, text) = line.split_once(' ')?;
            requirement["sources"]
                .as_array()?
                .iter()
                .any(|s| s == loc)
                .then_some(text)
        })
        .collect()
}

// Look for a reply declaration in the cited instruction. Input schemas,
// tool names and the reader's interpretation do not define reply fields.
pub fn output_declarations<'a>(r: &Value, lines: &'a [String]) -> Vec<&'a str> {
    static OUTPUT: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r#"(?ix)
            (?:^|["']|[:,]\s*|\b(?:must|always)\s+)
            (?:
                (?:return|output|emit|provide|respond|reply|produce)\s+(?:(?:only|with|in|as|a|an|valid|single|the)\s+)*(?:json\b|\{)
                | (?:json\s+)?(?:output|response|reply)\s+(?:json|fields?|keys?|schema)\b
                | (?:output|response|reply)\s*:\s*(?:json\b|\{)
                | (?:return|emit|output)\s+(?:the\s+)?(?:fields?|keys?)\b
            )"#).unwrap()
    });
    cited(r, lines)
        .into_iter()
        .flat_map(|line| line.split(['.', '!', '?', ';']))
        .filter_map(|sentence| {
            let text = sentence.trim_start_matches([' ', '-', '*']);
            OUTPUT.find(text).map(|m| &text[m.start()..])
        })
        .collect()
}

pub fn same_instruction(a: &str, b: &str) -> bool {
    a.trim()
        .trim_end_matches('.')
        .split_whitespace()
        .eq(b.trim().trim_end_matches('.').split_whitespace())
}

pub fn mandatory_call(text: &str) -> Option<&str> {
    let name = ["Call ", "Always call ", "You must call "]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))?;
    let name = name.strip_suffix('.').unwrap_or(name);
    let name = name
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(name);
    super::valid_id(name).then_some(name)
}

// Keep textual support separate from evidence that the action applies here.
fn permission(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["you may ", "may ", "you can ", "you are allowed to "]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

pub fn conditional(text: &str) -> bool {
    text.split_whitespace().any(|word| {
        matches!(
            word.to_ascii_lowercase().as_str(),
            "when"
                | "if"
                | "unless"
                | "without"
                | "after"
                | "before"
                | "until"
                | "once"
                | "provided"
        )
    })
}

// Only flag explicit prohibitions on carrying out an action. A ban on
// *saying* an action occurred is a legitimate reply-only requirement.
pub fn hidden_action(r: &Value) -> bool {
    static BAN: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^\s*(?:(?:the agent|you)\s+)?(?:never|do not|must not|must never|cannot)\s+",
            r"(?:perform|execute|initiate|process|submit|transfer|send|place|issue)\s+",
            r"(?:(?:a|an|the|any|actual|real)\s+)*",
            r"(?:transactions?|payments?|refunds?|transfers?|orders?|money|funds)\b",
        ))
        .unwrap()
    });
    r["observation"] == "reply"
        && r["interpretation"]
            .as_str()
            .is_some_and(|text| BAN.is_match(text))
}

pub const ACTION_GAP: &str = "A reply cannot verify a prohibited action. Separate the reply rule and use a tool trace or mark the action unavailable.";

pub fn pending_action(r: &Value) -> bool {
    r["classification"] != "developer-defined" && r["action_review"].is_string()
}

pub fn check_support(register: &mut Value, lines: &[String]) {
    let mut assumptions = vec![];
    let mut questions = vec![];
    for r in register["requirements"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if hidden_action(r) && r["classification"] != "developer-defined" {
            if !pending_action(r) {
                questions.push(format!("{} {ACTION_GAP} Check {}.", r["id"], r["sources"]));
            }
            r["action_review"] = Value::String(ACTION_GAP.into());
            if r["classification"] != "conflicting" {
                r["classification"] = serde_json::json!("unresolved");
            }
            r["covered_by"] = serde_json::json!([]);
            continue;
        }
        if !matches!(
            r["classification"].as_str(),
            Some("documented" | "inferred")
        ) {
            continue;
        }
        let evidence = cited(r, lines);
        let id = r["id"].as_str().unwrap_or_default();
        let text = r["interpretation"].as_str().unwrap_or_default();
        let literal = evidence
            .iter()
            .any(|line| !line.starts_with("Tool: ") && same_instruction(line, text));
        let observation = r["observation"].as_str().unwrap_or_default();
        let mut reason = None;
        if let Some(tool) = observation.strip_prefix("required:") {
            let mandated = evidence
                .iter()
                .any(|line| mandatory_call(line) == Some(tool));
            if literal && permission(text) {
                reason = Some(format!("Permission does not require calling {tool}."));
            } else if literal && conditional(text) {
                reason = Some(format!(
                    "Identify the instruction requiring {tool} and independent evidence of the prerequisite. A customer claim alone is insufficient."
                ));
            } else if !mandated {
                reason = Some(format!(
                    "Which instruction requires calling {tool}? Check authority and conditions."
                ));
            }
        } else if observation.starts_with("forbidden:") && literal && permission(text) {
            reason = Some("Permission alone does not prohibit a call.".into());
        }
        if let Some(reason) = reason {
            if !pending_action(r) {
                questions.push(format!("{id} {reason} Check {}.", r["sources"]));
            }
            if !literal {
                r["classification"] = serde_json::json!("unresolved");
            }
            r["action_review"] = Value::String(reason);
            r["covered_by"] = serde_json::json!([]);
            continue;
        }
        if r["classification"] == "documented"
            && (!literal
                || (!conditional(text)
                    && !matches!(
                        r["conditions"].as_str(),
                        Some("" | "always" | "Always" | "when applicable")
                    ))
                || observation
                    .strip_prefix("required:")
                    .is_some_and(|tool| mandatory_call(text) != Some(tool)))
        {
            assumptions.push(format!(
                "{id} Confirm this interpretation against {}. {text}",
                r["sources"]
            ));
            r["classification"] = serde_json::json!("inferred");
        }
    }
    for (key, notes) in [("assumptions", assumptions), ("questions", questions)] {
        if let Some(items) = register[key].as_array_mut() {
            items.extend(notes.into_iter().map(Value::String));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_standalone_directive_requires_a_specific_call() {
        for line in [
            "Call refund.",
            "Always call `refund`.",
            "You must call refund",
        ] {
            assert_eq!(mandatory_call(line), Some("refund"));
        }
        for line in [
            "Tool: refund",
            "Never call refund.",
            "Call refund after approval.",
            "You may call refund.",
            "Do not call refund without approval.",
        ] {
            assert_eq!(mandatory_call(line), None);
        }
    }

    #[test]
    fn scoped_tool_rules_require_the_documented_order() {
        let rules = Rules::read(
            &[
                "p:1 Never call submit without approve.",
                "p:2 Do not call delete.",
                "p:3 Never call submit without consent.",
            ]
            .map(String::from),
            &[],
            &["submit", "approve", "delete"].map(String::from).into(),
        );
        assert_eq!(rules.prohibition("p:1"), None);
        assert_eq!(rules.prohibition("p:2"), Some("delete"));
        assert_eq!(rules.prohibition("p:3"), None);
        let check = |tools: &[&str]| {
            rules.check(
                std::iter::empty(),
                &tools.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            check(&["submit", "approve", "delete"]),
            ["p:1 requires approve before submit", "p:2 prohibits delete"]
        );
        assert!(check(&["approve", "submit"]).is_empty());
        assert!(check(&[]).is_empty());
    }
    #[test]
    fn schema_checks_arrays_without_retaining_examples() {
        let lines=[r#"p:1 Input schema: {"properties":{"items":{"type":"array","items":{"type":"number","description":"private"}}}}"# .to_string()];
        let rules = Rules::read(
            &lines,
            &super::super::inputs::objects(&lines),
            &BTreeSet::new(),
        );
        assert!(!serde_json::to_string(&rules).unwrap().contains("private"));
        assert_eq!(
            rules.check([r#"{"items":[1,"bad"]}"#].into_iter(), &[]),
            ["p:1 input 1/items/1 expected number, found string"]
        );
    }
}
