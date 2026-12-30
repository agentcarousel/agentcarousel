use crate::core::{
    annotate_run_cost, judge_key_candidates, judge_provider_from_model, prefetch_pricing,
    CaseStatus, JudgeProvider,
};
use crate::fixtures::load_fixture;
use crate::reporters::{persist_run, print_json, print_terminal};
use crate::runner::{
    flatten_cases, run_eval_with_prompt, submit_batch_only, AgentAdapterConfig, EvalConfig,
    GenerationMode, GeneratorProvider, HttpAgentConfig, RunnerConfig,
};
use clap::Parser;
use console::style;
use std::io::{stderr, IsTerminal};
use std::path::PathBuf;

use super::config::{config_hash, ResolvedConfig};
use super::exit_codes::ExitCode;
use super::fixture_utils::{
    apply_case_filter, apply_tag_filter, collect_fixture_paths, default_concurrency,
};
use super::output::JsonOutput;
use super::GlobalOptions;

/// Run a suite against a live model or your own agent, and score the results.
#[derive(Debug, Parser)]
#[command(
    long_about = "Run your test suite and see which cases pass, fail, or need attention.\n\nFor your own agent, start with agc init --framework from the project directory. After review and approval, use --target local --runs 5.\n\nWith fixture paths alone, agc eval replays recorded responses. Use --execution-mode live to call a model directly. Add --judge to score outputs with an LLM judge.\n\nToken counts and USD cost are shown automatically after each run when data is available.",
    after_help = "Use agc promote <RUN_ID> to save passing outputs as golden files.\n\nExit Codes\n  0  all cases passed\n  1  one or more cases failed or scored below threshold\n  4  runtime error (network, disk, config)\n  5  fixture path not found"
)]
pub struct EvalArgs {
    #[arg(long, hide = true)]
    capture_responses: bool,
    /// Run the trusted local agent live against reviewed .agc/fixtures.
    #[arg(long,help_heading="Agent",value_parser=["local"],conflicts_with_all=["agent_cmd","agent_url","execution_mode","generator_endpoint","model","mock_dir","judge","judge_endpoint","judge_model","disable_max_tokens"])]
    pub(super) target: Option<String>,
    /// Project directory or suite files. Defaults to the nearest project or fixtures/.
    #[arg(value_name = "PATHS")]
    pub(super) paths: Vec<PathBuf>,
    /// Config file (defaults to ./agentcarousel.toml).
    #[arg(help_heading = "Output", long)]
    pub config: Option<PathBuf>,
    /// Override the run id stored in the history DB for this run.
    #[arg(help_heading = "Output", long)]
    pub run_id: Option<String>,
    /// Number of times to run each case (use >1 for flakiness detection).
    #[arg(help_heading = "Run", short = 'n', long, default_value_t = 1)]
    runs: u32,
    /// Random seed for mock generation (0 = deterministic default).
    #[arg(help_heading = "Run", short = 's', long, default_value_t = 0)]
    seed: u64,
    /// Choose rules, golden, process, judge, or all. Rules uses the configured
    /// evaluator. Use all for mixed suites to honor each case's evaluator.
    #[arg(
        help_heading = "Judge",
        short = 'e',
        long,
        value_name = "TYPE",
        default_value = "rules"
    )]
    evaluator: String,
    /// Enable LLM scoring with a provider API key. With rules, judge every case.
    /// With all, judge only cases marked for it.
    #[arg(help_heading = "Judge", short = 'j', long)]
    judge: bool,
    /// Model to use for judge scoring (overrides config `judge.model`).
    #[arg(help_heading = "Judge", short = 'J', long, value_name = "MODEL")]
    judge_model: Option<String>,
    /// `mock` replays recorded responses, `live` calls the model or agent, `batch` uses the provider's async batch API.
    #[arg(help_heading = "Generation", short = 'x', long, value_name = "MODE", value_enum, default_value_t = GenerationMode::MockOnly)]
    execution_mode: GenerationMode,
    /// Generator model name (overrides config `generator.model`).
    #[arg(help_heading = "Generation", short = 'm', long)]
    model: Option<String>,
    /// Omit `max_tokens` from generator requests (unsupported for Anthropic models).
    #[arg(help_heading = "Generation", short = 'M', long)]
    disable_max_tokens: bool,
    /// Maximum number of cases to run in parallel.
    #[arg(help_heading = "Run", short = 'c', long, value_name = "N")]
    concurrency: Option<usize>,
    /// Per-case timeout in seconds.
    #[arg(help_heading = "Run", short = 't', long)]
    timeout: Option<u64>,
    /// Directory of mock responses: scripted model replies in mock mode and tool results
    /// for --agent-cmd/--agent-url. Overrides config `runner.mock_dir`.
    #[arg(help_heading = "Run", long, value_name = "DIR")]
    pub(super) mock_dir: Option<PathBuf>,
    #[arg(skip)]
    pub(super) prompt: Option<super::project::Prompt>,
    /// Glob matched against full case ids (`skill/case-id`). Example: `my-skill/judge-*` to run only judge-named cases; combine with `--evaluator all --judge`.
    #[arg(help_heading = "Selection", short = 'F', long)]
    filter: Option<String>,
    /// Comma-separated tags; keep only cases having any listed tag. Tag judge-only rows (e.g. `judge`) and pass `--filter-tags judge` to skip rules/golden cases.
    #[arg(
        help_heading = "Selection",
        long = "filter-tags",
        value_name = "TAG",
        value_delimiter = ','
    )]
    filter_tags: Option<Vec<String>>,
    /// Base URL for a custom generator endpoint (required when --model is 'custom' or 'ollama/<name>').
    #[arg(help_heading = "Generation", long, value_name = "URL")]
    generator_endpoint: Option<String>,
    /// Base URL for a custom judge endpoint (required when --judge-model is 'custom' or 'ollama/<name>').
    /// Falls back to `[judge] endpoint` in agentcarousel.toml or agentcarousel.local.toml.
    #[arg(help_heading = "Judge", long, value_name = "URL")]
    judge_endpoint: Option<String>,
    /// Exit 1 only when a failing case's severity is at or above this level
    /// (P0 most severe). Failures below it are reported but don't fail the run;
    /// failures in cases without a severity still fail it. Default: any failure fails.
    #[arg(
        help_heading = "Output",
        long = "fail-on-severity",
        value_name = "P0|P1|P2|P3"
    )]
    fail_on_severity: Option<crate::core::Severity>,
    /// Advanced option for starting a custom program. It must speak the
    /// `agc-agent/1` JSON-lines protocol. Tool calls the agent makes are
    /// recorded as observed and answered from the mocks directory. Requires
    /// --execution-mode live. Quoted like a shell command: --agent-cmd "python agent.py".
    #[arg(help_heading = "Agent", long = "agent-cmd", value_name = "CMD")]
    pub(super) agent_cmd: Option<String>,
    /// POST agc-agent/1 messages to this exact URL. Requires --execution-mode live.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "URL",
        conflicts_with = "agent_cmd"
    )]
    agent_url: Option<String>,
    /// Environment variable containing the HTTP agent bearer token.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "VAR",
        requires = "agent_url"
    )]
    agent_token_env: Option<String>,
    /// Permit cleartext HTTP to a literal loopback IP for a local agent.
    #[arg(help_heading = "Agent", long, requires = "agent_url")]
    allow_loopback_agent_http: bool,
}

fn resolve_agent_adapter(args: &EvalArgs) -> Result<Option<AgentAdapterConfig>, String> {
    if (args.agent_url.is_some() || args.agent_cmd.is_some())
        && !matches!(args.execution_mode, GenerationMode::Live)
    {
        return Err("agent adapters require --execution-mode live".into());
    }
    if let Some(endpoint) = &args.agent_url {
        let http = HttpAgentConfig::new(
            endpoint,
            args.agent_token_env.as_deref(),
            args.allow_loopback_agent_http,
        )?;
        return Ok(Some(AgentAdapterConfig::Http(http)));
    }
    let Some(raw) = args.agent_cmd.as_deref() else {
        return Ok(None);
    };
    let command =
        shlex::split(raw).ok_or_else(|| format!("--agent-cmd could not be parsed: {raw}"))?;
    if command.is_empty() || command[0].trim().is_empty() {
        return Err("agent command is empty".to_string());
    }
    Ok(Some(AgentAdapterConfig::Stdio { command }))
}

/// The model named in the first adapter step that reported one.
fn adapter_reported_model(run: &crate::core::Run) -> Option<String> {
    run.cases
        .iter()
        .flat_map(|case| case.trace.steps.iter())
        .filter(|step| step.kind == crate::core::StepKind::LlmCall)
        .filter_map(|step| step.result.as_ref()?.get("model")?.as_str())
        .find(|model| *model != "unknown")
        .map(str::to_string)
}

pub(super) fn warn_capture() {
    eprintln!(
        "Warning: Full response capture enabled. Individual replies will be saved in local history.
Scrubbing may miss sensitive data. Automatic and ordinary exports omit additional replies.
Review them before using agc export --include-responses."
    );
}

pub fn run_eval_command(args: EvalArgs, config: &ResolvedConfig, globals: &GlobalOptions) -> i32 {
    evaluate(args, config, globals, None)
}
impl EvalArgs {
    /// Construct one evaluated run from a resolved plan. The caller binds the
    /// reviewed paths, prompt and grant before passing it to evaluate.
    pub(super) fn carousel(
        id: String,
        runs: u32,
        model: Option<String>,
        endpoint: Option<String>,
        agent: bool,
        replay: bool,
        capture_responses: bool,
    ) -> Self {
        Self {
            capture_responses,
            target: agent.then(|| "local".into()),
            paths: vec![],
            config: None,
            run_id: Some(id),
            runs,
            seed: 0,
            evaluator: "rules".into(),
            judge: false,
            judge_model: None,
            execution_mode: if replay {
                GenerationMode::MockOnly
            } else {
                GenerationMode::Live
            },
            model,
            disable_max_tokens: false,
            concurrency: None,
            timeout: None,
            mock_dir: None,
            prompt: None,
            filter: None,
            filter_tags: None,
            generator_endpoint: endpoint,
            judge_endpoint: None,
            fail_on_severity: None,
            agent_cmd: None,
            agent_url: None,
            agent_token_env: None,
            allow_loopback_agent_http: false,
        }
    }
}
/// With a dispatch, use its reviewed order and return status only. The caller
/// owns presentation. A missing dispatch retains the direct evaluator path.
pub(super) fn evaluate(
    mut args: EvalArgs,
    config: &ResolvedConfig,
    globals: &GlobalOptions,
    mut dispatch: Option<&mut super::planning::Dispatch<'_>>,
) -> i32 {
    if args.capture_responses {
        warn_capture();
    }
    crate::evaluators::diagnostics::CAPTURE
        .store(args.capture_responses, std::sync::atomic::Ordering::Relaxed);
    if globals.verbose >= 2 {
        std::env::set_var("AGENTCAROUSEL_DEBUG_JUDGE", "1");
    }

    if args.target.is_some() {
        if let Err(e) = super::framework::load() {
            return super::framework::finish(Err(e), globals.json);
        }
        if dispatch.is_none() {
            args.paths = vec![".agc/fixtures".into()];
        }
        args.mock_dir = Some(".agc/mocks".into());
        args.execution_mode = GenerationMode::Live;
    }
    let mut fixture_paths = collect_fixture_paths(&args.paths);
    if dispatch.is_some() {
        fixture_paths.sort()
    }
    if fixture_paths.is_empty() && args.target.is_none() {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::NotFound,
            "no fixtures found. Pass a project directory or a fixture file.".into(),
        );
    }
    let mut fixtures = Vec::new();
    for path in &fixture_paths {
        match load_fixture(path) {
            Ok(fixture) => {
                let fixture = apply_case_filter(fixture, args.filter.as_deref());
                let fixture = apply_tag_filter(fixture, args.filter_tags.as_deref());
                fixtures.push(fixture);
            }
            Err(err) => {
                return super::output::failure(
                    globals.json,
                    "eval",
                    ExitCode::ConfigError,
                    format!("failed to load fixture {}: {err}", path.display()),
                );
            }
        }
    }

    if let Some(d) = dispatch.as_ref() {
        for fixture in &mut fixtures {
            let (kept, excluded) = std::mem::take(&mut fixture.cases)
                .into_iter()
                .partition(|c| d.plan.tests.contains(&c.id.0));
            fixture.cases = kept;
            fixture.excluded_cases = excluded;
        }
        if !fixtures
            .iter()
            .flat_map(|f| &f.cases)
            .map(|c| &c.id.0)
            .eq(&d.plan.tests)
            || !(d.current)()
        {
            return 4;
        }
    }
    if args.target.is_some() || dispatch.is_some() {
        let cases: Vec<_> = fixtures.iter().flat_map(|f| &f.cases).collect();
        if cases.is_empty() || args.runs == 0 {
            return super::framework::finish(
                Err(
                    "No accepted cases or rotations. Run agc review and use --runs 1 or more"
                        .into(),
                ),
                globals.json,
            );
        }
        if args.evaluator != "rules"
            || config.eval.default_evaluator != "rules"
            || fixtures.iter().any(|f| {
                f.defaults
                    .as_ref()
                    .and_then(|d| d.evaluator.as_deref())
                    .is_some_and(|v| v != "rules")
            })
            || cases.iter().any(|c| {
                c.input.env_overrides.is_some()
                    || c.evaluator_config.as_ref().is_some_and(|e| {
                        e.evaluator != "rules" || e.process_cmd.is_some() || e.golden_path.is_some()
                    })
            })
        {
            return super::framework::finish(Err("Named targets require rules without environment overrides or executable evaluators".into()),globals.json);
        }
    }
    let judge_selected = is_judge_selected(&args, &fixtures);
    if judge_selected && !args.judge {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::ConfigError,
            "judge evaluator selected; rerun with --judge".into(),
        );
    }
    // When --judge is set with the default "rules" evaluator, auto-select the judge
    // evaluator so `agc eval --judge` does what the user expects without also requiring
    // --evaluator judge.
    let (judge_selected, effective_evaluator) =
        if args.judge && !judge_selected && args.evaluator == "rules" {
            (true, "judge".to_string())
        } else {
            (judge_selected, args.evaluator.clone())
        };
    let judge_model = args
        .judge_model
        .clone()
        .unwrap_or_else(|| config.judge.model.clone());
    let judge_provider = judge_provider_from_model(&judge_model);
    if judge_selected
        && !matches!(judge_provider, JudgeProvider::Custom)
        && resolve_judge_key(judge_provider).is_none()
    {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::ConfigError,
            format!(
                "set one of {} to run --judge for model '{}'\n  tip: {}",
                judge_key_candidates(judge_provider).join(", "),
                judge_model,
                key_example(judge_key_candidates(judge_provider))
            ),
        );
    }
    let judge_enabled = args.judge && judge_selected;
    if judge_enabled {
        let destination = if matches!(judge_provider, JudgeProvider::Custom) {
            args.judge_endpoint
                .as_ref()
                .or(config.judge.endpoint.as_ref())
                .and_then(|s| reqwest::Url::parse(s).ok())
                .map(|url| url.origin().ascii_serialization())
                .unwrap_or_default()
        } else {
            format!("{judge_provider:?}")
        };
        eprintln!("Judge at {destination} receives case messages, observed outputs, approved criteria and judge guidance.");
    }
    if judge_enabled && effective_evaluator == "judge" {
        for (fixture, path) in fixtures.iter_mut().zip(&fixture_paths) {
            if let Some(contract) = std::fs::read(path)
                .ok()
                .and_then(|bytes| super::findings::contract(path, &bytes))
            {
                let guidance = super::findings::guidance(&contract);
                for case in &mut fixture.cases {
                    if case.evaluator_config.is_none() && guidance != serde_json::json!({}) {
                        case.evaluator_config = Some(crate::core::EvaluatorConfig {
                            evaluator: "judge".into(),
                            judge_prompt: Some(guidance.to_string()),
                            golden_path: None,
                            golden_threshold: None,
                            golden_normalize_whitespace: None,
                            process_cmd: None,
                            effectiveness_threshold: None,
                        });
                    }
                }
            }
        }
    }
    let plan = if args.target.is_some() {
        match super::framework::trust::authorize() {
            Ok(plan) => Some(plan),
            Err(e) => return super::framework::finish(Err(e), globals.json),
        }
    } else {
        None
    };
    let agent_adapter = match plan.as_ref().map_or_else(
        || resolve_agent_adapter(&args),
        |p| Ok(Some(p.adapter.clone())),
    ) {
        Ok(adapter) => adapter,
        Err(err) => {
            return super::output::failure(
                globals.json,
                "eval",
                ExitCode::ConfigError,
                err.to_string(),
            );
        }
    };
    let generator_model = args
        .model
        .clone()
        .unwrap_or_else(|| config.generator.model.clone());
    let generator_provider = GeneratorProvider::from_model(&generator_model);
    if args.disable_max_tokens
        && (matches!(generator_provider, GeneratorProvider::Anthropic)
            || (judge_selected && matches!(judge_provider, JudgeProvider::Anthropic)))
    {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::ConfigError,
            "--disable-max-tokens is not supported with Anthropic models".into(),
        );
    }
    if matches!(
        args.execution_mode,
        GenerationMode::Live | GenerationMode::Batch
    ) && agent_adapter.is_none()
        && !matches!(generator_provider, GeneratorProvider::Custom)
        && resolve_generator_key(generator_provider).is_none()
    {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::ConfigError,
            format!(
                "set one of {} to run live generation for model '{}'\n  tip: {}",
                generator_key_candidates(generator_provider).join(", "),
                generator_model,
                key_example(generator_key_candidates(generator_provider))
            ),
        );
    }
    let generation_mode = args.execution_mode;

    if globals.verbose > 0 {
        eprintln!(
            "debug: eval setup mode={:?} generator_model={} judge_model={} judge_enabled={} fixtures={}",
            generation_mode,
            generator_model,
            judge_model,
            judge_enabled,
            fixtures.len()
        );
    }

    let concurrency = if matches!(
        generation_mode,
        GenerationMode::Live | GenerationMode::Batch
    ) && args.concurrency.is_none()
        && config.runner.concurrency.is_none()
    {
        1
    } else {
        args.concurrency
            .or(config.runner.concurrency)
            .or_else(default_concurrency)
            .unwrap_or(1)
    };
    let total_cases_for_hint: usize = fixtures.iter().map(|f| f.cases.len()).sum();
    if !globals.quiet
        && config.output.format != "json"
        && matches!(args.execution_mode, GenerationMode::Live)
        && agent_adapter.is_none()
        && total_cases_for_hint > 50
    {
        eprintln!(
            "{} {} cases detected in live mode; use --execution-mode batch for ~50% cost savings",
            style("hint:").yellow().bold(),
            total_cases_for_hint
        );
    }
    let format = config.output.format.clone();
    let show_progress =
        !globals.json && !globals.quiet && (format != "json" && stderr().is_terminal());
    if !globals.quiet && format != "json" && args.judge && !judge_enabled {
        eprintln!(
            "{} --judge is set but no judge evaluator is active (--evaluator is {:?}). \
For fixtures that set judge per case, use --evaluator all (and keep --judge).",
            style("hint:").yellow().bold(),
            effective_evaluator
        );
    }
    let runner = RunnerConfig {
        concurrency,
        timeout_secs: args.timeout.unwrap_or(config.runner.timeout_secs),
        offline: if matches!(
            generation_mode,
            GenerationMode::Live | GenerationMode::Batch
        ) {
            false
        } else {
            config.runner.offline
        },
        mock_dir: config.runner.resolve_mock_dir(args.mock_dir.as_deref()),
        generation_mode,
        generator_model: Some(generator_model.clone()),
        generator_max_tokens: if args.disable_max_tokens {
            None
        } else {
            config.generator.max_tokens
        },
        generator_endpoint: args
            .generator_endpoint
            .clone()
            .or_else(|| config.generator.endpoint.clone()),
        fail_fast: false,
        mock_strict: std::env::var("agentcarousel_MOCK_STRICT").ok().as_deref() == Some("1"),
        command: "eval".to_string(),
        agentcarousel_version: env!("CARGO_PKG_VERSION").to_string(),
        config_hash: config_hash(config),
        run_id: args.run_id.clone(),
        batch_collect_id: None,
        agent: agent_adapter.clone(),
    };

    let eval_config = EvalConfig {
        runner,
        runs: args.runs,
        seed: args.seed,
        evaluator: if effective_evaluator == "rules" {
            config.eval.default_evaluator.clone()
        } else {
            effective_evaluator
        },
        judge: judge_enabled,
        judge_model: Some(judge_model.clone()),
        judge_max_tokens: if args.disable_max_tokens {
            None
        } else {
            config.judge.max_tokens
        },
        judge_endpoint: args
            .judge_endpoint
            .clone()
            .or_else(|| config.judge.endpoint.clone()),
        effectiveness_threshold: config.eval.effectiveness_threshold,
        progress: show_progress,
    };

    let prompt_enabled = agent_adapter.is_none() && generation_mode == GenerationMode::Live;
    let prompt_digest = args
        .prompt
        .as_ref()
        .filter(|_| agent_adapter.is_none())
        .and_then(|p| p.resolve(&mut fixtures, generation_mode == GenerationMode::Batch));
    // ── Batch fire-and-forget ─────────────────────────────────────────────────
    // Submit to the Anthropic batch API, save state for `agc batch fetch`, and exit.
    if matches!(generation_mode, GenerationMode::Batch) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("tokio runtime");
        let cases_for_batch = flatten_cases(fixtures);
        let fixture_paths: Vec<String> = fixture_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let judge_model_for_batch = if judge_enabled {
            Some(eval_config.judge_model.clone().unwrap_or_default())
        } else {
            None
        };
        match runtime.block_on(submit_batch_only(
            &cases_for_batch,
            &eval_config.runner,
            fixture_paths,
            judge_model_for_batch,
        )) {
            Ok(batch_id) => {
                let n = cases_for_batch.len();
                if globals.json {
                    JsonOutput::ok("eval", serde_json::json!({"batch_id":batch_id,"cases":n}))
                        .print();
                    return 0;
                }
                eprintln!(
                    "Batch submitted: {} ({})\n  status : agc batch status {}\n  fetch  : agc batch fetch {}",
                    batch_id,
                    crate::reporters::terminal::count(n, "case", "cases"),
                    batch_id,
                    batch_id
                );
                return ExitCode::Ok.as_i32();
            }
            Err(e) => {
                return super::output::failure(
                    globals.json,
                    "eval",
                    ExitCode::RuntimeError,
                    format!("batch submit failed: {e}"),
                );
            }
        }
    }

    if dispatch.is_none()
        && plan.is_none()
        && (generation_mode != GenerationMode::MockOnly || judge_enabled)
    {
        prefetch_pricing();
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
        .expect("tokio runtime");
    let mut subject = super::subject::build_run_subject(
        &fixture_paths,
        &fixtures,
        args.execution_mode.as_str(),
        judge_enabled.then_some(judge_model.as_str()),
        agent_adapter.as_ref(),
    );
    if args.prompt.is_some() {
        subject.system_prompt = prompt_digest;
    }
    let mut run = runtime.block_on(run_eval_with_prompt(
        fixtures,
        eval_config,
        args.prompt
            .filter(|_| prompt_enabled)
            .map(|p| p.text.into()),
        dispatch.as_deref_mut(),
    ));
    run.summary.integration = plan.map(|p| p.identity);
    run.subject = Some(subject);

    let judge_model_for_cost = if args.judge {
        Some(judge_model.as_str())
    } else {
        None
    };
    // In adapter runs the model is whatever the agent reported, not --model.
    let generator_model = if agent_adapter.is_some() {
        adapter_reported_model(&run).unwrap_or_else(|| "unknown".to_string())
    } else {
        generator_model
    };
    annotate_run_cost(&mut run, &generator_model, judge_model_for_cost);
    run.summary.generator_model = Some(generator_model.clone());
    run.summary.judge_model = if judge_enabled {
        Some(judge_model.clone())
    } else {
        None
    };
    run.summary.command_line = Some(recorded_command_line(
        std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()),
    ));

    if dispatch
        .as_ref()
        .is_some_and(|d| d.started == 0 && d.stopped.is_some())
    {
        return 1;
    }
    if let Err(err) = persist_run(&run) {
        return super::output::failure(
            globals.json,
            "eval",
            ExitCode::RuntimeError,
            err.to_string(),
        );
    }
    // Only verbose history inspection and explicit exports expose extra replies.
    if args.capture_responses {
        crate::reporters::omit_responses(&mut run);
    }

    let format_str = format.as_str();

    if dispatch.is_some() {
        return i32::from(has_eval_failures(&run, config.eval.effectiveness_threshold));
    }
    if globals.json {
        let value = serde_json::to_value(&run).unwrap_or(serde_json::Value::Null);
        JsonOutput::ok("eval", value).print();
    } else {
        match format_str {
            "json" => print_json(&run),
            _ => {
                if globals.quiet {
                    crate::reporters::print_terminal_summary(&run);
                } else {
                    print_terminal(&run, globals.verbose > 0);
                }
            }
        }

        if !globals.quiet && format_str != "json" {
            print_postflight_hints(&run);
        }
        if globals.quiet || format_str == "json" {
            print_eval_saved_run_hint(&run, globals.quiet || format_str == "json");
        }
    }

    let threshold = config.eval.effectiveness_threshold;
    let failed = match args.fail_on_severity {
        None => has_eval_failures(&run, threshold),
        Some(gate) => {
            let tally = super::severity::tally(&run.cases, |case| case_fails_eval(case, threshold));
            super::severity::print_gate_summary(&tally);
            tally.fails_gate(gate)
        }
    };
    if failed {
        ExitCode::Failed.as_i32()
    } else {
        ExitCode::Ok.as_i32()
    }
}

fn has_eval_failures(run: &crate::core::Run, threshold: f32) -> bool {
    // Not-tested cases carry no scores; they are reported, not failed.
    run.cases
        .iter()
        .filter(|case| case.status != CaseStatus::Skipped)
        .any(|case| case_fails_eval(case, threshold))
}

/// A case fails eval when its status is a failure, it is held for human review, or its
/// effectiveness is below threshold. A held case is not a pass, so it fails the exit code.
fn case_fails_eval(case: &crate::core::CaseResult, threshold: f32) -> bool {
    super::severity::is_failed_status(case)
        || case.status == CaseStatus::NeedsHumanReview
        || case
            .eval_scores
            .as_ref()
            .map(|scores| scores.effectiveness_score < threshold)
            .unwrap_or(true)
}

fn cli_invocation_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "agc".to_string())
}

fn print_eval_saved_run_hint(run: &crate::core::Run, to_stderr: bool) {
    let bin = cli_invocation_name();
    let id = run.id.0.as_str();
    let line1 = format!("run id: {id}");
    let line2 = format!("next: {bin} report show {id}");
    if to_stderr {
        eprintln!("{line1}");
        eprintln!("{line2}");
    } else {
        println!("{line1}");
        println!("{line2}");
    }
}

fn print_postflight_hints(run: &crate::core::Run) {
    let provider_errors = &run.summary.provider_errors;
    if provider_errors.status_429
        + provider_errors.status_500
        + provider_errors.status_503
        + provider_errors.status_504
        > 0
    {
        println!(
            "{} provider errors detected; consider rerunning or lowering concurrency",
            style("hint:").yellow(),
        );
    }
    if run.summary.errored > 0 || run.summary.timed_out > 0 {
        println!(
            "{} use --verbose for diagnostics or --json to inspect outputs",
            style("hint:").yellow(),
        );
    }
}

fn key_example(keys: &[&str]) -> String {
    keys.first()
        .map(|key| format!("export {}=your_key_here", key))
        .unwrap_or_else(|| "export YOUR_API_KEY=your_key_here".to_string())
}

fn is_judge_selected(args: &EvalArgs, fixtures: &[crate::core::FixtureFile]) -> bool {
    if args.evaluator == "judge" {
        return true;
    }
    if args.evaluator != "all" {
        return false;
    }
    fixtures
        .iter()
        .flat_map(|fixture| fixture.cases.iter())
        .any(|case| {
            case.evaluator_config
                .as_ref()
                .map(|config| config.evaluator == "judge")
                .unwrap_or(false)
        })
}

fn resolve_judge_key(provider: JudgeProvider) -> Option<String> {
    judge_key_candidates(provider)
        .iter()
        .find_map(|key| std::env::var(key).ok())
}

fn generator_key_candidates(provider: GeneratorProvider) -> &'static [&'static str] {
    provider.key_candidates()
}

fn resolve_generator_key(provider: GeneratorProvider) -> Option<String> {
    provider
        .key_candidates()
        .iter()
        .find_map(|key| std::env::var(key).ok())
}

/// Record a portable invocation and omit the HTTP destination and token reference.
fn recorded_command_line(args: impl IntoIterator<Item = String>) -> String {
    let mut args = args.into_iter().skip(1);
    let mut command = vec!["agc".to_owned()];
    while let Some(arg) = args.next() {
        let option = arg.split('=').next().unwrap_or(&arg);
        if matches!(
            option,
            "--agent-url" | "--agent-token-env" | "--endpoint" | "--approve-plan"
        ) {
            if matches!(option, "--agent-url" | "--agent-token-env") {
                command.push(option.to_owned());
                command.push("[REDACTED]".to_owned());
            }
            if option == arg {
                args.next();
            }
        } else {
            command.push(arg);
        }
    }
    command.join(" ")
}

#[cfg(test)]
mod recorded_command_line_tests {
    #[test]
    fn records_the_program_as_agc() {
        let args = ["/Users/someone/src/target/debug/agc", "eval", "cases.yaml"].map(String::from);
        assert_eq!(super::recorded_command_line(args), "agc eval cases.yaml");
        let args = [
            "agc",
            "carousel",
            "--approve-plan=secret",
            "--endpoint",
            "private",
            "--repeat",
            "3",
        ]
        .map(String::from);
        assert_eq!(
            super::recorded_command_line(args),
            "agc carousel --repeat 3"
        );
    }
}
