//! Inspect only the approved excerpts. Never join lines across omitted source.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn objects(lines: &[String]) -> Vec<(&str, bool, Value)> {
    let mut result = vec![];
    let mut pending = String::new();
    let mut start = "";
    let mut schema = false;
    let mut previous = None;
    for line in lines {
        let Some((location, text)) = line.split_once(' ') else {
            continue;
        };
        let Some((file, number)) = location.rsplit_once(':') else {
            continue;
        };
        let Ok(number) = number.parse::<usize>() else {
            continue;
        };
        if previous != Some((file, number)) {
            pending.clear();
        }
        previous = Some((file, number.saturating_add(1)));
        if pending.is_empty() {
            start = location;
            schema = text.starts_with("Input schema:");
            let text = ["Input schema:", "Input:", "Example input:"]
                .iter()
                .find_map(|prefix| text.strip_prefix(prefix))
                .unwrap_or(text)
                .trim();
            if !text.starts_with('{') && !(schema && text.is_empty()) {
                continue;
            }
            pending.push_str(text);
        } else {
            pending.push_str(text);
        }
        pending.push('\n');
        match serde_json::from_str::<Value>(&pending) {
            Ok(value @ Value::Object(_)) => {
                result.push((start, schema, value));
                pending.clear()
            }
            Err(e) if e.is_eof() => (),
            _ => pending.clear(),
        }
    }
    result
}

pub(super) fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

pub(super) fn fields<'a>(value: &'a Value, prefix: &str, out: &mut BTreeMap<String, &'a Value>) {
    let mut visit = |key: &str, child: &'a Value| {
        let path = format!("{prefix}/{}", escape(key));
        fields(child, &path, out);
        out.insert(path, child);
    };
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                visit(key, child)
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                visit(&index.to_string(), child)
            }
        }
        _ => (),
    }
}

pub(super) fn examples(
    objects: &[(&str, bool, Value)],
) -> BTreeMap<String, BTreeSet<&'static str>> {
    let mut hints = BTreeMap::<String, BTreeSet<_>>::new();
    for (_, schema, example) in objects {
        if *schema {
            continue;
        }
        let mut values = BTreeMap::new();
        fields(example, "", &mut values);
        for (key, value) in values {
            hints
                .entry(key)
                .or_default()
                .insert(super::discover::json_type(value));
        }
    }
    hints
}

// A trailing object is available for review only. Rules always check the
// complete message. Never search past another possible JSON container.
pub(super) fn review_input<'a>(analysis: &Value, text: &'a str) -> Option<(&'a str, Value)> {
    if let Ok(value) = serde_json::from_str(text) {
        return Some(("", value));
    }
    if analysis["rules"]["single_record"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {
        return None;
    }
    let (prefix, object) = text.split_at(text.find('{')?);
    if prefix.trim().is_empty() || prefix.contains(['}', '[', ']', '`', '"']) {
        return None;
    }
    let value: Value = serde_json::from_str(object).ok()?;
    // Deserializing repeated keys loses fields. Each member of a valid
    // object has one colon outside strings, including nested members.
    fn members(value: &Value) -> usize {
        match value {
            Value::Object(map) => map.len() + map.values().map(members).sum::<usize>(),
            Value::Array(items) => items.iter().map(members).sum(),
            _ => 0,
        }
    }
    let mut quoted = false;
    let mut bytes = object.bytes();
    let mut count = 0;
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => quoted = !quoted,
            b'\\' => {
                bytes.next();
            }
            b':' if !quoted => count += 1,
            _ => (),
        }
    }
    (count == members(&value)).then_some((prefix, value))
}

pub(super) fn rename(value: &mut Value, old: &str, new: &str) -> Result<bool, String> {
    let (parent, key) = if old.starts_with('/') {
        let (prefix, last) = old.rsplit_once('/').unwrap();
        if last.split('~').skip(1).any(|s| !s.starts_with(['0', '1']))
            || prefix
                .split('~')
                .skip(1)
                .any(|s| !s.starts_with(['0', '1']))
        {
            return Err("Invalid JSON pointer. Escape ~ as ~0 and / as ~1.".into());
        }
        (prefix, last.replace("~1", "/").replace("~0", "~"))
    } else {
        ("", old.to_owned())
    };
    let Some(Value::Object(map)) = value.pointer_mut(parent) else {
        return Ok(false);
    };
    if !map.contains_key(&key) {
        return Ok(false);
    }
    if map.contains_key(new) {
        return Err(format!("Field {new:?} already exists. No drafts changed."));
    }
    let field = map.remove(&key).unwrap();
    map.insert(new.to_owned(), field);
    Ok(true)
}

// Prose suggests concepts, never mandatory JSON names. Keep locations and
// proposed names only. In particular, alternatives are separate flags.
pub(super) fn suggestions(lines: &[String]) -> BTreeMap<String, String> {
    let flags =
        regex::Regex::new(r"(?i)\bif (\w+) (?:or|and) (\w+) (?:is|are) (?:true|false)\b").unwrap();
    let comparison =
        regex::Regex::new(r"(?i)\bthe (\w+) (\w+) or (?:the )?(\w+) (\w+) differs?\b").unwrap();
    let units = regex::Regex::new(r"(?i)\bamount in (cents|dollars|euros|pence)\b").unwrap();
    let mut hints = BTreeMap::new();
    for line in lines {
        let Some((loc, text)) = line.split_once(' ') else {
            continue;
        };
        for pair in flags.captures_iter(text) {
            for i in [1, 2] {
                hints.insert(
                    pair[i].to_owned(),
                    format!("{loc} describes separate boolean conditions"),
                );
            }
        }
        for pair in comparison.captures_iter(text) {
            for i in [1, 3] {
                hints.insert(
                    format!("{}_{}", &pair[i], &pair[i + 1]).to_lowercase(),
                    format!("{loc} compares {} {}", &pair[i], &pair[i + 1]),
                );
            }
        }
        for unit in units.captures_iter(text) {
            hints.insert(
                format!("amount_{}", unit[1].to_lowercase()),
                format!("{loc} describes an amount in {}", &unit[1]),
            );
        }
    }
    hints
}

fn declaration<'a>(schema: &'a Value, path: &str) -> Option<&'a Value> {
    let mut node = schema;
    for part in path.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        if let Some(child) = node["properties"].get(&key) {
            node = child;
        } else if node["required"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == &key))
        {
            node = &Value::Null;
        } else {
            part.parse::<usize>().ok()?;
            node = node.get("items")?;
        }
    }
    Some(node)
}

// Keep the field row short. Show the explanation once in the assumptions list.
pub(super) fn field_note(analysis: &Value, path: &str, kind: &str) -> (bool, String) {
    describe_field(analysis, path, kind, "inferred field")
}

fn describe_field(analysis: &Value, path: &str, kind: &str, inferred: &str) -> (bool, String) {
    if let Some(schemas) = analysis["rules"]["schemas"].as_object() {
        for (loc, schema) in schemas {
            if let Some(field) = declaration(schema, path) {
                return (
                    false,
                    format!(
                        "declared at {loc}, type {}",
                        field["type"].as_str().unwrap_or("unspecified")
                    ),
                );
            }
        }
    }
    let hints = if let Some(paths) = analysis.get("input_paths") {
        &paths[path]
    } else {
        &analysis["input_fields"][&path[1..]]
    };
    match hints.as_array() {
        None => (true, inferred.into()),
        Some(types) if types.iter().any(|t| t == kind) => (false, "matches example type".into()),
        Some(types) => {
            let expected = types
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" or ");
            (true, format!("different from example type {expected}"))
        }
    }
}

pub(super) fn assumptions(analysis: &Value, input: &Value) -> Vec<String> {
    let mut notes = Vec::new();
    let mut paths = BTreeMap::new();
    fields(input, "", &mut paths);
    for (path, value) in paths {
        let kind = super::discover::json_type(value);
        let (uncertain, note) = describe_field(
            analysis,
            &path,
            kind,
            "inferred field, no matching declaration or example",
        );
        if uncertain {
            notes.push(format!("{path} ({kind}) {note}"));
        }
    }
    if input.is_object()
        && analysis["rules"]["schemas"]
            .as_object()
            .is_none_or(|s| s.is_empty())
    {
        for (key, reason) in analysis["input_suggestions"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if input.get(key).is_none() {
                notes.push(format!(
                    "{}. Proposed field /{key} is absent. Check the name or confirm the omission.",
                    reason.as_str().unwrap_or_default()
                ));
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn prefixed_fields_require_an_explicit_contract_and_one_clear_object() {
        let lines = ["p:1 Read a single JSON object."].map(String::from);
        let rules = super::super::requirements::Rules::read(&lines, &[], &BTreeSet::new());
        let analysis = json!({"rules":rules});
        let text = r#"Check: {"items":[{"note":"a:b}"}]}"#;
        assert!(review_input(&Value::Null, text).is_none());
        assert_eq!(review_input(&analysis, text).unwrap().0, "Check: ");
        for invalid in [
            "No record",
            "Check: {} {}",
            "Check: [{}]",
            "Check: {} later",
            r#"Check: {"items":[{"a":1,"\u0061":2}]}"#,
            "Check: {bad}",
        ] {
            assert!(review_input(&analysis, invalid).is_none(), "{invalid}");
        }
        assert!(rules.check([" {} "].into_iter(), &[]).is_empty());
        assert_eq!(rules.check(["[]", "null", text].into_iter(), &[]).len(), 3);
        let lines = [
            "p:1 Do not read one JSON record.",
            "p:2 Read one JSON record if available.",
        ]
        .map(String::from);
        let optional = super::super::requirements::Rules::read(&lines, &[], &BTreeSet::new());
        assert!(optional.check([text].into_iter(), &[]).is_empty());
    }

    #[test]
    fn examples_preserve_nested_types_without_values_or_skipped_lines() {
        let lines = [
            "p:1 Input: {",
            "p:2 \"items\": [{\"hours\":48}],",
            "p:3 \"open\":true}",
            "p:4 {",
            "p:6 \"private\":42}",
            "p:7 Example input: {\"open\":\"yes\"}",
        ]
        .map(String::from);
        assert_eq!(
            json!(examples(&objects(&lines))),
            json!({"/items":["array"],"/items/0":["object"],"/items/0/hours":["integer"],"/open":["boolean","string"]})
        );
    }
    #[test]
    fn rename_preserves_siblings_and_prevents_collisions() {
        let mut input = json!({"items":[{"a/b":1,"qty":3}],"a/b":false});
        let original = input.clone();
        assert!(rename(&mut input, "/items/0/a~1b", "qty").is_err());
        assert_eq!(input, original);
        assert!(rename(&mut input, "/items/0/a~1b", "amount").unwrap());
        assert!(rename(&mut input, "a/b", "enabled").unwrap());
        assert_eq!(
            input,
            json!({"items":[{"amount":1,"qty":3}],"enabled":false})
        );
    }

    #[test]
    fn declared_paths_are_checked_and_examples_stay_advisory() {
        let lines = [
            "p:1 Required input fields: parcel.hours: integer, open: boolean",
            "p:2 Required input fields: agent, region if overseas",
        ]
        .map(String::from);
        let rules = super::super::requirements::Rules::read(&lines, &[], &BTreeSet::new());
        let analysis = json!({"rules": rules, "input_paths":{"/zone":["integer"]}});
        let input = json!({"parcel":{"hours":1},"open":false,"zone":"west"});
        assert!(rules
            .check([input.to_string().as_str()].into_iter(), &[])
            .is_empty());
        let notes = assumptions(&analysis, &input);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("/zone"));
        assert_eq!(
            rules.check([r#"{"parcel":{"hours":"1"}}"#].into_iter(), &[]),
            [
                "p:1 input 1/open is required",
                "p:1 input 1/parcel/hours expected integer, found string"
            ]
        );
    }

    #[test]
    fn prose_suggests_separate_inputs_without_imposing_names() {
        let lines = [
            "p:1 If sealed or returned is true, stop.",
            "p:2 Check if the original depot or original weight differs.",
        ]
        .map(String::from);
        let analysis = json!({"input_suggestions":suggestions(&lines)});
        let notes = assumptions(&analysis, &json!({"sealed_or_returned":false}));
        for key in ["sealed", "returned", "original_depot", "original_weight"] {
            assert!(notes
                .iter()
                .any(|n| n.contains(&format!("/{key} is absent"))));
        }
        let notes = assumptions(&analysis, &json!({"sealed":false,"returned":true}));
        assert!(!notes.iter().any(|n| n.contains("/sealed is absent")));
    }
}
