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
    tools: BTreeMap<String, (String, Option<String>)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    unavailable_conditions: BTreeSet<String>,
}

impl Rules {
    pub fn read(
        lines: &[String],
        objects: &[(&str, bool, Value)],
        tools: &BTreeSet<String>,
    ) -> Self {
        let mut rules = Self::default();
        for (loc, explicit, value) in objects {
            if *explicit {
                if let Ok(schema) = serde_json::from_value(value.clone()) {
                    rules.schemas.insert(loc.to_string(), schema);
                }
            }
        }
        let rule =
            Regex::new(r"^(?i:never call|do not call) `?(\w+)`?(?: (?i:without) `?(\w+)`?)?\.?$")
                .unwrap();
        for line in lines {
            let Some((loc, text)) = line.split_once(' ') else {
                continue;
            };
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
        if !self.schemas.is_empty() {
            for (i, text) in messages.enumerate() {
                let input = serde_json::from_str::<Value>(text);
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

#[cfg(test)]
mod tests {
    use super::*;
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
