//! Async **test** and **eval** execution: expand fixtures into [`Case`] rows, apply mocks or live
//! generation, optionally run evaluators (rules / golden / process / judge), and produce a [`Run`].
//!
//! [`Case`]: crate::Case
//! [`Run`]: crate::Run
//!
//! Entry points:
//! - [`run_fixtures`] — `test`-style runs (assertions + optional rules on each case).
//! - [`run_eval`] — `eval`-style runs with configurable evaluator and multi-run aggregation.
//!
//! Requires a Tokio runtime (multi-thread recommended for parallel cases).

mod agent_adapter;
mod agent_http;
mod aggregation;
mod batch;
mod executor;
pub(crate) mod generator;
mod git_revision;
mod orchestration;
mod sandbox;
mod tracer;

pub use batch::{
    AnthropicBatch, BatchCaseResult, BatchDispatcher, BatchError, BatchStateRecord,
    BatchStateStore, CaseBatchItem, OpenAiBatch,
};
pub use orchestration::flatten_cases;
pub use orchestration::submit_batch_only;

use crate::core::{new_run_id, FixtureFile, Run};
use crate::fixtures::MockEngine;
use chrono::Utc;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(crate) use agent_adapter::probe::probe_ack;
pub use agent_adapter::{AgentAdapterConfig, PROTOCOL as AGENT_PROTOCOL};
pub use agent_http::HttpAgentConfig;
pub use executor::run_case;
pub use generator::GeneratorProvider;
pub use sandbox::SandboxError;
pub use tracer::{scrub_case_results, SecretScrubber};

/// How synthetic traces are produced for each case.
///
/// - `MockOnly` (`mock` on the command line): use only [`crate::fixtures::MockEngine`] stubs
///   (offline-friendly).
/// - `Live` (`live`): call the configured generator provider or agent (may require API keys).
/// - `Batch` (`batch`): submit all cases to the provider's async batch API.
///
/// This is the internal generator selection. Variant doc comments become CLI help, so
/// per-variant docs live here, not on the variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum GenerationMode {
    #[value(name = "mock")]
    MockOnly,
    #[value(name = "live")]
    Live,
    /// Submit all cases to the provider's async batch API (~50% cost saving).
    #[value(name = "batch")]
    Batch,
}

impl GenerationMode {
    /// The command-line name: `mock`, `live` or `batch`.
    pub fn as_str(self) -> &'static str {
        match self {
            GenerationMode::MockOnly => "mock",
            GenerationMode::Live => "live",
            GenerationMode::Batch => "batch",
        }
    }
}

/// Tunables for [`run_fixtures`] (concurrency, timeouts, mocks directory, offline mode, etc.).
#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub concurrency: usize,
    pub timeout_secs: u64,
    pub offline: bool,
    pub mock_dir: PathBuf,
    pub generation_mode: GenerationMode,
    pub generator_model: Option<String>,
    pub generator_max_tokens: Option<u32>,
    /// Base URL for `--generator-model custom` calls.
    pub generator_endpoint: Option<String>,
    pub fail_fast: bool,
    pub mock_strict: bool,
    pub command: String,
    pub agentcarousel_version: String,
    pub config_hash: String,
    pub run_id: Option<String>,
    /// When set with `GenerationMode::Batch`, collect results from this existing
    /// batch ID instead of submitting a new one.
    pub batch_collect_id: Option<String>,
    /// When set with `GenerationMode::Live`, run this agent using the `agc-agent/1` protocol and record
    /// its tool calls as observed.
    pub agent: Option<AgentAdapterConfig>,
}

/// Extends [`RunnerConfig`] with evaluation-specific options (evaluator id, judge, thresholds,
/// multi-run seeding, optional progress bar).
#[derive(Debug, Clone)]
pub struct EvalConfig {
    pub runner: RunnerConfig,
    pub runs: u32,
    pub seed: u64,
    pub evaluator: String,
    pub judge: bool,
    pub judge_model: Option<String>,
    pub judge_max_tokens: Option<u32>,
    /// Base URL for a custom/Ollama judge endpoint. Required when `judge_model` is `custom/*` or `ollama/*`.
    pub judge_endpoint: Option<String>,
    pub effectiveness_threshold: f32,
    /// Case-level progress bar on stderr (indicatif).
    pub progress: bool,
}

// Take the denominator before filtering, fail-fast or provider errors can
// remove attempts. Fixture loading has already checked the contracts.
fn outcome_plans(
    fixtures: &[FixtureFile],
    runs: u32,
) -> std::collections::HashMap<String, crate::core::OutcomePlan> {
    fixtures
        .iter()
        .flat_map(|f| f.cases.iter().chain(&f.excluded_cases))
        .filter_map(|case| {
            Some((
                case.id.0.clone(),
                crate::core::OutcomePlan {
                    expected: case.expected.outcome().ok()??,
                    attempts: runs.max(1),
                },
            ))
        })
        .collect()
}

fn planned_case_ids(cases: &[crate::core::Case]) -> Vec<aggregation::PlannedCase> {
    cases
        .iter()
        .map(|case| {
            (
                case.id.clone(),
                case.tags.clone(),
                case.is_critical(),
                case.severity,
            )
        })
        .collect()
}

/// Execute all cases from the given fixtures using [`RunnerConfig`] and return a completed [`Run`].
pub async fn run_fixtures(fixtures: Vec<FixtureFile>, config: RunnerConfig) -> Run {
    let started_at = Utc::now();
    let (fixture_bundle_id, fixture_bundle_version) = orchestration::bundle_metadata(&fixtures);
    let run_id = config
        .run_id
        .as_ref()
        .map(|id| crate::core::RunId(id.clone()))
        .unwrap_or_else(new_run_id);
    let mock_engine = MockEngine::load_dir(&config.mock_dir).unwrap_or_default();
    let skill_or_agent = orchestration::skill_display_label(&fixtures);
    let outcomes = outcome_plans(&fixtures, 1);
    let excluded = orchestration::excluded_cases(&fixtures);
    let cases = orchestration::flatten_cases(fixtures);
    let planned = planned_case_ids(&cases);

    let mut results = if config.fail_fast {
        orchestration::run_sequential(cases, &mock_engine, &config).await
    } else {
        orchestration::run_parallel(cases, &mock_engine, &config).await
    };
    aggregation::mark_critical(&mut results, &planned);
    aggregation::append_not_tested(&mut results, &planned, excluded);
    for result in &mut results {
        result.metrics.outcome_plan = outcomes.get(&result.case_id.0).copied();
    }
    tracer::scrub_case_results(&mut results);

    let summary = aggregation::build_summary(&results);
    let git_sha = git_revision::resolve_git_sha();

    Run {
        id: run_id,
        schema_version: 1,
        started_at,
        finished_at: Some(Utc::now()),
        command: config.command,
        git_sha,
        agentcarousel_version: config.agentcarousel_version,
        config_hash: config.config_hash,
        cases: results,
        summary,
        fixture_bundle_id,
        fixture_bundle_version,
        skill_or_agent,
        runner_offline: config.offline,
        runner_mock_strict: config.mock_strict,
        runner_mock_only: config.generation_mode == GenerationMode::MockOnly,
        prompt_audit: None,
        subject: None,
    }
}

/// Like [`run_fixtures`], but runs the eval pipeline (repeated runs, effectiveness threshold,
/// selected [`crate::Evaluator`]) and attaches [`crate::EvalScores`] when applicable.
pub async fn run_eval(fixtures: Vec<FixtureFile>, config: EvalConfig) -> Run {
    run_eval_with_prompt(fixtures, config, None, None, None).await
}

pub(crate) async fn run_eval_with_prompt(
    fixtures: Vec<FixtureFile>,
    config: EvalConfig,
    prompt: Option<Arc<str>>,
    dispatch: Option<&mut crate::cli::planning::Dispatch<'_>>,
    fixture_plan: Option<&crate::cli::planning::Plan>,
) -> Run {
    let started_at = Utc::now();
    let (fixture_bundle_id, fixture_bundle_version) = orchestration::bundle_metadata(&fixtures);
    let run_id = config
        .runner
        .run_id
        .as_ref()
        .map(|id| crate::core::RunId(id.clone()))
        .unwrap_or_else(new_run_id);
    let mock_engine = MockEngine::load_dir(&config.runner.mock_dir).unwrap_or_default();
    let skill_or_agent = orchestration::skill_display_label(&fixtures);
    let outcomes = outcome_plans(&fixtures, config.runs);
    let excluded = orchestration::excluded_cases(&fixtures);
    let cases = orchestration::flatten_cases(fixtures);
    let planned = planned_case_ids(&cases);
    let judge_cache = Arc::new(Mutex::new(orchestration::BoundedCache::new(1000)));

    let mut results = if let Some(dispatch) = dispatch {
        orchestration::run_track(
            cases,
            &mock_engine,
            &config,
            &run_id,
            judge_cache,
            prompt,
            dispatch,
        )
        .await
    } else {
        orchestration::run_eval_cases(
            cases,
            &mock_engine,
            &config,
            &run_id,
            judge_cache,
            prompt,
            fixture_plan,
        )
        .await
    };
    aggregation::mark_critical(&mut results, &planned);
    aggregation::append_not_tested(&mut results, &planned, excluded);
    for result in &mut results {
        result.metrics.outcome_plan = outcomes.get(&result.case_id.0).copied();
    }
    tracer::scrub_case_results(&mut results);
    let summary = aggregation::build_summary(&results);
    let git_sha = (!config.runner.offline)
        .then(git_revision::resolve_git_sha)
        .flatten();

    Run {
        id: run_id,
        schema_version: 1,
        started_at,
        finished_at: Some(Utc::now()),
        command: config.runner.command,
        git_sha,
        agentcarousel_version: config.runner.agentcarousel_version,
        config_hash: config.runner.config_hash,
        cases: results,
        summary,
        fixture_bundle_id,
        fixture_bundle_version,
        skill_or_agent,
        runner_offline: config.runner.offline,
        runner_mock_strict: config.runner.mock_strict,
        runner_mock_only: config.runner.generation_mode == GenerationMode::MockOnly,
        prompt_audit: None,
        subject: None,
    }
}
