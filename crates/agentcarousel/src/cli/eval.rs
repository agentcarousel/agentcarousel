use crate::core::{
    annotate_run_cost, judge_key_candidates, judge_provider_from_model, prefetch_pricing,
    CaseStatus, JudgeProvider,
};
use crate::fixtures::load_fixture;
use crate::reporters::{print_json, print_terminal, Reservation};
use crate::runner::{
    flatten_cases, run_eval_with_prompt, submit_batch_only, AgentAdapterConfig, EvalConfig,
    GenerationMode, GeneratorProvider, HttpAgentConfig, RunnerConfig,
};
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

/// Fixture engine settings. Selection, generation and permission come from the
/// enclosing carousel request. Internal fields cannot be supplied through Clap.
#[derive(Debug, clap::Args)]
pub(super) struct EvalArgs {
    #[arg(skip)]
    pub(super) capture_responses: bool,
    #[arg(skip)]
    pub(super) target: Option<String>,
    /// Project directory or suite files. Defaults to the nearest project or fixtures/.
    #[arg(value_name = "PATHS")]
    pub(super) paths: Vec<PathBuf>,
    /// Config file (defaults to ./agentcarousel.toml).
    #[arg(help_heading = "Output", long)]
    pub config: Option<PathBuf>,
    /// Choose an unused fixture run ID. Interrupted runs also consume their IDs.
    #[arg(help_heading = "Output", long)]
    pub run_id: Option<String>,
    #[arg(skip)]
    pub(super) runs: u32,
    #[arg(skip)]
    pub(super) fail_fast: bool,
    /// Random seed for mock generation (0 = deterministic default).
    #[arg(help_heading = "Run", short = 's', long, default_value_t = 0)]
    pub(super) seed: u64,
    /// Choose rules, golden, process, judge, or all. Rules uses the configured
    /// evaluator. Use all for mixed suites to honor each case's evaluator.
    #[arg(
        help_heading = "Judge",
        short = 'e',
        long,
        value_name = "TYPE",
        default_value = "rules"
    )]
    pub(super) evaluator: String,
    /// Enable LLM scoring with a provider API key. With rules, judge every case.
    /// With all, judge only cases marked for it.
    #[arg(help_heading = "Judge", short = 'j', long)]
    pub(super) judge: bool,
    /// Model to use for judge scoring (overrides config `judge.model`).
    #[arg(help_heading = "Judge", short = 'J', long, value_name = "MODEL")]
    pub(super) judge_model: Option<String>,
    #[arg(skip=GenerationMode::Live)]
    pub(super) execution_mode: GenerationMode,
    #[arg(skip)]
    pub(super) model: Option<String>,
    /// Omit `max_tokens` from generator requests (unsupported for Anthropic models).
    #[arg(help_heading = "Generation", short = 'M', long)]
    pub(super) disable_max_tokens: bool,
    /// Maximum number of cases to run in parallel.
    #[arg(help_heading = "Run", short = 'c', long, value_name = "N")]
    pub(super) concurrency: Option<usize>,
    /// Per-case timeout in seconds.
    #[arg(help_heading = "Run", short = 't', long)]
    pub(super) timeout: Option<u64>,
    /// Directory of mock responses: scripted model replies in mock mode and tool results
    /// for --agent-cmd/--agent-url. Overrides config `runner.mock_dir`.
    #[arg(help_heading = "Run", long, value_name = "DIR")]
    pub(super) mock_dir: Option<PathBuf>,
    #[arg(skip)]
    pub(super) prompt: Option<super::project::Prompt>,
    #[arg(skip)]
    pub(super) filter: Option<String>,
    /// Comma-separated tags; keep only cases having any listed tag. Tag judge-only rows (e.g. `judge`) and pass `--filter-tags judge` to skip rules/golden cases.
    #[arg(
        help_heading = "Selection",
        long = "filter-tags",
        value_name = "TAG",
        value_delimiter = ','
    )]
    pub(super) filter_tags: Option<Vec<String>>,
    /// Custom generator URL or local Ollama base (defaults to /api/chat). Use /api/generate for a single prompt.
    #[arg(help_heading = "Generation", long, value_name = "URL")]
    pub(super) generator_endpoint: Option<String>,
    /// Custom judge URL or local Ollama base (defaults to /api/chat). Use /api/generate for a single prompt.
    /// Falls back to `[judge] endpoint` in agentcarousel.toml or agentcarousel.local.toml.
    #[arg(help_heading = "Judge", long, value_name = "URL")]
    pub(super) judge_endpoint: Option<String>,
    /// Exit 1 only when a failing case's severity is at or above this level
    /// (P0 most severe). Failures below it are reported but don't fail the run;
    /// failures in cases without a severity still fail it. Default: any failure fails.
    #[arg(
        help_heading = "Output",
        long = "fail-on-severity",
        value_name = "P0|P1|P2|P3"
    )]
    pub(super) fail_on_severity: Option<crate::core::Severity>,
    /// Advanced option for starting a custom program. It must speak the
    /// `agc-agent/1` JSON-lines protocol. Tool calls the agent makes are
    /// recorded as observed and answered from the mocks directory. Quoted like a shell command: --agent-cmd "python agent.py".
    #[arg(help_heading = "Agent", long = "agent-cmd", value_name = "CMD")]
    pub(super) agent_cmd: Option<String>,
    /// POST agc-agent/1 messages to this exact URL. Requires fresh execution.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "URL",
        conflicts_with = "agent_cmd"
    )]
    pub(super) agent_url: Option<String>,
    /// Environment variable containing the HTTP agent bearer token.
    #[arg(
        help_heading = "Agent",
        long,
        value_name = "VAR",
        requires = "agent_url"
    )]
    pub(super) agent_token_env: Option<String>,
    /// Permit cleartext HTTP to a literal loopback IP for a local agent.
    #[arg(help_heading = "Agent", long, requires = "agent_url")]
    pub(super) allow_loopback_agent_http: bool,
}

fn resolve_agent_adapter(args: &EvalArgs) -> Result<Option<AgentAdapterConfig>, String> {
    if (args.agent_url.is_some() || args.agent_cmd.is_some())
        && !matches!(args.execution_mode, GenerationMode::Live)
    {
        return Err("agent adapters require fresh execution".into());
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
    let command = shlex::split(raw).ok_or_else(|| "Check the quoting in --agent-cmd".to_owned())?;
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
            fail_fast: false,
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
/// Recheck the reviewed fixture sources and tool stubs before dispatch.
fn input_digest(paths: &[PathBuf], mocks: &std::path::Path) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for path in paths {
        hash.update(Sha256::digest(
            std::fs::read(path).map_err(|_| "Check fixture paths.")?,
        ));
    }

    if mocks.exists() {
        let mut files = std::fs::read_dir(mocks)
            .map_err(|_| "Check mock directory.")?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "Check mock files.")?;
        files.sort_by_key(|f| f.path());
        for f in files {
            if f.path().extension().is_some_and(|v| v == "json") {
                hash.update(Sha256::digest(
                    std::fs::read(f.path()).map_err(|_| "Check mock files.")?,
                ));
            }
        }
    }
    Ok(hash.finalize().into())
}

/// Bind the selected fixture role to one local Ollama request before hashing.
/// Explicit flags override settings. A fixture must name its server. Custom
/// providers retain their own URLs and only expose the origin in previews.
fn fixture_endpoint(
    model: &str,
    flag: &mut Option<String>,
    configured: Option<&str>,
    role: &str,
) -> Result<(), String> {
    let Some((provider, name)) = model.split_once('/') else {
        return Ok(());
    };
    if !provider.eq_ignore_ascii_case("ollama") {
        return Ok(());
    }
    if provider != "ollama" || name.trim().is_empty() || crate::providers::ollama::cloud_name(name)
    {
        return Err(format!("Use ollama/<local-model> for the {role}."));
    }
    let raw = flag
        .as_deref()
        .or(configured)
        .ok_or_else(|| format!("Supply --{role}-endpoint http://localhost:11434"))?;
    let url = super::profile::request_url(raw)?;
    if !crate::providers::ollama::local_host(&url) {
        return Err(format!(
            "Use localhost or a private IP for --{role}-endpoint."
        ));
    }
    *flag = Some(url.into());
    Ok(())
}

/// Limit direct execution to rules without environment overrides or executable evaluators.
fn rules_only(
    args: &EvalArgs,
    config: &ResolvedConfig,
    fixtures: &[crate::core::FixtureFile],
) -> bool {
    !(args.evaluator != "rules"
        || config.eval.default_evaluator != "rules"
        || fixtures.iter().any(|f| {
            f.defaults
                .as_ref()
                .and_then(|d| d.evaluator.as_deref())
                .is_some_and(|v| v != "rules")
        })
        || fixtures.iter().flat_map(|f| &f.cases).any(|c| {
            c.input.env_overrides.is_some()
                || c.evaluator_config.as_ref().is_some_and(|e| {
                    e.evaluator != "rules" || e.process_cmd.is_some() || e.golden_path.is_some()
                })
        }))
}

/// Bind explicit adapter, judge and batch requests to the effective inputs.
/// A local mock score has no external destination and needs no grant.
fn review_fixtures(
    args: &EvalArgs,
    config: &ResolvedConfig,
    fixtures: &[crate::core::FixtureFile],
    paths: &[PathBuf],
    req: &super::workflow::FixtureRequest,
    json_mode: bool,
) -> Result<std::ops::ControlFlow<i32, super::planning::Plan>, String> {
    use super::planning::{Options, Source};
    use crate::runtime::observations::Mode;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let offline = args.execution_mode == GenerationMode::MockOnly && !args.judge;
    let mut hash = Sha256::new();
    hash.update(format!(
        "{args:?} {:?} {:?} {:?} {}",
        std::env::current_dir().map_err(|_| "Check project root.")?,
        req.html,
        req.evidence,
        config_hash(config)
    ));
    hash.update(
        serde_json::to_value(fixtures)
            .map_err(|_| "Check fixture inputs.")?
            .to_string(),
    );
    hash.update(input_digest(
        paths,
        &config.runner.resolve_mock_dir(args.mock_dir.as_deref()),
    )?);
    let adapter = args.agent_cmd.is_some() || args.agent_url.is_some();
    let mode = if adapter {
        Mode::Simulated
    } else {
        Mode::Instructions
    };
    let mut destinations = Vec::new();
    let origin = |url: &str| {
        reqwest::Url::parse(url)
            .map(|v| v.origin().ascii_serialization())
            .unwrap_or_else(|_| "Configured endpoint".into())
    };
    let mut chat = false;
    let mut ollama = false;
    let mut role = |model: &str, endpoint: Option<&String>| {
        let mut values = vec![model.to_owned()];
        if let Some(url) = endpoint {
            values.push(if model.starts_with("ollama/") {
                ollama = true;
                chat |= url.ends_with("/api/chat");
                url.clone()
            } else {
                origin(url)
            });
        }
        values
    };
    if let Some(url) = &args.agent_url {
        destinations.push(origin(url))
    } else if args.agent_cmd.is_some() {
        destinations.push("Specified local command".into())
    } else if args.execution_mode != GenerationMode::MockOnly {
        destinations.extend(role(
            args.model.as_ref().unwrap_or(&config.generator.model),
            args.generator_endpoint
                .as_ref()
                .or(config.generator.endpoint.as_ref()),
        ));
    }
    if args.judge {
        destinations.extend(role(
            args.judge_model.as_ref().unwrap_or(&config.judge.model),
            args.judge_endpoint
                .as_ref()
                .or(config.judge.endpoint.as_ref()),
        ));
    }
    let mut permissions = if offline {
        vec![]
    } else {
        vec![format!(
            "{} generation, {} scoring, {} second timeout",
            args.execution_mode.as_str(),
            if args.judge {
                "external judge"
            } else {
                &args.evaluator
            },
            args.timeout.unwrap_or(config.runner.timeout_secs)
        )]
    };
    if chat {
        let policy = crate::providers::custom::CHAT_POLICY;
        permissions.push(policy.into());
        hash.update(policy);
    }
    if !offline && ollama && crate::providers::live_view::requested() {
        let policy = crate::providers::live_view::POLICY;
        permissions.push(policy.into());
        hash.update(policy);
    }
    let binding = crate::core::hex_util::hex_lower(&hash.finalize());
    let source = Source {
        project: "Fixtures".into(),
        target: if offline {
            "Local recordings"
        } else if adapter {
            "Agent"
        } else {
            "Generator"
        }
        .into(),
        suite: "Selected files".into(),
        binding: binding.clone(),
        destinations,
        permissions,
        modes: vec![mode],
        allowed: vec![mode],
        repeat: Some(args.runs),
    };
    let mut plan = Options {
        preview: req.preview,
        fail_fast: args.fail_fast,
        ..Default::default()
    }
    .resolve(
        source,
        fixtures
            .iter()
            .flat_map(|f| &f.cases)
            .map(|c| (c.id.0.as_str(), "", c.tags.as_slice())),
    )?;
    plan.verbose = req.verbose;
    plan.total += fixtures
        .iter()
        .map(|f| f.excluded_cases.len())
        .sum::<usize>();
    if req.preview {
        if json_mode {
            println!(
                "{}",
                json!({"status":"preview","started":0,"plan":plan,"sha256":binding})
            )
        } else {
            println!("{}\n  Plan SHA-256  {}", plan.display(), binding)
        }
        return Ok(std::ops::ControlFlow::Break(0));
    }
    if !offline
        && super::workflow::needs_review(
            req.approval.as_deref(),
            &binding,
            req.ci
                || adapter
                || args.judge
                || args.execution_mode != GenerationMode::Live
                || !rules_only(args, config, fixtures),
            args.model.as_deref().or(Some(&config.generator.model)),
            args.generator_endpoint
                .as_deref()
                .or(config.generator.endpoint.as_deref()),
        )
    {
        if json_mode {
            println!(
                "{}",
                json!({"status":"review_required","started":0,"planned":plan.planned,"next":"Review --preview and pass --approve-plan DIGEST."})
            )
        } else {
            eprintln!("Review --preview and pass --approve-plan DIGEST.")
        }
        return Ok(std::ops::ControlFlow::Break(6));
    }
    Ok(std::ops::ControlFlow::Continue(plan))
}

/// With a dispatch, use its reviewed order and return status only. The caller
/// owns presentation. A missing dispatch retains the direct evaluator path.
pub(super) fn evaluate(
    mut args: EvalArgs,
    config: &ResolvedConfig,
    globals: &GlobalOptions,
    mut dispatch: Option<&mut super::planning::Dispatch<'_>>,
    request: Option<super::workflow::FixtureRequest>,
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
    fixture_paths.sort();
    if fixture_paths.is_empty() && args.target.is_none() {
        return super::output::failure(
            globals.json,
            "carousel",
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
                    "carousel",
                    ExitCode::ConfigError,
                    format!("failed to load fixture {}: {err}", path.display()),
                );
            }
        }
    }

    if args.execution_mode == GenerationMode::MockOnly && !args.judge {
        let safe = |v: &str| matches!(v, "rules" | "golden");
        if !safe(&config.eval.default_evaluator)
            || !safe(&args.evaluator)
            || fixtures.iter().any(|f| {
                f.defaults
                    .as_ref()
                    .and_then(|x| x.evaluator.as_deref())
                    .is_some_and(|v| !safe(v))
                    || f.cases.iter().any(|c| {
                        c.input.env_overrides.is_some()
                            || c.evaluator_config
                                .as_ref()
                                .is_some_and(|e| !safe(&e.evaluator) || e.process_cmd.is_some())
                    })
            })
        {
            return super::workflow::invalid(
                globals.json,
                "Offline scoring requires local rules or golden files.",
            );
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
    if args.execution_mode == GenerationMode::MockOnly && args.runs > 1 {
        let mocks = crate::fixtures::MockEngine::load_dir(
            &config.runner.resolve_mock_dir(args.mock_dir.as_deref()),
        )
        .unwrap_or_default();
        if args.runs > 4096
            || fixtures.iter().flat_map(|f| &f.cases).any(|c| {
                (1..=args.runs).any(|n| {
                    mocks
                        .indexed(&serde_json::json!({"case_id":c.id.0,"repetition":n}))
                        .is_none()
                })
            })
        {
            return super::workflow::invalid(
                globals.json,
                "Supply one distinct mock per test and repetition or use --repeat 1.",
            );
        }
    }
    if args.target.is_some() || dispatch.is_some() {
        let cases: Vec<_> = fixtures.iter().flat_map(|f| &f.cases).collect();
        if cases.is_empty() || args.runs == 0 {
            return super::framework::finish(
                Err(
                    "No accepted cases or rotations. Run agc review and use --repeat 1 or more"
                        .into(),
                ),
                globals.json,
            );
        }
        if !rules_only(&args, config, &fixtures) {
            return super::framework::finish(Err("Named targets require rules without environment overrides or executable evaluators".into()),globals.json);
        }
    }
    let judge_selected = is_judge_selected(&args, &fixtures);
    if judge_selected && !args.judge {
        return super::output::failure(
            globals.json,
            "carousel",
            ExitCode::ConfigError,
            "judge evaluator selected; rerun with --judge".into(),
        );
    }
    // When --judge is set with the default "rules" evaluator, auto-select the judge
    // evaluator so `agc run --judge` does what the user expects without also requiring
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
    if args.judge {
        if let Err(e) = fixture_endpoint(
            &judge_model,
            &mut args.judge_endpoint,
            config.judge.endpoint.as_deref(),
            "judge",
        ) {
            return super::workflow::invalid(globals.json, &e);
        }
    }
    let judge_provider = judge_provider_from_model(&judge_model);
    if judge_selected
        && !matches!(judge_provider, JudgeProvider::Custom)
        && resolve_judge_key(judge_provider).is_none()
    {
        return super::output::failure(
            globals.json,
            "carousel",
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
                "carousel",
                ExitCode::ConfigError,
                err.to_string(),
            );
        }
    };
    let generator_model = args
        .model
        .clone()
        .unwrap_or_else(|| config.generator.model.clone());
    if request.is_some()
        && args.execution_mode != GenerationMode::MockOnly
        && agent_adapter.is_none()
    {
        if let Err(e) = fixture_endpoint(
            &generator_model,
            &mut args.generator_endpoint,
            config.generator.endpoint.as_deref(),
            "generator",
        ) {
            return super::workflow::invalid(globals.json, &e);
        }
    }
    let generator_provider = GeneratorProvider::from_model(&generator_model);
    if args.disable_max_tokens
        && (matches!(generator_provider, GeneratorProvider::Anthropic)
            || (judge_selected && matches!(judge_provider, JudgeProvider::Anthropic)))
    {
        return super::output::failure(
            globals.json,
            "carousel",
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
            "carousel",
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
    let mocks = config.runner.resolve_mock_dir(args.mock_dir.as_deref());
    let inputs = request
        .as_ref()
        .and_then(|_| input_digest(&fixture_paths, &mocks).ok());
    let current = || inputs.is_some_and(|d| input_digest(&fixture_paths, &mocks).ok() == Some(d));
    let fixture_plan = if let Some(req) = &request {
        match review_fixtures(&args, config, &fixtures, &fixture_paths, req, globals.json) {
            Ok(std::ops::ControlFlow::Break(code)) => return code,
            Ok(std::ops::ControlFlow::Continue(plan)) => Some(plan),
            Err(e) => return super::workflow::invalid(globals.json, &e),
        }
    } else {
        None
    };

    if globals.verbose > 0 {
        eprintln!(
            "debug: eval setup mode={:?} judge_enabled={} fixtures={}",
            generation_mode,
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
            "{} {} cases detected in live mode; use --batch for ~50% cost savings",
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
        offline: generation_mode == GenerationMode::MockOnly && !judge_enabled,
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
        fail_fast: args.fail_fast,
        mock_strict: std::env::var("agentcarousel_MOCK_STRICT").ok().as_deref() == Some("1"),
        command: "carousel".to_string(),
        agentcarousel_version: env!("CARGO_PKG_VERSION").to_string(),
        config_hash: config_hash(config),
        run_id: args.run_id.clone(),
        batch_collect_id: None,
        agent: agent_adapter.clone(),
    };

    let mut eval_config = EvalConfig {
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
        let submitted_paths: Vec<String> = fixture_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let judge_model_for_batch = if judge_enabled {
            Some(eval_config.judge_model.clone().unwrap_or_default())
        } else {
            None
        };
        let mut ids = Vec::new();
        for _ in 0..args.runs {
            if !current() {
                return super::workflow::invalid(
                    globals.json,
                    &format!("Inputs changed. Review the plan again. Already submitted {ids:?}"),
                );
            }
            let submit = submit_batch_only(
                &cases_for_batch,
                &eval_config.runner,
                submitted_paths.clone(),
                judge_model_for_batch.clone(),
            );
            match runtime.block_on(submit) {
                Ok(id) => {
                    if !globals.json {
                        eprintln!("Batch submitted  {id}\n  agc batch status {id}\n  agc batch fetch {id}");
                    }
                    ids.push(id)
                }
                Err(e) => {
                    let message=format!("Batch submission failed after {} accepted jobs ({ids:?}). Check their status before retrying. {e}",ids.len());
                    return super::output::failure(
                        globals.json,
                        "carousel",
                        ExitCode::RuntimeError,
                        message,
                    );
                }
            }
        }
        if globals.json {
            JsonOutput::ok("carousel",serde_json::json!({"batch_ids":ids,"cases":cases_for_batch.len(),"repeat":args.runs})).print();
        }
        return 0;
    }

    if dispatch.is_none()
        && agent_adapter.is_none()
        && ((generation_mode != GenerationMode::MockOnly
            && !matches!(generator_provider, GeneratorProvider::Custom))
            || (judge_enabled && !matches!(judge_provider, JudgeProvider::Custom)))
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
    subject.conditions = dispatch
        .as_ref()
        .map(|d| d.plan)
        .or(fixture_plan.as_ref())
        .map(|p| super::subject::conditions(p, &fixtures, &eval_config));
    if args.prompt.is_some() {
        subject.system_prompt = prompt_digest;
    }
    // Repeated runs and fail-fast use the same ordered grid as project runs.
    // A single parallel pass keeps the configured worker limit.
    let mut tracker = fixture_plan
        .as_ref()
        .filter(|_| show_progress && std::env::var_os("CI").is_none())
        .map(|p| {
            eprintln!(
                "{}",
                super::view::Layout::stderr()
                    .heading(&format!("Running {} test executions", p.planned))
            );
            super::workflow::Progress::new(&p.tests, p.repeat)
        });
    let mut progress = |id: &str, n: usize, status: CaseStatus| {
        if let Some(p) = &mut tracker {
            p.record(id, n, status)
        }
    };
    let mut ordered = fixture_plan
        .as_ref()
        .filter(|p| p.fail_fast || p.repeat > 1 || concurrency == 1)
        .map(|p| super::planning::Dispatch {
            plan: p,
            current: &current,
            progress: &mut progress,
            started: 0,
            stopped: None,
        });
    if request.is_some() && !current() {
        return super::workflow::invalid(globals.json, "Inputs changed. Review the plan again.");
    }
    let prompt = args
        .prompt
        .filter(|_| prompt_enabled)
        .map(|p| p.text.into());
    let id = eval_config
        .runner
        .run_id
        .get_or_insert_with(|| crate::core::new_run_id().0);
    // A recovered project can still have its archive after losing SQLite.
    let admission = match super::workflow::has_archive(id) {
        Ok(true) => Err(crate::reporters::HistoryError::UsedId),
        Ok(false) => Reservation::start(id, eval_config.runner.offline),
        Err(message) => Err(crate::reporters::HistoryError::Pin(message)),
    };
    let reservation = match admission {
        Ok(r) => r,
        Err(e) => {
            if !globals.json && matches!(e, crate::reporters::HistoryError::UsedId) {
                use super::view::{Layout, Mark};
                let layout = Layout::stderr();
                eprintln!(
                    "{}  {}",
                    layout.heading("History"),
                    layout.status(
                        Mark::Warn,
                        "Run ID already used or unavailable. No work started. Choose a new run ID."
                    )
                );
                return ExitCode::RuntimeError.as_i32();
            }
            return super::output::failure(
                globals.json,
                "carousel",
                ExitCode::RuntimeError,
                e.to_string(),
            );
        }
    };
    let mut run = reservation.dispatch(|| {
        if let Some(d) = dispatch.as_deref_mut() {
            runtime.block_on(run_eval_with_prompt(
                fixtures,
                eval_config,
                prompt,
                Some(d),
                None,
            ))
        } else {
            runtime.block_on(run_eval_with_prompt(
                fixtures,
                eval_config,
                prompt,
                ordered.as_mut(),
                fixture_plan.as_ref(),
            ))
        }
    });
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
    let selection = dispatch.as_ref().map(|d| (d.plan, d.stopped)).or_else(|| {
        fixture_plan
            .as_ref()
            .map(|p| (p, ordered.as_ref().and_then(|d| d.stopped)))
    });
    if let Some((selection, stop)) = selection {
        run.summary.reliability = match super::results::fixtures(&run, selection, stop) {
            Ok(report) => Some(report),
            Err(e) => {
                return super::output::failure(globals.json, "carousel", ExitCode::RuntimeError, e)
            }
        };
    }
    if let Err(err) = reservation.finish(&run) {
        return super::output::failure(
            globals.json,
            "carousel",
            ExitCode::RuntimeError,
            err.to_string(),
        );
    }
    if let Some(req) = request {
        if let Err(e) =
            super::workflow::reports(&run, req.html.as_deref(), req.evidence.as_deref(), None)
        {
            return super::output::failure(globals.json, "carousel", ExitCode::RuntimeError, e);
        }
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
        JsonOutput::ok("carousel", value).print();
    } else {
        match format_str {
            "json" => print_json(&run),
            _ => {
                if let Some(report) = &run.summary.reliability {
                    let ui = super::view::Layout::stdout();
                    println!(
                        "{}\n{}\n{}",
                        super::browse::summary(&run, ui),
                        super::results::display(report, ui),
                        super::browse::command_line(
                            ui,
                            &super::browse::configured_next(
                                &run.id.0,
                                Some(report),
                                None,
                                args.config.as_deref()
                            )
                        )
                    );
                }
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
    let failed = ordered.as_ref().is_some_and(|d| d.stopped.is_some())
        || match args.fail_on_severity {
            None => has_eval_failures(&run, threshold),
            Some(gate) => {
                let tally =
                    super::severity::tally(&run.cases, |case| case_fails_eval(case, threshold));
                super::severity::print_gate_summary(&tally);
                tally.fails_gate(gate)
            }
        };
    if let Some(report) = &run.summary.reliability {
        let exit = report
            .counts
            .exit(args.fail_on_severity.is_some() && !failed);
        if exit != 0 {
            return exit;
        }
    }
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
            "--agent-url"
                | "--agent-token-env"
                | "--agent-cmd"
                | "--generator-endpoint"
                | "--judge-endpoint"
                | "--endpoint"
                | "--approve-plan"
        ) {
            if matches!(
                option,
                "--agent-url"
                    | "--agent-token-env"
                    | "--agent-cmd"
                    | "--generator-endpoint"
                    | "--judge-endpoint"
            ) {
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
        let args = ["build/debug/agc", "carousel", "cases.yaml"].map(String::from);
        assert_eq!(
            super::recorded_command_line(args),
            "agc carousel cases.yaml"
        );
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
