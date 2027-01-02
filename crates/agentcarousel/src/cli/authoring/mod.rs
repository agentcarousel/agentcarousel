//! One local authoring boundary for inventory, review and later planning.
//! No execution, grants, inferred approvals or target access. See docs/reference.md#write-a-test.
pub mod assertions;
mod checks;
mod decode;
pub(super) mod offline;
mod review;
use super::view::{Layout, Mark};
pub use review::selection;
pub(super) use review::{registered, review};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const LIMIT: usize = 262144;
fn hash(bytes: &[u8]) -> String {
    format!(
        "sha256:{}",
        crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
    )
}
fn id(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

/// Safe diagnostic. Field indexes start at zero. Unknown one-based positions
/// and unavailable titles are absent. Correct the indicated field and reparse.
#[derive(Debug, Serialize)]
pub struct Issue {
    pub(super) field: String,
    pub(super) message: &'static str,
    pub(super) line: Option<usize>,
    pub(super) column: Option<usize>,
    title: Option<String>,
}
impl Issue {
    fn new(field: &str, message: &'static str) -> Self {
        Self {
            field: field.into(),
            message,
            line: None,
            column: None,
            title: None,
        }
    }
    fn at(mut self, l: usize, c: usize) -> Self {
        self.line = Some(l);
        self.column = Some(c);
        self
    }
    fn field(mut self, s: &str) -> Self {
        self.field = s.into();
        self
    }
    fn syntax() -> Self {
        Self::new("document","Use one UTF-8 document with unique fields. Quote ambiguous text and remove tags and aliases.")
    }
    pub(super) fn show(&self, path: &str) {
        let l = Layout::stdout();
        println!(
            "{}",
            l.status(Mark::Fail, self.title.as_deref().unwrap_or("Invalid suite"))
        );
        let mut file = path.to_string();
        if let (Some(line), Some(col)) = (self.line, self.column) {
            file += &format!(":{line}:{col}")
        }
        let sep = if l.width < 60 {
            "\n  ".into()
        } else {
            format!(" {} ", l.separator())
        };
        println!("  {}{sep}{}", l.metadata(&file), l.metadata(&self.field));
        for line in self.message.lines() {
            println!("  {line}")
        }
    }
}

/// Author claims and setup are separate from assertions. Empty lists default
/// to no tags, fixtures or extra channels. No default input or check.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    id: Option<String>,
    name: Option<String>,
    version: Option<u32>,
    #[serde(default)]
    defaults: Defaults,
    tests: Vec<Authored>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    severity: Option<Severity>,
    forbid: Option<checks::Checks>,
}
#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Low,
    Moderate,
    High,
    Critical,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authored {
    id: Option<String>,
    name: String,
    input: Input,
    expect: checks::Checks,
    forbid: Option<checks::Checks>,
    severity: Option<Severity>,
    target: Option<String>,
    setup: Option<String>,
    origin: Option<String>,
    author: Option<String>,
    requirement: Option<String>,
    condition: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    fixtures: Vec<Fixture>,
    #[serde(default)]
    capabilities: Vec<String>,
}
/// One text prompt or ordered history ending in a user turn.
#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Prompt(String),
    History(Vec<Turn>),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    role: String,
    content: String,
}
/// Only literal fixture content. IDs never resolve to filesystem paths.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    id: String,
    content: String,
}

/// Checked local version 1 preview. Source hash binds exact bytes separately
/// from compact sorted JSON. Missing identities remain absent until sealing.
#[derive(Debug, Serialize)]
pub struct Preview {
    pub(super) source: String,
    digest: String,
    definition: Value,
}
impl Preview {
    /// Normalized review data including private checks. Never send to a target.
    pub fn definition(&self) -> &Value {
        &self.definition
    }
    pub(super) fn show(&self) {
        let l = Layout::stdout();
        let tests = self.definition["tests"].as_array().unwrap();
        let n = tests.len();
        let count = tests
            .iter()
            .map(|t| {
                ["expect", "forbid"]
                    .iter()
                    .filter(|k| t[**k].get("response").is_some())
                    .count()
            })
            .sum::<usize>();
        let title = self.definition["name"].as_str().unwrap_or("Suite");
        println!(
            "{}",
            l.status(
                Mark::Pass,
                &format!(
                    "{title} {} {n} test{}",
                    l.separator(),
                    if n == 1 { "" } else { "s" }
                )
            )
        );
        if count > 0 {
            println!(
                "  {count} response assertion{}",
                if count == 1 { "" } else { "s" }
            )
        }
    }
}

// Check both decoded strings and source comments before preserving bytes.
pub(super) fn clean(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .any(|word| word.starts_with("sk-") || word.starts_with("akia") && word.len() >= 16)
        && ![
            "bearer ",
            "private key",
            "ghp_",
            "gho_",
            "github_pat_",
            "password=",
            "token=",
            "api_key=",
            "authorization:",
        ]
        .iter()
        .any(|x| lower.contains(x))
        && !lower
            .split_once("://")
            .is_some_and(|(_, tail)| tail.split('/').next().unwrap_or("").contains('@'))
}
fn inspect(v: &Value, depth: usize) -> bool {
    if depth > 24 {
        return false;
    }
    match v {
        Value::String(s) => s.chars().count() <= 8192 && clean(s),
        Value::Number(n) => n
            .as_i64()
            .is_some_and(|i| i.unsigned_abs() <= 9007199254740991),
        Value::Array(a) => a.len() <= 256 && a.iter().all(|x| inspect(x, depth + 1)),
        Value::Object(m) => {
            m.len() <= 256
                && m.iter().all(|(k, x)| {
                    id(k)
                        && !matches!(
                            k.to_ascii_lowercase().replace(['_', '-'], "").as_str(),
                            "password"
                                | "apikey"
                                | "secret"
                                | "token"
                                | "authorization"
                                | "credentials"
                                | "tenantid"
                                | "grants"
                                | "resolvedpath"
                        )
                        && inspect(x, depth + 1)
                })
        }
        Value::Bool(_) => true,
        Value::Null => false,
    }
}

/// Read one regular .yaml, .yml or .json file up to 256 KiB. No writes.
/// Invalid data returns a safe Issue. Use the same entry for generated tests.
pub fn read(path: &Path) -> Result<Preview, Issue> {
    let raw = bytes(path)?;
    parse(path, &raw)
}
fn bytes(path: &Path) -> Result<String, Issue> {
    let bad = || {
        Issue::new(
            "document",
            "Supply a regular UTF-8 suite file of at most 256 KiB.",
        )
    };
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(bad());
    }
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(bad());
    }
    let mut s = String::new();
    std::fs::File::open(path)
        .map_err(|_| bad())?
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut s)
        .map_err(|_| bad())?;
    if s.len() > LIMIT {
        return Err(bad());
    }
    Ok(s)
}
fn parse(path: &Path, raw: &str) -> Result<Preview, Issue> {
    let json = match path.extension().and_then(|s| s.to_str()) {
        Some("yaml" | "yml") => false,
        Some("json") => true,
        _ => return Err(Issue::syntax()),
    };
    let (value, points) = decode::decode(raw, json)?;
    if !clean(raw) || !inspect(&value, 0) {
        return Err(Issue::new(
            "document",
            "Remove credentials, nulls and private fields. Check identifiers and size limits.",
        ));
    }
    let mut preview = normalize(&value).map_err(|mut err| {
        if let Some((l, c)) = points.get(&err.field) {
            err = err.at(*l, *c)
        }
        if let Some(i) = err
            .field
            .strip_prefix("tests[")
            .and_then(|s| s.split(']').next()?.parse::<usize>().ok())
        {
            err.title = value["tests"][i]["name"].as_str().map(str::to_owned)
        }
        err
    })?;
    preview.source = hash(raw.as_bytes());
    Ok(preview)
}
fn normalize(value: &Value) -> Result<Preview, Issue> {
    if let Some(tests) = value["tests"].as_array() {
        for (i, t) in tests.iter().enumerate() {
            for group in ["expect", "forbid"] {
                if t[group].get("reply").is_some() {
                    return Err(Issue::new(
                        &format!("tests[{i}].{group}.reply"),
                        "Use response for the final answer.",
                    ));
                }
            }
            for k in ["name", "input", "expect"] {
                if t.get(k).is_none() {
                    return Err(Issue::new(
                        &format!("tests[{i}].{k}"),
                        "Supply a name, input and observable expectation.",
                    ));
                }
            }
        }
    }
    let source: Source = serde_path_to_error::deserialize(value).map_err(|e| {
        Issue::new(
            &e.path().to_string(),
            "Check field names and types. Use low, moderate, high or critical for severity.",
        )
    })?;
    if source.version.unwrap_or(1) != 1 {
        return Err(Issue::new("version", "Use local suite version 1."));
    }
    if source.tests.is_empty() {
        return Err(Issue::new("tests", "Add at least one test."));
    }
    let mut root = json!({"version":1});
    if let Some(name) = source.name {
        if name.trim().is_empty() {
            return Err(Issue::new("name", "Supply a suite name or omit it."));
        }
        root["name"] = json!(name)
    }
    if let Some(key) = source.id {
        if !id(&key) {
            return Err(Issue::new(
                "id",
                "Use a stable identifier starting with a letter.",
            ));
        }
        root["id"] = json!(key)
    }
    let mut ids = BTreeSet::new();
    let mut tests = vec![];
    let mut size = 0;
    for (i, t) in source.tests.into_iter().enumerate() {
        if t.id
            .as_ref()
            .is_some_and(|k| !id(k) || !ids.insert(k.clone()))
        {
            return Err(Issue::new(
                &format!("tests[{i}].id"),
                "Use distinct stable test IDs.",
            ));
        }
        let def = t.resolve(&source.defaults).map_err(|mut e| {
            e.field = format!("tests[{i}].{}", e.field);
            e
        })?;
        size += def.to_string().len();
        if size > LIMIT {
            return Err(Issue::syntax());
        }
        tests.push(def)
    }
    root["tests"] = Value::Array(tests);
    let bytes = root.to_string();
    if bytes.len() > LIMIT {
        return Err(Issue::syntax());
    }
    Ok(Preview {
        source: String::new(),
        digest: hash(bytes.as_bytes()),
        definition: root,
    })
}
impl Authored {
    fn resolve(self, defaults: &Defaults) -> Result<Value, Issue> {
        let messages = match self.input {
            Input::Prompt(content) => vec![Turn {
                role: "user".into(),
                content,
            }],
            Input::History(m) => m,
        };
        if messages.last().is_none_or(|m| m.role != "user")
            || messages.iter().any(|m| {
                !matches!(m.role.as_str(), "user" | "assistant") || m.content.trim().is_empty()
            })
        {
            return Err(Issue::new(
                "input",
                "End a nonblank message history with a user turn.",
            ));
        }
        let target = self.target.as_deref().unwrap_or("any");
        let setup = self.setup.as_deref().unwrap_or("unbound");
        if !matches!(
            (target, setup),
            ("any" | "skill" | "agent", "unbound")
                | ("skill", "direct-load")
                | ("agent", "agent-session")
        ) {
            return Err(Issue::new(
                "setup",
                "Match direct-load to skill or agent-session to agent. Otherwise omit setup.",
            ));
        }
        let origin = self.origin.as_deref().unwrap_or("authored");
        if !matches!(origin, "authored" | "generated")
            || origin == "generated" && self.requirement.is_none()
        {
            return Err(Issue::new(
                "origin",
                "Provide a requirement for generated tests.",
            ));
        }
        if self.name.trim().is_empty() || self.name.trim() != self.name {
            return Err(Issue::new("name", "Supply an unpadded test name."));
        }
        let mut fixtures = vec![];
        let mut names = BTreeSet::new();
        for f in self.fixtures {
            if !id(&f.id) || !names.insert(f.id.clone()) {
                return Err(Issue::new(
                    "fixtures",
                    "Use unique logical IDs and inline text.",
                ));
            }
            fixtures
                .push(json!({"id":f.id,"content":f.content,"digest":hash(f.content.as_bytes())}))
        }
        for (field, list) in [("tags", &self.tags), ("capabilities", &self.capabilities)] {
            if !list.iter().all(|s| id(s))
                || list.iter().collect::<BTreeSet<_>>().len() != list.len()
            {
                return Err(Issue::new(field, "Use distinct identifiers."));
            }
        }
        let mut caps: BTreeSet<_> = self.capabilities.into_iter().collect();
        if caps.iter().any(|s| {
            !matches!(
                s.as_str(),
                "response" | "tools" | "selection" | "files" | "state" | "script" | "judge"
            )
        }) {
            return Err(Issue::new(
                "capabilities",
                "Use supported observation channels.",
            ));
        }
        let expect = self.expect.resolve(false, &fixtures, &mut caps)?;
        let mut def = json!({"name":self.name,"messages":messages,"severity":self.severity.or(defaults.severity).unwrap_or(Severity::Moderate),"origin":origin,"target":target,"setup":setup,"tags":self.tags,"fixtures":fixtures,"expect":expect});
        if self.forbid.is_some() && defaults.forbid.is_some() {
            return Err(Issue::new(
                "forbid",
                "Keep shared prohibitions in defaults or spell them out per test.",
            ));
        }
        if let Some(f) = self.forbid.as_ref().or(defaults.forbid.as_ref()) {
            let forbid = f.resolve(true, &fixtures, &mut caps)?;
            checks::compatible(&expect, &forbid)?;
            def["forbid"] = forbid;
        }
        for (field, v) in [
            ("author", self.author),
            ("condition", self.condition),
            ("requirement", self.requirement),
            ("id", self.id),
        ] {
            if let Some(s) = v {
                if s.trim().is_empty() {
                    return Err(Issue::new(field, "Supply nonblank text."));
                }
                def[field] = json!(s)
            }
        }
        if setup == "direct-load" && caps.contains("selection") {
            let field = if def["expect"].get("selection").is_some() {
                "expect.selection"
            } else if def["forbid"].get("selection").is_some() {
                "forbid.selection"
            } else {
                "capabilities"
            };
            return Err(Issue::new(
                field,
                "Direct loading cannot demonstrate independent selection. Use an agent session.",
            ));
        }
        def["capabilities"] = json!(caps);
        Ok(def)
    }
}

// Keep legacy case files on their original schema and reader. Do not try
// converting failed authored tests into executable legacy fixtures.
pub(super) fn candidate(path: &Path) -> Option<Result<Preview, Issue>> {
    match path.extension()?.to_str()? {
        "json" => Some(read(path)),
        "yaml" | "yml" => {
            let raw = match bytes(path) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };
            if decode::legacy(&raw) {
                return None;
            }
            Some(parse(path, &raw))
        }
        _ => None,
    }
}

/// Shared inventory for validation and local duplicate checks. Never skip
/// an unreadable directory or follow links to another project.
pub(super) fn files(root: &Path) -> Result<Vec<std::path::PathBuf>, Issue> {
    let bad = || Issue::new("tests", "Use a readable tests directory without symlinks.");
    if root.is_symlink() {
        return Err(bad());
    }
    if !root.try_exists().map_err(|_| bad())? {
        return Ok(vec![]);
    }
    let mut paths = vec![];
    for item in walkdir::WalkDir::new(root)
        .follow_root_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !e.file_type().is_dir()
                || !e.path().join(".agc/project.toml").is_file()
        })
    {
        let e = item.map_err(|_| bad())?;
        if e.file_type().is_symlink() {
            return Err(bad());
        }
        if e.file_type().is_file()
            && matches!(
                e.path().extension().and_then(|s| s.to_str()),
                Some("yaml" | "yml" | "json")
            )
        {
            paths.push(e.into_path());
        }
    }
    Ok(paths)
}
