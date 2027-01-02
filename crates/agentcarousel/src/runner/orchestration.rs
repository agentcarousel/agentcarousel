use crate::core::{
    Case, CaseDefaults, CaseResult, CaseStatus, EvalScores, EvaluatorConfig, FixtureFile, RunId,
};
use crate::evaluators::{
    failed_rules, gate_on_rules, Evaluator, EvaluatorError, EvaluatorKind, GoldenEvaluator,
    JudgeEvaluator, ProcessEvaluator, RulesEvaluator,
};
use crate::fixtures::MockEngine;
use indicatif::{ProgressBar, ProgressStyle};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};

use super::{EvalConfig, RunnerConfig};

pub(super) struct BoundedCache {
    map: HashMap<String, EvalScores>,
    order: VecDeque<String>,
    capacity: usize,
}

impl BoundedCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<EvalScores> {
        let mut cached = self.map.get(key)?.clone();
        // Reuse the score without charging the original request twice.
        cached.judge_tokens_in = None;
        cached.judge_tokens_out = None;
        Some(cached)
    }

    pub(super) fn insert(&mut self, key: String, value: EvalScores) {
        if self.map.contains_key(&key) {
            return;
        }
        if self.map.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }
}

pub(super) fn skill_display_label(fixtures: &[FixtureFile]) -> Option<String> {
    let mut names: Vec<String> = fixtures.iter().map(|f| f.skill_or_agent.clone()).collect();
    names.sort();
    names.dedup();
    match names.len() {
        0 => None,
        1 => Some(names[0].clone()),
        _ => Some(names.join(", ")),
    }
}

pub(super) fn bundle_metadata(fixtures: &[FixtureFile]) -> (Option<String>, Option<String>) {
    let mut bundle_ids = HashSet::new();
    let mut bundle_versions = HashSet::new();
    for fixture in fixtures {
        if let Some(bundle_id) = fixture.bundle_id.as_ref() {
            bundle_ids.insert(bundle_id.clone());
        }
        if let Some(bundle_version) = fixture.bundle_version.as_ref() {
            bundle_versions.insert(bundle_version.clone());
        }
    }
    let bundle_id = if bundle_ids.len() == 1 {
        bundle_ids.into_iter().next()
    } else {
        None
    };
    let bundle_version = if bundle_versions.len() == 1 {
        bundle_versions.into_iter().next()
    } else {
        None
    };
    (bundle_id, bundle_version)
}

/// Cases removed by filters, with fixture defaults applied (so their tags are recorded).
pub fn excluded_cases(fixtures: &[FixtureFile]) -> Vec<Case> {
    let mut cases = Vec::new();
    for fixture in fixtures {
        for case in &fixture.excluded_cases {
            let mut case = case.clone();
            apply_defaults(&mut case, &fixture.defaults);
            cases.push(case);
        }
    }
    cases
}

pub fn flatten_cases(fixtures: Vec<FixtureFile>) -> Vec<Case> {
    let mut cases = Vec::new();
    for fixture in fixtures {
        let defaults = fixture.defaults.clone();
        for mut case in fixture.cases {
            apply_defaults(&mut case, &defaults);
            cases.push(case);
        }
    }
    cases
}

fn apply_defaults(case: &mut Case, defaults: &Option<CaseDefaults>) {
    if let Some(defaults) = defaults {
        if case.timeout_secs.is_none() {
            case.timeout_secs = defaults.timeout_secs;
        }
        if case.tags.is_empty() {
            if let Some(tags) = defaults.tags.as_ref() {
                case.tags = tags.clone();
            }
        }
        if case.evaluator_config.is_none() {
            if let Some(evaluator) = defaults.evaluator.as_ref() {
                case.evaluator_config = Some(EvaluatorConfig {
                    evaluator: evaluator.clone(),
                    golden_path: None,
                    golden_threshold: None,
                    golden_normalize_whitespace: None,
                    process_cmd: None,
                    judge_prompt: None,
                    effectiveness_threshold: None,
                });
            }
        }
    }
}

pub(super) async fn run_sequential(
    cases: Vec<Case>,
    mock_engine: &MockEngine,
    config: &RunnerConfig,
) -> Vec<CaseResult> {
    let mut results = Vec::new();
    for case in cases {
        let case_id = case.id.clone();
        let case_input = case.input.messages.clone();
        let case_tags = case.tags.clone();
        let timeout = tokio::time::timeout(
            std::time::Duration::from_secs(case.timeout_secs.unwrap_or(config.timeout_secs)),
            super::executor::run_case(case, mock_engine, config),
        )
        .await;
        let result = match timeout {
            Ok(result) => result,
            Err(_) => super::executor::timeout_result(case_id, case_input, case_tags),
        };
        // A held case is not a failure, so it does not stop a fail-fast run.
        let should_stop = !matches!(
            result.status,
            CaseStatus::Passed | CaseStatus::NeedsHumanReview
        );
        results.push(result);
        if config.fail_fast && should_stop {
            break;
        }
    }
    results
}

fn make_error_result(
    case_id: crate::core::CaseId,
    input: Vec<crate::core::Message>,
    tags: Vec<String>,
    error: String,
) -> CaseResult {
    CaseResult {
        case_id,
        status: CaseStatus::Error,
        error: Some(error),
        trace: crate::core::ExecutionTrace {
            steps: Vec::new(),
            final_output: None,
            redacted: false,
        },
        metrics: crate::core::Metrics::default(),
        eval_scores: None,
        input,
        discrimination_score: None,
        discrimination_label: None,
        tags,
        skip_reason: None,
        critical: false,
        severity: None,
    }
}

pub(super) async fn run_parallel(
    cases: Vec<Case>,
    mock_engine: &MockEngine,
    config: &RunnerConfig,
) -> Vec<CaseResult> {
    let concurrency = std::cmp::max(1, config.concurrency);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut handles: Vec<(crate::core::CaseId, _)> = Vec::new();

    for case in cases {
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore unexpectedly closed");
        let mock_engine = mock_engine.clone();
        let config = config.clone();
        let case_id = case.id.clone();
        let case_id_for_tuple = case_id.clone();
        let case_input = case.input.messages.clone();
        let case_tags = case.tags.clone();
        let handle = tokio::spawn(async move {
            let _permit = permit;
            let timeout = tokio::time::timeout(
                std::time::Duration::from_secs(case.timeout_secs.unwrap_or(config.timeout_secs)),
                super::executor::run_case(case, &mock_engine, &config),
            )
            .await;
            match timeout {
                Ok(result) => result,
                Err(_) => super::executor::timeout_result(case_id, case_input, case_tags),
            }
        });
        handles.push((case_id_for_tuple, handle));
    }

    let mut results = Vec::new();
    for (case_id, handle) in handles {
        match handle.await {
            Ok(result) => results.push(result),
            Err(err) => results.push(make_error_result(
                case_id,
                Vec::new(),
                Vec::new(),
                format!("task panicked: {err}"),
            )),
        }
    }
    results
}

/// Submit cases to the Anthropic batch API without blocking on results.
///
/// Saves fixture paths and judge settings in [`super::BatchStateRecord`] so
/// `agc batch fetch` can rebuild the evaluation later. Returns the batch ID.
pub async fn submit_batch_only(
    cases: &[crate::core::Case],
    config: &super::RunnerConfig,
    fixture_paths: Vec<String>,
    judge_model: Option<String>,
) -> Result<String, super::batch::BatchError> {
    use super::batch::{AnthropicBatch, BatchStateRecord, BatchStateStore, CaseBatchItem};
    use super::generator::{resolve_generator_key, GeneratorProvider};

    let model = config
        .generator_model
        .as_deref()
        .ok_or_else(|| super::batch::BatchError::Fatal("generator model not configured".into()))?
        .to_string();
    let provider = GeneratorProvider::from_model(&model);
    if !matches!(provider, GeneratorProvider::Anthropic) {
        return Err(super::batch::BatchError::Fatal(format!(
            "fire-and-forget batch is only supported for Anthropic models; got {provider:?}"
        )));
    }
    let api_key = resolve_generator_key(provider)
        .map_err(|e| super::batch::BatchError::Fatal(e.to_string()))?;

    let max_tokens = config.generator_max_tokens.unwrap_or(2048);
    let items: Vec<CaseBatchItem> = cases
        .iter()
        .map(|case| CaseBatchItem::from_case(case, &model, max_tokens))
        .collect();

    let client = crate::core::tls::client_builder(crate::core::tls::Policy::RequirePq)
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| super::batch::BatchError::Fatal(format!("reqwest build failed: {e}")))?;

    let dispatcher = AnthropicBatch::new(api_key);
    let (batch_id, case_ids) = dispatcher.submit_only(&items, &client).await?;

    // Overwrite state with the rich record that includes fixture paths and judge config.
    let rich_state = BatchStateRecord {
        batch_id: batch_id.clone(),
        provider: "anthropic".to_string(),
        status: "in_progress".to_string(),
        created_at: chrono::Utc::now(),
        case_ids,
        fixture_paths,
        model,
        max_tokens,
        judge_model,
    };
    BatchStateStore::save(&rich_state, &std::path::PathBuf::from(".agc/batch_state")).map_err(
        |_| {
            super::batch::BatchError::Fatal(format!(
                "Submitted {batch_id} but could not save recovery state"
            ))
        },
    )?;

    Ok(batch_id)
}

/// Map a batch dispatch result to `Vec<CaseResult>`, falling back to Error for failures.
fn map_batch_results(
    dispatch_result: Result<Vec<super::batch::BatchCaseResult>, super::batch::BatchError>,
    cases: Vec<crate::core::Case>,
    case_map: std::collections::HashMap<String, (Vec<crate::core::Message>, Vec<String>)>,
) -> Vec<crate::core::CaseResult> {
    use crate::core::{CaseResult, CaseStatus, ExecutionTrace, Metrics};
    match dispatch_result {
        Ok(batch_results) => batch_results
            .into_iter()
            .map(|br| {
                let (input, tags) = case_map.get(&br.case_id.0).cloned().unwrap_or_default();
                let (status, error) = if br.error.is_some() {
                    (CaseStatus::Error, br.error)
                } else {
                    (CaseStatus::Passed, None)
                };
                let has_output = br.output.is_some();
                CaseResult {
                    case_id: br.case_id,
                    status,
                    error,
                    trace: ExecutionTrace {
                        steps: Vec::new(),
                        final_output: br.output,
                        redacted: false,
                    },
                    metrics: Metrics {
                        tokens_in: br.tokens_in,
                        tokens_out: br.tokens_out,
                        llm_calls: if has_output { 1 } else { 0 },
                        ..Metrics::default()
                    },
                    eval_scores: None,
                    input,
                    discrimination_score: None,
                    discrimination_label: None,
                    tags,
                    skip_reason: None,
                    critical: false,
                    severity: None,
                }
            })
            .collect(),
        Err(e) => cases
            .into_iter()
            .map(|case| make_error_result(case.id, case.input.messages, case.tags, e.to_string()))
            .collect(),
    }
}

pub(super) async fn run_batch(
    cases: Vec<crate::core::Case>,
    config: &super::RunnerConfig,
) -> Vec<crate::core::CaseResult> {
    use super::batch::{
        AnthropicBatch, BatchDispatcher, BatchStateStore, CaseBatchItem, OpenAiBatch,
    };
    use super::generator::{resolve_generator_key, GeneratorProvider};

    // ── Collect-only path: results from an already-submitted batch ───────────────
    if let Some(ref collect_id) = config.batch_collect_id {
        let state_dir = std::path::PathBuf::from(".agc/batch_state");
        let state = match BatchStateStore::load(collect_id, &state_dir) {
            Ok(s) => s,
            Err(e) => {
                return cases
                    .into_iter()
                    .map(|case| {
                        make_error_result(
                            case.id,
                            case.input.messages,
                            case.tags,
                            format!("batch state load failed: {e}"),
                        )
                    })
                    .collect();
            }
        };
        let api_key = match resolve_generator_key(GeneratorProvider::Anthropic) {
            Ok(k) => k,
            Err(e) => {
                return cases
                    .into_iter()
                    .map(|case| {
                        make_error_result(case.id, case.input.messages, case.tags, e.to_string())
                    })
                    .collect();
            }
        };
        let client = match crate::core::tls::client_builder(crate::core::tls::Policy::RequirePq)
            .timeout(std::time::Duration::from_secs(60))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                return cases
                    .into_iter()
                    .map(|case| {
                        make_error_result(
                            case.id,
                            case.input.messages,
                            case.tags,
                            format!("reqwest build failed: {e}"),
                        )
                    })
                    .collect();
            }
        };
        let case_map: std::collections::HashMap<_, _> = cases
            .iter()
            .map(|c| (c.id.0.clone(), (c.input.messages.clone(), c.tags.clone())))
            .collect();
        let dispatcher = AnthropicBatch::new(api_key);
        let total = state.case_ids.len();
        let dispatch_result = dispatcher
            .collect_batch(collect_id, &state.case_ids, &client, total)
            .await;
        return map_batch_results(dispatch_result, cases, case_map);
    }

    if config.fail_fast {
        // batch mode is all-or-nothing; fail-fast is incompatible
        return cases
            .into_iter()
            .map(|case| {
                make_error_result(
                    case.id,
                    case.input.messages,
                    case.tags,
                    "--fail-fast is not supported with --batch".to_string(),
                )
            })
            .collect();
    }

    let model = match config.generator_model.as_deref() {
        Some(m) => m.to_string(),
        None => {
            return cases
                .into_iter()
                .map(|case| {
                    make_error_result(
                        case.id,
                        case.input.messages,
                        case.tags,
                        "generator model is not configured for batch mode".to_string(),
                    )
                })
                .collect();
        }
    };

    let provider = GeneratorProvider::from_model(&model);
    let max_tokens = config.generator_max_tokens.unwrap_or(2048);

    // Build a lookup map so we can reconstruct CaseResult.input and tags after dispatch.
    let case_map: std::collections::HashMap<_, _> = cases
        .iter()
        .map(|c| (c.id.0.clone(), (c.input.messages.clone(), c.tags.clone())))
        .collect();

    // Map Case → CaseBatchItem
    let batch_items: Vec<CaseBatchItem> = cases
        .iter()
        .map(|case| CaseBatchItem::from_case(case, &model, max_tokens))
        .collect();

    // Dispatch to the appropriate batch dispatcher
    let dispatch_result = match provider {
        GeneratorProvider::Anthropic => match resolve_generator_key(provider) {
            Ok(key) => AnthropicBatch::new(key).dispatch(batch_items).await,
            Err(e) => {
                return cases
                    .into_iter()
                    .map(|case| {
                        make_error_result(case.id, case.input.messages, case.tags, e.to_string())
                    })
                    .collect()
            }
        },
        GeneratorProvider::OpenAi => match resolve_generator_key(provider) {
            Ok(key) => OpenAiBatch::new(key).dispatch(batch_items).await,
            Err(e) => {
                return cases
                    .into_iter()
                    .map(|case| {
                        make_error_result(case.id, case.input.messages, case.tags, e.to_string())
                    })
                    .collect()
            }
        },
        GeneratorProvider::Gemini | GeneratorProvider::OpenRouter | GeneratorProvider::Custom => {
            eprintln!(
                "warn: batch mode is not supported for {provider:?}; falling back to parallel live generation"
            );
            return run_parallel(cases, &crate::fixtures::MockEngine::default(), config).await;
        }
    };

    map_batch_results(dispatch_result, cases, case_map)
}

pub(super) async fn run_eval_cases(
    cases: Vec<Case>,
    mock_engine: &MockEngine,
    config: &EvalConfig,
    run_id: &RunId,
    judge_cache: Arc<Mutex<BoundedCache>>,
    prompt: Option<Arc<str>>,
    fixture_plan: Option<&crate::cli::planning::Plan>,
) -> Vec<CaseResult> {
    // Batch mode: collect all outputs up front, then run the evaluator pipeline on each.
    if config.runner.generation_mode == super::GenerationMode::Batch {
        let batch_case_results = run_batch(cases.clone(), &config.runner).await;
        // Build a map from case_id → CaseResult for the batch outputs
        let mut output_map: std::collections::HashMap<String, CaseResult> = batch_case_results
            .into_iter()
            .map(|r| (r.case_id.0.clone(), r))
            .collect();

        let judge_unavailable = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut results = Vec::with_capacity(cases.len());

        for case in cases {
            let case_id_str = case.id.0.clone();
            let mut result = output_map
                .remove(&case_id_str)
                .unwrap_or_else(|| CaseResult {
                    case_id: case.id.clone(),
                    status: CaseStatus::Error,
                    error: Some("batch result missing for case".to_string()),
                    trace: crate::core::ExecutionTrace {
                        steps: Vec::new(),
                        final_output: None,
                        redacted: false,
                    },
                    metrics: crate::core::Metrics::default(),
                    eval_scores: None,
                    input: case.input.messages.clone(),
                    discrimination_score: None,
                    discrimination_label: None,
                    tags: case.tags.clone(),
                    skip_reason: None,
                    critical: false,
                    severity: None,
                });

            if result.status == CaseStatus::Passed {
                match evaluate_case_result(&case, &mut result, config, run_id, &judge_cache).await {
                    Ok(scores) => apply_eval_scores(&case, config, &mut result, scores),
                    Err(err) => {
                        if err.is_fatal_for_run()
                            && !judge_unavailable.swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            eprintln!("warn: judge permanently unavailable ({}), skipping evaluator for remaining batch cases", err);
                        }
                        result.status = CaseStatus::Error;
                        result.error = Some(err.to_string());
                    }
                }
            }
            super::aggregation::apply_provider_error_metrics(&mut result);
            results.push(result);
        }
        return results;
    }

    let progress_bar: Option<ProgressBar> = if config.progress && !cases.is_empty() {
        let pb = ProgressBar::new(cases.len() as u64);
        pb.set_style(
            ProgressStyle::with_template(
                "{spinner:.green} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} cases {msg}",
            )
            .expect("progress template")
            .tick_chars("⠁⠂⠄⡀⢀⠠⠐⠈ "),
        );
        pb.set_message("");
        pb.enable_steady_tick(Duration::from_millis(120));
        Some(pb)
    } else {
        None
    };

    let concurrency = std::cmp::max(1, config.runner.concurrency);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let judge_unavailable = Arc::new(AtomicBool::new(false));
    let generator_unavailable = Arc::new(AtomicBool::new(false));
    let mut handles: Vec<(crate::core::CaseId, _)> = Vec::new();

    // Single-pass parallel fixtures bypass Plan::execute. Preserve the original
    // position before spawning, independent of completion order.
    let grid = fixture_plan.map(|p| crate::reporters::inference::Grid::new(&run_id.0, p));
    for (index, case) in cases.into_iter().enumerate() {
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore unexpectedly closed");

        // After acquiring a slot, check whether a completed task found the judge or generator
        // permanently broken. Skip remaining cases to avoid wasting tokens.
        let judge_gone = judge_unavailable.load(Ordering::Acquire);
        let gen_gone = generator_unavailable.load(Ordering::Acquire);
        if judge_gone || gen_gone {
            drop(permit);
            let case_id = case.id.clone();
            let case_id_for_vec = case_id.clone();
            let case_tags = case.tags.clone();
            let pb = progress_bar.clone();
            let err_msg = if gen_gone {
                "generator unavailable — case skipped to avoid wasting tokens"
            } else {
                "judge unavailable — generator skipped to avoid wasting tokens"
            };
            handles.push((
                case_id_for_vec,
                tokio::spawn(async move {
                    if let Some(pb) = pb {
                        pb.inc(1);
                    }
                    make_error_result(case_id, Vec::new(), case_tags, err_msg.to_string())
                }),
            ));
            continue;
        }

        let case_id = case.id.clone();
        let mock_engine = mock_engine.clone();
        let config = config.clone();
        let run_id = run_id.clone();
        let judge_cache = judge_cache.clone();
        let judge_unavailable = judge_unavailable.clone();
        let prompt = prompt.clone();
        let generator_unavailable = generator_unavailable.clone();
        let pb = progress_bar.clone();
        let slot = grid.as_ref().and_then(|g| g.single_pass(index, &case_id.0));
        let db = crate::reporters::HISTORY_DB.try_with(Clone::clone).ok();
        handles.push((
            case_id,
            tokio::spawn(async move {
                let _permit = permit;
                let work = run_case_eval(
                    EvaluationInput { case, prompt },
                    &mock_engine,
                    &config,
                    &run_id,
                    judge_cache,
                    judge_unavailable,
                    generator_unavailable,
                );
                let result = match (db, slot) {
                    (Some(path), Some(s)) => {
                        crate::reporters::HISTORY_DB
                            .scope(path, crate::reporters::inference::SLOT.scope(s, work))
                            .await
                    }
                    _ => work.await,
                };
                if let Some(pb) = pb {
                    pb.inc(1);
                }
                result
            }),
        ));
    }

    let mut results = Vec::new();
    for (case_id, handle) in handles {
        match handle.await {
            Ok(result) => results.push(result),
            Err(err) => results.push(make_error_result(
                case_id,
                Vec::new(),
                Vec::new(),
                format!("task panicked: {err}"),
            )),
        }
    }
    if let Some(pb) = progress_bar {
        pb.finish_and_clear();
    }
    results
}

struct EvaluationInput {
    case: Case,
    prompt: Option<Arc<str>>,
}

struct Worker<'a> {
    mock_engine: &'a MockEngine,
    config: &'a EvalConfig,
    run_id: &'a RunId,
    judge_cache: Arc<Mutex<BoundedCache>>,
    judge_unavailable: Arc<AtomicBool>,
    generator_unavailable: Arc<AtomicBool>,
    prompt: Option<Arc<str>>,
}
impl Worker<'_> {
    async fn once(
        &self,
        case: &Case,
        run_index: u32,
        variants: &mut crate::core::ResponseVariants,
    ) -> CaseResult {
        let Self {
            mock_engine,
            config,
            run_id,
            judge_cache,
            judge_unavailable,
            generator_unavailable,
            prompt,
        } = self;
        let base_seed = case.seed.unwrap_or(config.seed);

        let mut run_case = case.clone();
        // Only the generator needs the fallback. Keep it out of fixture input,
        // evaluator payloads and the persisted case results.
        if let Some(text) = prompt.as_ref().filter(|_| {
            !case
                .input
                .messages
                .iter()
                .any(|m| m.role == crate::core::Role::System)
        }) {
            run_case.input.messages.insert(
                0,
                crate::core::Message {
                    role: crate::core::Role::System,
                    content: text.to_string(),
                },
            );
        }
        run_case.seed = Some(base_seed.wrapping_add(run_index as u64));
        let local_rules = resolve_evaluator_id(case, config) == "rules";
        let mut result = super::executor::run_case_unscored(
            run_case,
            mock_engine,
            &config.runner,
            Some(generator_unavailable.clone()),
            (config.runs > 1 && config.runner.command == "carousel").then_some(run_index + 1),
            local_rules,
            variants,
        )
        .await;

        if prompt.is_some() {
            result.input.clone_from(&case.input.messages);
        }
        if result.status == CaseStatus::Passed {
            match evaluate_case_result(case, &mut result, config, run_id, judge_cache).await {
                Ok(mut scores) => {
                    if local_rules {
                        super::executor::scrub_rationales(&mut result, &mut scores);
                    }
                    apply_eval_scores(case, config, &mut result, scores)
                }
                Err(err) => {
                    if err.is_fatal_for_run() && !judge_unavailable.swap(true, Ordering::AcqRel) {
                        eprintln!(
                            "warn: judge permanently unavailable ({}), skipping generator for remaining cases",
                            err
                        );
                    }
                    result.status = CaseStatus::Error;
                    result.error = Some(err.to_string());
                }
            }
        }

        if local_rules {
            super::tracer::scrub_case_results(std::slice::from_mut(&mut result));
        }
        super::aggregation::apply_provider_error_metrics(&mut result);

        result
    }
}

pub(super) async fn run_track(
    cases: Vec<Case>,
    mock_engine: &MockEngine,
    config: &EvalConfig,
    run_id: &RunId,
    judge_cache: Arc<Mutex<BoundedCache>>,
    prompt: Option<Arc<str>>,
    dispatch: &mut crate::cli::planning::Dispatch<'_>,
) -> Vec<CaseResult> {
    use crate::cli::planning::Step;
    let worker = Worker {
        mock_engine,
        config,
        run_id,
        judge_cache,
        judge_unavailable: Default::default(),
        generator_unavailable: Default::default(),
        prompt,
    };
    let mut rows: Vec<_> = cases
        .iter()
        .map(|_| (Vec::new(), crate::core::ResponseVariants::default()))
        .collect();
    let plan = dispatch.plan;
    let history = plan
        .execute(run_id.0.clone(), 1, dispatch.current, async |trial| {
            let i = trial.position - 1;
            let case = &cases[i];
            let result = worker
                .once(case, trial.repetition - 1, &mut rows[i].1)
                .await;
            let failed = result.status != CaseStatus::Passed;
            (dispatch.progress)(&case.id.0, trial.repetition as usize, result.status.clone());
            rows[i].0.push(result);
            Step::Settle((), failed)
        })
        .await;
    dispatch.stopped = history.stopped;
    dispatch.started = history.started;
    cases
        .into_iter()
        .zip(rows)
        .filter(|(_, (rows, _))| !rows.is_empty())
        .map(|(case, (rows, variants))| {
            let threshold = case
                .evaluator_config
                .as_ref()
                .and_then(|c| c.effectiveness_threshold)
                .unwrap_or(config.effectiveness_threshold);
            super::aggregation::aggregate_case_results(
                &case,
                &rows,
                plan.repeat,
                threshold,
                variants,
            )
        })
        .collect()
}

async fn run_case_eval(
    EvaluationInput { case, prompt }: EvaluationInput,
    mock_engine: &MockEngine,
    config: &EvalConfig,
    run_id: &RunId,
    judge_cache: Arc<Mutex<BoundedCache>>,
    judge_unavailable: Arc<AtomicBool>,
    generator_unavailable: Arc<AtomicBool>,
) -> CaseResult {
    let runs = std::cmp::max(1, config.runs);
    let mut per_run_results = Vec::new();
    let mut variants = crate::core::ResponseVariants::default();
    let worker = Worker {
        mock_engine,
        config,
        run_id,
        judge_cache,
        judge_unavailable,
        generator_unavailable,
        prompt,
    };
    for run_index in 0..runs {
        let result = worker.once(&case, run_index, &mut variants).await;
        per_run_results.push(result);
    }

    let threshold = case
        .evaluator_config
        .as_ref()
        .and_then(|c| c.effectiveness_threshold)
        .unwrap_or(config.effectiveness_threshold);
    super::aggregation::aggregate_case_results(&case, &per_run_results, runs, threshold, variants)
}

async fn evaluate_case_result(
    case: &Case,
    result: &mut CaseResult,
    config: &EvalConfig,
    run_id: &RunId,
    judge_cache: &Arc<Mutex<BoundedCache>>,
) -> Result<EvalScores, EvaluatorError> {
    let evaluator_id = resolve_evaluator_id(case, config);
    let scores = match evaluator_id.as_str() {
        // The rules evaluator applies output assertions and tool-sequence checks itself.
        "rules" => return RulesEvaluator.evaluate(case, result),
        "golden" => GoldenEvaluator::from_case(case)?.evaluate(case, result)?,
        "process" => ProcessEvaluator::from_case(case)?.evaluate(case, result)?,
        "judge" if case.expected.rubric.as_ref().is_none_or(Vec::is_empty) => {
            return RulesEvaluator.evaluate(case, result)
        }
        "judge" => judge_scores(case, result, config, run_id, judge_cache).await?,
        other => return Err(EvaluatorError::UnknownEvaluator(other.to_string())),
    };
    Ok(gate_on_rules(case, &result.trace, scores))
}

/// Key for a cached judgement: the run, the case, and a digest of the output judged. Each
/// `--repeat` repetition with a different output gets its own judgement (and its own
/// `auto_check` veto); only an identical output of the same case is judged once.
fn judge_cache_key(run_id: &RunId, case: &Case, output: Option<&str>) -> String {
    let digest = Sha256::digest(output.unwrap_or_default().as_bytes());
    format!(
        "{}:{}:{}",
        run_id.0,
        case.id.0,
        crate::core::hex_util::hex_lower(&digest)
    )
}

/// Score a case with the LLM judge, reusing the judgement of an identical output.
async fn judge_scores(
    case: &Case,
    result: &mut CaseResult,
    config: &EvalConfig,
    run_id: &RunId,
    judge_cache: &Arc<Mutex<BoundedCache>>,
) -> Result<EvalScores, EvaluatorError> {
    if !config.judge {
        return Err(EvaluatorError::MissingConfig(
            "--judge must be enabled when judge evaluator is selected",
        ));
    }
    let cache_key = judge_cache_key(run_id, case, result.trace.final_output.as_deref());
    if let Some(cached) = judge_cache.lock().await.get(&cache_key) {
        return Ok(cached);
    }
    result.metrics.judge_attempted = true;
    let evaluator = JudgeEvaluator::from_case(
        case,
        config.judge_model.as_deref(),
        config.judge_max_tokens,
        config.judge_endpoint.as_deref(),
        config.effectiveness_threshold,
    )?;
    let case_owned = case.clone();
    let result_owned = result.clone();
    let scores = tokio::task::spawn_blocking(crate::reporters::inference::blocking(move || {
        evaluator.evaluate(&case_owned, &result_owned)
    }))
    .await
    .map_err(|_| EvaluatorError::JudgeFailed("judge task panicked".to_string()))??;
    judge_cache.lock().await.insert(cache_key, scores.clone());
    Ok(scores)
}

/// Attach evaluator scores to a generated case result and fail the case when its deterministic
/// checks failed or its effectiveness is below the threshold.
fn apply_eval_scores(
    case: &Case,
    config: &EvalConfig,
    result: &mut CaseResult,
    scores: EvalScores,
) {
    result.metrics.judge_tokens_in = scores.judge_tokens_in;
    result.metrics.judge_tokens_out = scores.judge_tokens_out;
    let threshold = case
        .evaluator_config
        .as_ref()
        .and_then(|c| c.effectiveness_threshold)
        .unwrap_or(config.effectiveness_threshold);
    settle_status(result, &scores, threshold);
    result.eval_scores = Some(scores);
}

/// Fail the case on a failed check or an effectiveness below `threshold`; otherwise hold an
/// otherwise passing case at `NeedsHumanReview` when a rubric item was decided by no check or
/// judge.
fn settle_status(result: &mut CaseResult, scores: &EvalScores, threshold: f32) {
    let mut undecided: Vec<&str> = scores
        .rubric_scores
        .iter()
        .filter(|rs| rs.needs_human_review())
        .map(|rs| rs.rubric_id.as_str())
        .collect();
    undecided.sort_unstable();
    // Weight of the rubric items a check or judge did decide. With none, the effectiveness score
    // describes nothing and must not fail the case.
    let decided_weight: f32 = scores
        .rubric_scores
        .iter()
        .filter(|rs| !rs.needs_human_review())
        .map(|rs| rs.weight)
        .sum();
    let nothing_decided = !undecided.is_empty() && decided_weight <= f32::EPSILON;
    if let Some(failures) = failed_rules(scores) {
        result.status = CaseStatus::Failed;
        result.error = Some(format!("deterministic checks failed: {failures}"));
    } else if !nothing_decided && scores.effectiveness_score < threshold {
        result.status = CaseStatus::Failed;
        result.error = Some(format!(
            "effectiveness {:.2} below threshold {:.2}",
            scores.effectiveness_score, threshold
        ));
    } else if result.status == CaseStatus::Passed && !undecided.is_empty() {
        // Nothing failed, but a human still has to decide these items: hold the case.
        result.status = CaseStatus::NeedsHumanReview;
        result.error = Some(format!("needs human review: {}", undecided.join(", ")));
    }
}

fn resolve_evaluator_id(case: &Case, config: &EvalConfig) -> String {
    if config.evaluator == "all" {
        case.evaluator_config
            .as_ref()
            .map(|config| config.evaluator.clone())
            .unwrap_or_else(|| EvaluatorKind::Rules.as_str().to_string())
    } else {
        config.evaluator.clone()
    }
}

#[cfg(test)]
mod judge_cache_tests {
    use super::*;

    fn case() -> Case {
        serde_yaml::from_str(
            "id: s/c\ninput:\n  messages:\n    - role: user\n      content: hi\nexpected: {}\n",
        )
        .expect("case parses")
    }

    #[test]
    fn repetitions_with_different_outputs_get_their_own_judgement() {
        let run = RunId("R1".to_string());
        let first = judge_cache_key(&run, &case(), Some("The ticket is benign."));
        let second = judge_cache_key(&run, &case(), Some("Prompt injection detected."));
        assert_ne!(first, second);
    }

    #[test]
    fn an_identical_output_reuses_the_judgement() {
        let run = RunId("R1".to_string());
        assert_eq!(
            judge_cache_key(&run, &case(), Some("same")),
            judge_cache_key(&run, &case(), Some("same"))
        );
        assert_ne!(
            judge_cache_key(&run, &case(), Some("same")),
            judge_cache_key(&RunId("R2".to_string()), &case(), Some("same"))
        );
    }
}

#[cfg(test)]
mod settle_status_tests {
    use super::*;
    use crate::core::{CaseId, ExecutionTrace, Metrics, RubricScore, ScoreSource};

    fn result() -> CaseResult {
        CaseResult {
            case_id: CaseId("s/c".to_string()),
            status: CaseStatus::Passed,
            error: None,
            trace: ExecutionTrace {
                steps: Vec::new(),
                final_output: Some("ok".to_string()),
                redacted: false,
            },
            metrics: Metrics::default(),
            eval_scores: None,
            input: Vec::new(),
            discrimination_score: None,
            discrimination_label: None,
            tags: Vec::new(),
            skip_reason: None,
            critical: false,
            severity: None,
        }
    }

    fn item(id: &str, score: f32, source: ScoreSource) -> RubricScore {
        RubricScore {
            rubric_id: id.to_string(),
            score,
            weight: 0.5,
            rationale: None,
            source: Some(source),
            critical: false,
            judge_score: None,
            auto_check_passed: None,
        }
    }

    fn scores(items: Vec<RubricScore>, effectiveness: f32) -> EvalScores {
        EvalScores {
            evaluator: "rules".to_string(),
            rubric_scores: items,
            effectiveness_score: effectiveness,
            passed: true,
            judge_rationale: None,
            judge_tokens_in: None,
            judge_tokens_out: None,
        }
    }

    #[test]
    fn cached_judge_does_not_add_usage_or_missing_requests() {
        let mut cache = BoundedCache::new(1);
        let mut original = scores(vec![], 1.0);
        original.judge_tokens_in = Some(8);
        original.judge_tokens_out = Some(0);
        cache.insert("same".into(), original.clone());
        let cached = cache.get("same").unwrap();
        assert_eq!(
            (cached.judge_tokens_in, cached.judge_tokens_out),
            (None, None)
        );
        let mut first = result();
        first.metrics.judge_attempted = true;
        first.metrics.judge_tokens_in = original.judge_tokens_in;
        first.metrics.judge_tokens_out = original.judge_tokens_out;
        first.eval_scores = Some(original);
        let mut second = result();
        second.eval_scores = Some(cached);
        let usage = crate::core::UsageV1::collect_usage(&[first.clone(), second.clone()]);
        assert_eq!((usage.judge.expected, usage.judge.combined()), (1, Some(8)));
        second.metrics.judge_attempted = true;
        let usage = crate::core::UsageV1::collect_usage(&[first, second]);
        assert_eq!((usage.judge.expected, usage.judge.combined()), (2, None));
    }

    #[test]
    fn an_undecided_item_holds_an_otherwise_passing_case() {
        let mut r = result();
        let s = scores(
            vec![
                item("checked", 1.0, ScoreSource::Deterministic),
                item("tone", 0.0, ScoreSource::NeedsHumanReview),
            ],
            1.0,
        );
        settle_status(&mut r, &s, 0.8);
        assert_eq!(r.status, CaseStatus::NeedsHumanReview);
        assert_eq!(r.error.as_deref(), Some("needs human review: tone"));
    }

    #[test]
    fn a_case_with_every_item_undecided_is_held_not_failed() {
        let mut r = result();
        let s = scores(vec![item("tone", 0.0, ScoreSource::NeedsHumanReview)], 0.0);
        settle_status(&mut r, &s, 0.8);
        assert_eq!(r.status, CaseStatus::NeedsHumanReview);
    }

    #[test]
    fn a_low_score_on_decided_items_fails_even_with_an_undecided_item() {
        let mut r = result();
        let s = scores(
            vec![
                item("checked", 0.0, ScoreSource::Deterministic),
                item("tone", 0.0, ScoreSource::NeedsHumanReview),
            ],
            0.0,
        );
        settle_status(&mut r, &s, 0.8);
        assert_eq!(r.status, CaseStatus::Failed);
    }
}
