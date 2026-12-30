//! Built-in integrations. Project data selects a catalog entry, never a shell command.
pub mod discover;
mod init;
pub(super) use init::next_step;
mod init_view;
mod inputs;
mod requirements;
pub mod review;
mod scan;
pub mod trust;
pub use init::{init, InitArgs};

#[derive(Debug, clap::Args)]
pub struct ScanArgs {
    #[arg(default_value = ".")]
    path: std::path::PathBuf,
}
pub fn inventory(a: ScanArgs, json: bool, verbose: bool) -> Result<(), String> {
    let report = scan::inspect(&a.path, verbose)?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&report).map_err(|e| e.to_string())?
        )
    } else {
        super::view::heading("Workspace");
        println!("{}", report.describe(Some(&a.path))?)
    }
    Ok(())
}

fn skill_name() -> Result<Option<String>, String> {
    match super::project::load()? {
        super::project::Project::Skill(_) => {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let name = cwd
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-")
                .to_ascii_lowercase();
            Ok(Some(if name.is_empty() {
                "skill".into()
            } else {
                name
            }))
        }
        super::project::Project::Framework => Ok(None),
        _ => Err("Discovery needs an instruction file or a supported framework project".into()),
    }
}
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, IsTerminal},
    path::Path,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    version: u8,
    pub agents: BTreeMap<String, Agent>,
    targets: Targets,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub framework: String,
    pub entry: String,
    #[serde(default)]
    pub adapter: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Targets {
    local: Target,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    agent: String,
    transport: String,
    #[serde(default)]
    credentials: Vec<String>,
}

struct Framework {
    id: &'static str,
    display: &'static str,
    entry: &'static str,
    source: &'static str,
    requirements: &'static str,
    fixtures: &'static str,
}
macro_rules! integration {
    ($id:literal,$name:literal,$entry:literal) => {
        Framework {
            id: $id,
            display: $name,
            entry: $entry,
            source: include_str!(concat!("../../../frameworks/", $id, "/agent.py")),
            requirements: include_str!(concat!("../../../frameworks/", $id, "/requirements.txt")),
            fixtures: include_str!(concat!("../../../frameworks/", $id, "/fixtures.yaml")),
        }
    };
}
const CATALOG: [Framework; 4] = [
    integration!("google-adk", "Google ADK", "agent:root_agent"),
    integration!("openai-agents", "OpenAI Agents SDK", "agent:agent"),
    integration!("langgraph", "LangGraph", "agent:graph"),
    integration!("http", "Local HTTP", "http://127.0.0.1:41793/agent"),
];
fn catalog(id: &str) -> Result<&'static Framework, String> {
    CATALOG
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| "Unknown framework. Run agc init --help".into())
}
fn checked(path: &Path) -> Result<(), String> {
    checked_under(Path::new("."), path)
}
pub(super) fn checked_under(root: &Path, path: &Path) -> Result<(), String> {
    let mut p = root.to_owned();
    for c in path.components() {
        if !matches!(c, std::path::Component::Normal(_)) {
            return Err("Expected a project-relative path".into());
        }
        p.push(c);
        match p.symlink_metadata() {
            Ok(m) if m.is_symlink() => return Err(format!("Refusing symlink {}", p.display())),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => (),
        }
    }
    Ok(())
}
fn valid_id(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}
fn validate_entry(id: &str, entry: &str) -> Result<(), String> {
    if id == "http" {
        let url = reqwest::Url::parse(entry).map_err(|_| "Expected a loopback URL")?;
        let host = url.host_str().unwrap_or_default();
        if !host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|i| i.is_loopback())
            || !entry.starts_with(&format!("{}://{host}", url.scheme()))
            || !matches!(url.scheme(), "http" | "https")
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("Use a literal loopback URL without credentials, query or fragment".into());
        }
    } else if !regex::Regex::new(r"^[A-Za-z_]\w*(\.[A-Za-z_]\w*)*:[A-Za-z_]\w*$")
        .unwrap()
        .is_match(entry)
    {
        return Err("Use --entry package.module:variable".into());
    }
    Ok(())
}
fn adapter(id: &str) -> String {
    if id == "http" {
        String::new()
    } else {
        format!("adapters/{}.py", id.replace('-', "_"))
    }
}
pub fn load() -> Result<Project, String> {
    let path = Path::new(".agc/project.toml");
    checked(path)?;
    let p: Project =
        toml::from_str(&fs::read_to_string(path).map_err(|e| format!("{e}. Run agc init --help"))?)
            .map_err(|_| "Invalid .agc/project.toml")?;
    let t = &p.targets.local;
    let a = p.agents.get(&t.agent).ok_or("Unknown local agent")?;
    if p.version != 1
        || t.transport
            != if a.framework == "http" {
                "http"
            } else {
                "stdio"
            }
        || t.credentials.iter().any(|k| {
            !matches!(
                k.as_str(),
                "OPENAI_API_KEY" | "GOOGLE_API_KEY" | "ANTHROPIC_API_KEY"
            )
        })
        || (a.framework == "http" && !t.credentials.is_empty())
    {
        return Err("Unsupported project version, transport or credential reference".into());
    }
    for (name, a) in &p.agents {
        catalog(&a.framework)?;
        validate_entry(&a.framework, &a.entry)?;
        if !valid_id(name) || a.adapter != adapter(&a.framework) {
            return Err("Invalid agent or adapter path".into());
        }
    }
    for d in [
        ".agc/fixtures",
        ".agc/mocks",
        ".agc/drafts",
        ".agc/adapters",
    ] {
        checked(Path::new(d))?
    }
    Ok(p)
}

fn confirm(question: &str) -> Result<(), String> {
    if !io::stdin().is_terminal() {
        return Err("An interactive terminal is required for approval".into());
    }
    eprintln!("{question} [y/N]");
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err("Cancelled".into())
    }
}
pub fn finish(result: Result<(), String>, json: bool) -> i32 {
    if let Err(e) = result {
        if json {
            println!(
                "{}",
                super::output::legacy_error("project_error", &e, "agc doctor")
            )
        }
        eprintln!("error: {}", super::view::safe(&e));
        4
    } else {
        0
    }
}
