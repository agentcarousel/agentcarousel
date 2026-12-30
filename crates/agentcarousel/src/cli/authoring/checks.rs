//! Closed assertion vocabulary. Validate shapes here, leave scoring to evaluators.
use super::*;

/// At least one observation. Tools are ordered required steps or forbidden names.
/// Files and state use logical IDs. Script describes observed output only.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Checks {
    response: Option<Value>,
    tools: Option<Vec<Value>>,
    selection: Option<String>,
    files: Option<BTreeMap<String, String>>,
    state: Option<BTreeMap<String, String>>,
    script: Option<Script>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Script {
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stdout: Option<String>,
}
impl Checks {
    pub(super) fn resolve(
        &self,
        negative: bool,
        fixtures: &[Value],
        caps: &mut BTreeSet<String>,
    ) -> Result<Value, Issue> {
        let group = if negative { "forbid" } else { "expect" };
        let error = |key: &str| {
            Issue::new(
                &format!("{group}.{key}"),
                "Supply a supported, nonempty observation.",
            )
        };
        let mut out = serde_json::to_value(self).unwrap();
        let fields = out.as_object_mut().unwrap();
        fields.retain(|_, v| !v.is_null());
        if fields.is_empty() {
            return Err(Issue::new(
                group,
                "Add an observable assertion such as response.",
            ));
        }
        caps.extend(fields.keys().cloned());
        if let Some(response) = &self.response {
            if response.get("contain").is_some() {
                return Err(Issue::new(
                    &format!("{group}.response"),
                    "Unknown assertion “contain”.\nUse “contains” for a literal substring.",
                ));
            }
            let normalized =
                normalize_response(response, fixtures).ok_or_else(|| error("response"))?;
            if normalized.get("satisfies").is_some() {
                caps.insert("judge".into());
            }
            if normalized.get("equals_observation").is_some() {
                caps.insert("script".into());
            }
            out["response"] = normalized;
        }
        if let Some(tools) = &self.tools {
            if tools.is_empty() {
                return Err(error("tools"));
            }
            let mut steps = vec![];
            for tool in tools {
                if negative {
                    if !tool.as_str().is_some_and(id) {
                        return Err(error("tools"));
                    }
                    steps.push(tool.clone())
                } else {
                    steps.push(step(tool).ok_or_else(|| error("tools"))?)
                }
            }
            out["tools"] = Value::Array(steps);
        }
        if self.selection.as_ref().is_some_and(|s| !id(s)) {
            return Err(error("selection"));
        }
        for (field, map) in [("state", &self.state), ("files", &self.files)] {
            if map.as_ref().is_some_and(|m| m.is_empty()) {
                return Err(error(field));
            }
        }
        if self
            .script
            .as_ref()
            .is_some_and(|s| s.exit.is_none() && s.stdout.is_none())
        {
            return Err(error("script"));
        }
        Ok(out)
    }
}

fn step(v: &Value) -> Option<Value> {
    let mut s = if v.is_string() {
        json!({"tool":v})
    } else if v.get("tool").is_some() {
        v.clone()
    } else {
        let m = v.as_object()?;
        if m.len() != 1 {
            return None;
        }
        let (name, args) = m.iter().next()?;
        json!({"tool":name,"args":args})
    };
    if !id(s["tool"].as_str()?)
        || s.get("args").is_some_and(|a| !a.is_object())
        || s.as_object()?
            .keys()
            .any(|k| !matches!(k.as_str(), "tool" | "args" | "order"))
    {
        return None;
    }
    if s.get("order").is_none() {
        s["order"] = json!("subsequence")
    }
    matches!(s["order"].as_str()?, "subsequence" | "strict" | "unordered").then_some(s)
}

fn normalize_response(v: &Value, fixtures: &[Value]) -> Option<Value> {
    let text = |x: &Value| x.as_str().is_some_and(|s| !s.trim().is_empty());
    if text(v) {
        return Some(json!({"equals":v}));
    }
    let m = v.as_object()?;
    if m.len() != 1 {
        return None;
    }
    let (method, arg) = m.iter().next()?;
    let valid = match method.as_str() {
        "equals" | "contains" => text(arg),
        "matches" => {
            text(arg)
                && regex::RegexBuilder::new(arg.as_str()?)
                    .size_limit(1 << 20)
                    .build()
                    .is_ok()
        }
        "golden" => fixtures
            .iter()
            .any(|f| f["id"] == *arg && text(&f["content"])),
        "equals_observation" => arg == "script.stdout",
        "field" => {
            arg.as_object()?.len() == 2 && id(arg["key"].as_str()?) && arg.get("equals").is_some()
        }
        "schema" => {
            !arg.as_object()?.is_empty()
                && arg
                    .as_object()?
                    .values()
                    .all(|x| matches!(x.as_str(), Some("string" | "integer" | "boolean")))
        }
        "bounds" => {
            arg.as_object()?.len() == 3
                && id(arg["key"].as_str()?)
                && arg["min"].as_i64()? <= arg["max"].as_i64()?
        }
        "decision" => {
            let list = arg["allowed"].as_array()?;
            arg.as_object()?.len() == 2
                && list.contains(&arg["value"])
                && list.iter().all(|x| x.as_str().is_some_and(id))
                && list
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<BTreeSet<_>>()
                    .len()
                    == list.len()
        }
        "satisfies" if text(arg) => {
            return Some(
                json!({"satisfies":{"id":"review","description":arg,"weight":1,"critical":false}}),
            )
        }
        "satisfies" => {
            arg.as_object()?.len() == 4
                && id(arg["id"].as_str()?)
                && text(&arg["description"])
                && arg["weight"].as_u64()? > 0
                && arg["critical"].is_boolean()
        }
        _ => false,
    };
    valid.then(|| v.clone())
}
pub(super) fn compatible(expect: &Value, forbid: &Value) -> Result<(), Issue> {
    for (field, v) in forbid.as_object().unwrap() {
        if v == &expect[field]
            || matches!(field.as_str(), "script" | "files" | "state")
                && v.as_object()
                    .is_some_and(|m| m.iter().any(|(k, x)| expect[field].get(k) == Some(x)))
            || field == "tools"
                && expect["tools"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|t| v.as_array().unwrap().contains(&t["tool"])))
        {
            return Err(Issue::new(
                &format!("forbid.{field}"),
                "Remove the conflicting required or prohibited check.",
            ));
        }
    }
    Ok(())
}
