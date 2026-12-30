//! Decisions live outside the checkout. A suite, a transport and a plan have
//! different approval receipts. None can be used to approve the other two.
use super::super::permissions::*;
use super::{
    catalog::{fingerprint, hash, Catalog},
    design::Suite,
};
use crate::{
    providers::ollama::{Pin, Settings},
    runtime::contracts::ToolDefinition,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

fn default_mode() -> String {
    "all".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Kind {
    Builtin,
    GoogleAdk,
    Http,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    #[serde(default = "default_mode")]
    pub mode: String,
    pub runtime: Kind,
    pub model: Pin,
    pub options: Settings,
    pub timeout_seconds: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    pub spec: ExecutionSpec,
    pub description: String,
    pub simulated: Value,
    #[serde(default)]
    pub mocks: BTreeMap<String, Value>,
    pub prerequisites: Vec<String>,
    pub max_calls: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub agent: Option<ExecutionSpec>,
    pub tools: Vec<Rule>,
}
#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Decisions {
    pub expectations: Option<String>,
    pub requests: Option<String>,
    pub execution: Option<String>,
    pub bindings: Vec<String>,
    pub baselines: BTreeMap<String, String>,
}

pub(super) struct Store {
    pub root: PathBuf,
    pub state: PathBuf,
    pub private: PathBuf,
}

fn directory(p: &Path) -> Result<(), String> {
    if !p.exists() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(p)
            .map_err(|_| "cannot create state directory")?;
    }
    if p.is_symlink() || !p.is_dir() {
        return Err("state directory must be a real directory".into());
    }
    Ok(())
}
pub(super) fn load<T: DeserializeOwned>(p: &Path) -> Result<T, String> {
    if p.is_symlink() || !p.is_file() {
        return Err("missing or linked runtime file".into());
    }
    let mut data = vec![];
    fs::File::open(p)
        .map_err(|_| "unreadable runtime file")?
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "read error")?;
    if data.len() > 64 * 1024 * 1024 {
        return Err("runtime file too large".into());
    }
    serde_json::from_slice(&data)
        .map_err(|e| format!("invalid record at line {} column {}", e.line(), e.column()))
}
pub(super) fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|_| "invalid runtime record")?;
    write_bytes(path, &bytes)
}
pub(super) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("missing parent")?;
    if path.is_symlink() || parent.is_symlink() {
        return Err("refusing linked output".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| "cannot create output")?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| "cannot save record")?;
    file.persist(path).map_err(|_| "cannot install output")?;
    Ok(())
}

impl Store {
    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|_| "project directory unavailable")?;
        let home = dirs::home_dir()
            .ok_or("home unavailable")?
            .canonicalize()
            .map_err(|_| "home unavailable")?;
        Self::at(root, home)
    }
    fn at(root: PathBuf, home: PathBuf) -> Result<Self, String> {
        if !root.is_dir() {
            return Err("invalid project directory".into());
        }
        let base = home.join(".agc-trust");
        if base.starts_with(&root) || root.starts_with(&base) {
            return Err("approvals must be outside the project".into());
        }
        let identity = hash(root.as_os_str().as_encoded_bytes());
        let private = base.join(format!("runtime-{}", &identity[7..]));
        let state = root.join(".agc").join("runtime");
        for dir in [
            &base,
            &private,
            &root.join(".agc"),
            &state,
            &state.join("history"),
        ] {
            directory(dir)?
        }
        let ignore = state.join(".gitignore");
        if !ignore.exists() {
            write_bytes(&ignore, b"*\n")?;
        }
        Ok(Self {
            root,
            state,
            private,
        })
    }
    pub fn decisions(&self) -> Result<Decisions, String> {
        let path = self.private.join("decisions.json");
        if !path.exists() {
            return Ok(Decisions::default());
        }
        load(&path)
    }
    pub fn save(&self, d: &Decisions) -> Result<(), String> {
        write(&self.private.join("decisions.json"), d)
    }
}

fn spec(target: &str, tool: &str, entry: EntryPoint, path: &str, image: &str) -> ExecutionSpec {
    ExecutionSpec {
        scope: ExecutionScope {
            target: target.into(),
            tool: tool.into(),
            arguments: json!({}),
        },
        entry,
        argv: Vec::new(),
        files: vec![FileRule {
            path: path.into(),
            access: FileAccess::Read,
        }],
        limits: ExecutionLimits {
            cpu_millis_per_second: 1000,
            memory_bytes: 536870912,
            processes: 64,
            storage_bytes: 16777216,
            output_bytes: 65536,
            timeout_ms: 30000,
        },
        image: image.into(),
    }
}

impl Policy {
    pub fn propose(c: &Catalog, kind: &Kind, image: &str) -> Result<Self, String> {
        let mut policy = Self::default();
        let mut add = |spec: ExecutionSpec| {
            policy.tools.push(Rule {
                description: format!("Run the approved {} action", spec.scope.tool),
                spec,
                mocks: BTreeMap::new(),
                simulated: json!({"exit":0,"stdout":"simulated output","stderr":"","files":{}}),
                prerequisites: vec![],
                max_calls: 1,
            })
        };
        match kind {
            Kind::Builtin => {
                if c.skills.is_empty() {
                    return Err("missing standalone skill".into());
                }
                for (name, s) in &c.skills {
                    for (tool, path) in &s.scripts {
                        add(spec(
                            name,
                            tool,
                            EntryPoint::SkillScript { path: path.clone() },
                            path,
                            image,
                        ));
                    }
                }
            }
            Kind::GoogleAdk | Kind::Http => {
                let adk = *kind == Kind::GoogleAdk;
                let entries: Vec<_> = c
                    .entries
                    .iter()
                    .filter(|(path, k)| {
                        path.ends_with(".py")
                            && k.as_str() == if adk { "google-adk" } else { "http" }
                    })
                    .collect();
                if entries.len() != 1 {
                    return Err("select one agent.py or server.py entry point".into());
                }
                let path = entries[0].0;
                let entry = if adk {
                    EntryPoint::GoogleAdk {
                        path: path.clone(),
                        symbol: "root_agent".into(),
                    }
                } else {
                    EntryPoint::LocalHttp {
                        path: path.clone(),
                        route: "/agent".into(),
                        port: 9091,
                    }
                };
                policy.agent = Some(spec("agent", "start_agent", entry.clone(), path, image));
                for (name, s) in &c.skills {
                    for tool in s.scripts.keys() {
                        add(spec(name, tool, entry.clone(), path, image))
                    }
                }
            }
        }
        Ok(policy)
    }
    pub fn tools(&self) -> Vec<ToolDefinition> {
        let mut defs = BTreeMap::new();
        for r in &self.tools {
            let scope = &r.spec.scope;
            let mut properties = BTreeMap::new();
            if let Some(args) = scope.arguments.as_object() {
                for (k, v) in args {
                    let ty = if v.is_boolean() {
                        "boolean"
                    } else if v.is_number() {
                        "integer"
                    } else {
                        "string"
                    };
                    properties.insert(k, json!({"type":ty}));
                }
            }
            let parameters = json!({"type":"object","properties":properties,"required":properties.keys().collect::<Vec<_>>(),"additionalProperties":false});
            defs.entry(scope.tool.clone())
                .or_insert_with(|| ToolDefinition {
                    name: scope.tool.clone(),
                    description: r.description.clone(),
                    parameters,
                });
        }
        defs.into_values().collect()
    }
    pub fn plans(&self, root: &Path) -> Result<Vec<ExecutionPlan>, String> {
        if self.tools.len() > 64
            || self
                .tools
                .iter()
                .any(|r| r.max_calls == 0 || r.max_calls > 32)
        {
            return Err("invalid tool limits".into());
        }
        self.agent
            .iter()
            .chain(self.tools.iter().map(|r| &r.spec))
            .map(|s| ExecutionPlan::capture(root, s.clone()).map_err(|e| e.to_string()))
            .collect()
    }
}

pub(super) struct Review {
    pub expectations: String,
    pub requests: String,
    pub execution: Option<String>,
    pub bindings: Vec<String>,
    pub manifest: Value,
}
impl Review {
    pub fn inspect(
        store: &Store,
        config: &Config,
        catalog: &Catalog,
        suite: &Suite,
        policy: &Policy,
        servers: (&str, Option<&str>),
    ) -> Result<Self, String> {
        suite.validate(catalog, &catalog.sources(&store.root)?)?;
        config.model.validate().map_err(|e| e.to_string())?;
        let expectations = fingerprint(&("expectations-v1", suite));
        let requests = fingerprint(&(
            "requests-v2",
            config,
            fingerprint(&servers),
            &expectations,
            &policy,
            catalog,
        ));
        let mut manifest = vec![];
        let mut bindings = vec![];
        let execution = match policy.plans(&store.root) {
            Ok(plans) => {
                for plan in plans {
                    manifest.push(
                        json!({"spec":plan.spec(),"inputs":plan.inputs(),"digest":plan.digest()}),
                    );
                    bindings.push(plan.local_binding().to_owned());
                }
                Some(fingerprint(&("permission-v1", policy, &bindings)))
            }
            Err(_) => None,
        };
        Ok(Self {
            expectations,
            requests,
            execution,
            bindings,
            manifest: json!(manifest),
        })
    }
    pub fn approved(&self, d: &Decisions) -> bool {
        self.execution.is_some() && self.execution == d.execution && self.bindings == d.bindings
    }
}
impl ExecutionReviewer for Decisions {
    fn review_execution(&mut self, plan: &ExecutionPlan) -> UserDecision {
        if self.execution.is_some() && self.bindings.iter().any(|s| s == plan.local_binding()) {
            UserDecision::Approve
        } else {
            UserDecision::Decline
        }
    }
}

pub(super) fn authorize(
    root: &Path,
    spec: &ExecutionSpec,
    d: &Decisions,
) -> Result<ApprovedExecution, String> {
    let plan = ExecutionPlan::capture(root, spec.clone()).map_err(|e| e.to_string())?;
    let mut trust = ExecutionTrust::default();
    trust
        .review(&plan, &mut d.clone())
        .map_err(|e| e.to_string())?;
    trust
        .authorize(root, spec.clone(), &spec.scope)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn checkout_cannot_grant_or_reuse_execution() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("tool.py"), "print(1)").unwrap();
        let st = Store::at(root.clone(), d.path().into()).unwrap();
        let s = spec(
            "first",
            "run_tool",
            EntryPoint::SkillScript {
                path: "tool.py".into(),
            },
            "tool.py",
            &format!("python@sha256:{}", "a".repeat(64)),
        );
        let plan = ExecutionPlan::capture(&root, s.clone()).unwrap();
        let mut decisions = Decisions {
            expectations: Some("approved".into()),
            ..Default::default()
        };
        write(&st.state.join("decisions.json"), &decisions).unwrap();
        assert!(st.decisions().unwrap().expectations.is_none());
        assert!(authorize(&root, &s, &decisions).is_err());
        decisions.execution = Some("reviewed".into());
        decisions.bindings.push(plan.local_binding().into());
        st.save(&decisions).unwrap();
        assert!(authorize(&root, &s, &st.decisions().unwrap()).is_ok());
        fs::write(root.join("tool.py"), "print(2)").unwrap();
        assert!(authorize(&root, &s, &decisions).is_err())
    }
}
