//! Proposals use a deliberately narrower language than runnable fixtures.
use super::{checked, discover::ask, valid_id};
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
    /// List pending proposals as JSON without accepting any.
    #[arg(long,conflicts_with_all=["accept","reject"])]
    list: bool,
    /// Accept a pending proposal by review ID (repeatable).
    #[arg(long, conflicts_with = "reject")]
    accept: Vec<String>,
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
pub(super) struct Candidate {
    pub id: String,
    description: String,
    messages: Vec<Message>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    forbidden: Vec<String>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    pub(super) mocks: Vec<Value>,
    severity: String,
    why: String,
    source: String,
    basis: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    pub agent: String,
    pub tools: BTreeSet<String>,
    pub candidate: Candidate,
}
impl Draft {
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
        let value = json!({"schema_version":1,"skill_or_agent":suite,"cases":[{"id":format!("{}/{}",suite,c.id),"description":c.description,"tags":c.tags,"severity":severity,"input":{"messages":c.messages},"expected":expected}]});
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

fn persist(path: &Path, body: &impl Serialize, replace: bool) -> Result<(), String> {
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
pub(super) fn save(drafts: &[Draft]) -> Result<String, String> {
    let id = ulid::Ulid::new().to_string();
    let dir = Path::new(DRAFTS).join(&id);
    checked(&dir)?;
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    for (n, draft) in drafts.iter().enumerate() {
        persist(&dir.join(format!("{id}-{n}.draft")), draft, false)?;
    }
    Ok(id)
}

fn accept(draft: &Draft, id: &str) -> Result<(), String> {
    if draft.candidate.basis == "unresolved" {
        return Err("resolve this rule via Edit before accepting".into());
    }
    let fixture = draft.fixture()?;
    let fixtures = Path::new(".agc/fixtures");
    let mocks = Path::new(".agc/mocks");
    for dir in [fixtures, mocks] {
        checked(dir)?;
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
                        .any(|case| case.id.0 == fixture["cases"][0]["id"])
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

fn edit(draft: &mut Draft, path: &Path) -> Result<(), String> {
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
    draft.candidate = serde_json::from_slice(&fs::read(temp.path()).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    draft.fixture()?;
    persist(path, draft, true)
}

pub fn run(args: ReviewArgs) -> Result<(), String> {
    let project = super::load()?;
    checked(Path::new(DRAFTS))?;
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
        let draft: Draft = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if !project.agents.contains_key(&draft.agent) {
            return Err("draft belongs to an unknown agent".into());
        }
        draft.fixture()?;
        pending.push((id, path.to_owned(), draft));
    }
    let interactive = args.accept.is_empty() && args.reject.is_empty();
    if args.list || (interactive && !io::stdin().is_terminal()) {
        println!(
            "{}",
            json!(pending
                .iter()
                .map(|(id, _, draft)| json!({"id":id,"draft":draft}))
                .collect::<Vec<_>>())
        );
        return Ok(());
    }
    for key in args.accept.iter().chain(&args.reject) {
        if !pending.iter().any(|p| p.0 == *key) {
            return Err(format!("unknown review ID {key:?}. Run agc review --list"));
        }
    }
    let mut changes = vec![];
    for (id, path, mut draft) in pending {
        let decision = if interactive {
            loop {
                eprintln!("{id}\n{:#}", json!(draft));
                match ask("[A]ccept [E]dit [R]eject [S]kip [Q]uit")?
                    .to_lowercase()
                    .as_str()
                {
                    "e" => edit(&mut draft, &path)?,
                    "a" => break Some("accepted"),
                    "r" => break Some("rejected"),
                    "s" => break None,
                    "q" => return Ok(()),
                    _ => continue,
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
                accept(&draft, &id)?;
            }
            fs::rename(path, archive).map_err(|e| e.to_string())?;
            changes.push(json!({"id":id,"decision":action}));
        }
    }
    println!("{}", json!({"changes":changes}));
    Ok(())
}
