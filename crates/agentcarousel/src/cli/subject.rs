//! Capture the configuration identity of a run (assurance spec §1.3): which fixture files,
//! system prompt, golden references, judge, and declared agent were evaluated, bound by
//! SHA-256 content digests.
use crate::core::hex_util::hex_lower;
use crate::core::{
    AgentAdapterIdentity, AgentDescriptor, Case, FileDigest, FixtureFile, JudgeSettings, Role,
    RunSubject,
};
use crate::evaluators::JUDGE_TEMPERATURE;
use crate::runner::{AgentAdapterConfig, SecretScrubber, AGENT_PROTOCOL};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `sha256:<hex>` of a file's raw bytes, or `None` if it cannot be read.
pub(crate) fn file_digest(path: &Path) -> Option<FileDigest> {
    let bytes = std::fs::read(path).ok()?;
    Some(content_digest(path, &bytes))
}

pub(super) fn content_digest(path: &Path, bytes: &[u8]) -> FileDigest {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    FileDigest {
        path: display_path(path),
        sha256: format!("sha256:{}", hex_lower(hasher.finalize().as_ref())),
    }
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Build the run subject. Call with the fixtures *after* filtering: `excluded_cases` still
/// count toward the suite, so filtering never shrinks the recorded configuration.
pub(crate) fn build_run_subject(
    fixture_paths: &[PathBuf],
    fixtures: &[FixtureFile],
    generation_mode: &str,
    judge_model: Option<&str>,
    agent_adapter: Option<&AgentAdapterConfig>,
) -> RunSubject {
    let fixture_files = fixture_paths
        .iter()
        .filter_map(|path| file_digest(path))
        .collect();
    let all_cases: Vec<&Case> = fixtures
        .iter()
        .flat_map(|f| f.cases.iter().chain(f.excluded_cases.iter()))
        .collect();
    RunSubject {
        conditions: None,
        agent: single_declared_agent(fixtures),
        generation_mode: Some(generation_mode.to_string()),
        fixture_files,
        suite_case_count: all_cases.len() as u32,
        // An adapter-run agent brings its own prompt; prompt.md was not what ran.
        system_prompt: if agent_adapter.is_some() {
            None
        } else {
            fallback_system_prompt(&all_cases)
        },
        golden_files: golden_digests(fixtures),
        judge: judge_model.map(|model| JudgeSettings {
            model: model.to_string(),
            temperature: JUDGE_TEMPERATURE,
        }),
        agent_adapter: agent_adapter.map(adapter_identity),
    }
}

/// Evidence is handed to other people, so an absolute path must not leak the operator's
/// home directory: inside the working directory it becomes relative, outside it keeps only
/// the file name (the content digest still binds the file).
fn portable_path(arg: &str, cwd: Option<&Path>) -> String {
    let path = Path::new(arg);
    if !path.is_absolute() {
        return arg.to_string();
    }
    if let Some(relative) = cwd.and_then(|cwd| path.strip_prefix(cwd).ok()) {
        return display_path(relative);
    }
    match path.file_name() {
        Some(name) => format!(".../{}", name.to_string_lossy()),
        None => arg.to_string(),
    }
}

/// Record the adapter command, with digests of every argument that names a regular file, so
/// two runs of different agent code don't look like the same configuration.
fn adapter_identity(adapter: &AgentAdapterConfig) -> AgentAdapterIdentity {
    let command = match adapter {
        AgentAdapterConfig::Http(http) => {
            let digest = Sha256::digest(http.endpoint().as_bytes());
            return AgentAdapterIdentity {
                protocol: AGENT_PROTOCOL.into(),
                command: Vec::new(),
                files: Vec::new(),
                endpoint_sha256: Some(format!("sha256:{}", hex_lower(digest.as_ref()))),
            };
        }
        AgentAdapterConfig::Stdio { command } | AgentAdapterConfig::Framework { command, .. } => {
            command
        }
    };
    let cwd = std::env::current_dir().ok();
    let files = command
        .iter()
        .map(Path::new)
        .filter(|path| path.is_file())
        .filter_map(file_digest)
        .map(|digest| FileDigest {
            path: portable_path(&digest.path, cwd.as_deref()),
            ..digest
        })
        .collect();
    AgentAdapterIdentity {
        protocol: AGENT_PROTOCOL.to_string(),
        command: command
            .iter()
            .map(|arg| portable_path(&SecretScrubber.scrub_string(arg).0, cwd.as_deref()))
            .collect(),
        files,
        endpoint_sha256: None,
    }
}

/// The declared agent, only when every fixture declares the same one.
fn single_declared_agent(fixtures: &[FixtureFile]) -> Option<AgentDescriptor> {
    let first = fixtures.first()?.agent.clone()?;
    fixtures
        .iter()
        .all(|f| f.agent.as_ref() == Some(&first))
        .then_some(first)
}

/// Mirrors the generator's resolution: a case without an inline `role: system` message uses
/// `fixtures/<skill>/prompt.md`. Recorded only when exactly one such prompt applies.
fn fallback_system_prompt(cases: &[&Case]) -> Option<FileDigest> {
    let skills: BTreeSet<&str> = cases
        .iter()
        .filter(|case| !case.input.messages.iter().any(|m| m.role == Role::System))
        .filter_map(|case| case.id.0.split('/').next())
        .collect();
    let digests: Vec<FileDigest> = skills
        .into_iter()
        .filter_map(|skill| file_digest(&PathBuf::from("fixtures").join(skill).join("prompt.md")))
        .collect();
    match digests.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

fn golden_digests(fixtures: &[FixtureFile]) -> Vec<FileDigest> {
    let paths: BTreeSet<PathBuf> = fixtures
        .iter()
        .flat_map(|f| f.cases.iter().chain(f.excluded_cases.iter()))
        .filter_map(|case| case.evaluator_config.as_ref()?.golden_path.clone())
        .collect();
    paths.iter().filter_map(|path| file_digest(path)).collect()
}

/// Freeze settings before dispatch, independently of the returned observations.
pub(super) fn conditions(
    plan: &super::planning::Plan,
    files: &[FixtureFile],
    config: &crate::runner::EvalConfig,
) -> crate::core::Conditions {
    fn hash(value: impl serde::Serialize) -> String {
        let bytes = serde_json::to_vec(&serde_json::to_value(value).expect("serializable plan"))
            .expect("JSON value");
        hex_lower(&Sha256::digest(bytes))
    }
    let runner = &config.runner;
    crate::core::Conditions {
        grant: hash((
            &plan.source.permissions,
            &plan.source.allowed,
            runner.timeout_secs,
        )),
        evaluator: hash((
            &config.evaluator,
            config.effectiveness_threshold,
            config.judge,
            config.judge_max_tokens,
            &config.judge_endpoint,
        )),
        generation: hash((&runner.generator_endpoint, runner.generator_max_tokens)),
        tests: files
            .iter()
            .flat_map(|f| {
                f.cases
                    .iter()
                    .filter(|c| plan.tests.contains(&c.id.0))
                    .map(|c| {
                        (
                            c.id.0.clone(),
                            [
                                hash((&c.input, c.timeout_secs, &f.defaults)),
                                hash((&c.expected, &c.evaluator_config, &c.severity)),
                                hash((config.seed, c.seed)),
                            ],
                        )
                    })
            })
            .collect(),
    }
}
