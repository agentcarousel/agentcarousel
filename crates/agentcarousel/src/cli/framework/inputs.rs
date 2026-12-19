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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
}
