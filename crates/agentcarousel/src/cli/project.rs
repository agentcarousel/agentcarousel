//! Resolve a single project before reading provider configuration or starting workers.
use super::{framework, Command};
use crate::core::{FileDigest, FixtureFile, Message, Role};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Skill {
    pub version: u8,
    pub instructions: PathBuf,
}

#[derive(Debug)]
pub(super) struct Prompt {
    pub text: String,
    pub(super) digest: FileDigest,
}

impl Prompt {
    pub fn resolve(&self, fixtures: &mut [FixtureFile], batch: bool) -> Option<FileDigest> {
        let mut used = false;
        for case in fixtures
            .iter_mut()
            .flat_map(|f| f.cases.iter_mut().chain(&mut f.excluded_cases))
        {
            if !case.input.messages.iter().any(|m| m.role == Role::System) {
                used = true;
                if !batch {
                    return Some(self.digest.clone());
                }
                case.input.messages.insert(
                    0,
                    Message {
                        role: Role::System,
                        content: self.text.clone(),
                    },
                );
            }
        }
        used.then(|| self.digest.clone())
    }
}

fn find(paths: &[PathBuf], cwd: &Path) -> Result<Option<PathBuf>, String> {
    if paths.is_empty() {
        for dir in cwd.ancestors() {
            if dir
                .join(".agc/project.toml")
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                return Ok(Some(dir.to_owned()));
            }
            if dir.join(".git").exists() {
                break;
            }
        }
    } else {
        for dir in paths {
            if dir.is_dir()
                && dir
                    .join(".agc/project.toml")
                    .try_exists()
                    .map_err(|e| e.to_string())?
            {
                if paths.len() != 1 {
                    return Err("Evaluate one project at a time".into());
                }
                return dir.canonicalize().map(Some).map_err(|e| e.to_string());
            }
        }
    }
    Ok(None)
}

pub(super) fn prepare(command: &mut Command) -> Result<(), String> {
    if matches!(command, Command::Carousel(a) if a.selection.suite.as_deref().is_some_and(|s|s!="fixtures"))
    {
        return Ok(());
    }
    if matches!(
        command,
        Command::Config(_)
            | Command::Discover(_)
            | Command::Review(_)
            | Command::Carousel(_)
            | Command::Report(_)
            | Command::Compare(_)
            | Command::Trust(_)
    ) {
        let cwd = env::current_dir().map_err(|e| e.to_string())?;
        if let Some(root) = find(&[], &cwd)? {
            env::set_current_dir(root).map_err(|e| e.to_string())?;
        } else if matches!(
            command,
            Command::Discover(_) | Command::Review(_) | Command::Carousel(_)
        ) {
            return Err(
                "No initialized project here. Run agc init in your skill or agent directory."
                    .into(),
            );
        }
    }
    let (paths, config, mocks, schema, target) = match command {
        Command::Eval(a) => (
            &mut a.paths,
            &mut a.config,
            Some(&mut a.mock_dir),
            None,
            a.target.is_some(),
        ),
        Command::Test(a) => (
            &mut a.paths,
            &mut a.config,
            Some(&mut a.mock_dir),
            None,
            false,
        ),
        Command::Promote(a) => (&mut a.paths, &mut a.config, None, None, false),
        Command::Validate(a) => (
            &mut a.paths,
            &mut a.config,
            None,
            Some(&mut a.schema),
            false,
        ),
        _ => return Ok(()),
    };
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let Some(root) = find(paths, &cwd)? else {
        if target && !paths.is_empty() {
            return Err("--target accepts only a configured project directory".into());
        }
        if paths.is_empty() && schema.is_none() {
            paths.push("fixtures".into());
        }
        return Ok(());
    };
    for path in [".agc/fixtures", ".agc/mocks"] {
        framework::checked_under(&root, Path::new(path))?;
    }
    // Explicit CLI paths belong to the caller. Project files, adapter commands and
    // evaluator paths are relative to the project, just as when run from inside it.
    for p in [config.as_mut(), schema.and_then(Option::as_mut)]
        .into_iter()
        .flatten()
    {
        *p = cwd.join(&*p);
    }
    if let Some(m) = mocks {
        *m = Some(
            m.as_ref()
                .map_or_else(|| ".agc/mocks".into(), |p| cwd.join(p)),
        );
    }
    *paths = vec![".agc/fixtures".into()];
    env::set_current_dir(&root).map_err(|e| e.to_string())?;
    if matches!(command, Command::Validate(_))
        && Path::new("tests").try_exists().map_err(|e| e.to_string())?
    {
        framework::checked_under(&root, Path::new("tests"))?;
        if let Command::Validate(args) = command {
            args.paths.push("tests".into());
        }
    }
    let inspecting = matches!(command, Command::Validate(_) | Command::Promote(_));
    match load()? {
        Project::Skill(prompt) => {
            if target {
                return Err("A skill has no local agent target".into());
            }
            match command {
                Command::Eval(a) => a.prompt = Some(prompt),
                Command::Test(a) => a.prompt = Some(prompt),
                _ => (),
            }
        }
        Project::Stdio
            if !inspecting && !matches!(command, Command::Eval(a) if a.agent_cmd.is_some()) =>
        {
            return Err("Supply --execution-mode live --agent-cmd for this stdio project".into());
        }
        Project::Framework if !target && !inspecting => {
            return Err("Review the agent with agc trust --target local --show and evaluate with --target local".into());
        }
        _ => (),
    }
    Ok(())
}

pub(super) enum Project {
    Skill(Prompt),
    Stdio,
    Framework,
}

pub(super) fn load() -> Result<Project, String> {
    let file = Path::new(".agc/project.toml");
    framework::checked_under(Path::new("."), file)?;
    let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let value: toml::Table = toml::from_str(&raw).map_err(|_| "Invalid .agc/project.toml")?;
    if value.contains_key("instructions") {
        let skill: Skill =
            toml::from_str(&raw).map_err(|_| "Invalid skill in .agc/project.toml")?;
        if skill.version != 1 {
            return Err("Unsupported skill project version".into());
        }
        let path = skill.instructions;
        framework::checked_under(Path::new("."), &path)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if text.trim().is_empty() {
            return Err("Empty skill instructions".into());
        }
        let digest = super::subject::content_digest(&path, text.as_bytes());
        Ok(Project::Skill(Prompt { text, digest }))
    } else if value.get("transport").and_then(|v| v.as_str()) == Some("stdio") {
        if value.get("version").and_then(|v| v.as_integer()) != Some(1) || value.len() != 2 {
            return Err("Invalid stdio project".into());
        }
        Ok(Project::Stdio)
    } else {
        framework::load()?;
        Ok(Project::Framework)
    }
}

pub(super) fn diagnostic() -> Result<String, String> {
    match load()? {
        Project::Skill(p) => Ok(format!("Skill instructions in {}", p.digest.path)),
        Project::Stdio => Ok("Explicit stdio command required".into()),
        Project::Framework => framework::trust::diagnostic(),
    }
}
