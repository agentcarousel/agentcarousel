use crate::fixtures::load_fixture;
use crate::reporters::{persist_run, print_json, print_terminal};
use crate::runner::{run_fixtures, GenerationMode, RunnerConfig};
use clap::Parser;
use std::path::PathBuf;

use super::config::{config_hash, ResolvedConfig};
use super::exit_codes::ExitCode;
use super::fixture_utils::{
    apply_case_filter, apply_tag_filter, collect_fixture_paths, default_concurrency,
};
use super::output::JsonOutput;
use super::GlobalOptions;

/// Run fixtures with mock generation (no API keys required).
#[derive(Debug, Parser)]
#[command(
    after_help = "Exit Codes\n  0  all cases passed\n  1  one or more cases failed or need review\n  4  runtime error (IO, network)\n  5  fixture path not found"
)]
pub struct TestArgs {
    /// Project or fixture paths. Defaults to the nearest project or fixtures/.
    #[arg(value_name = "PATHS")]
    pub(super) paths: Vec<PathBuf>,
    /// Config file (defaults to ./agentcarousel.toml).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Override the run id stored in the history DB for this run.
    #[arg(long)]
    pub run_id: Option<String>,
    /// Glob matched against full case ids (`skill/case-id`).
    #[arg(short = 'f', long)]
    filter: Option<String>,
    /// Comma-separated case tags to include (e.g. `smoke,fast`).
    #[arg(
        short = 'g',
        long = "filter-tags",
        value_name = "TAG",
        value_delimiter = ','
    )]
    filter_tags: Option<Vec<String>>,
    /// Maximum number of cases to run in parallel.
    #[arg(short = 'c', long)]
    concurrency: Option<usize>,
    /// Per-case timeout in seconds.
    #[arg(short = 't', long)]
    timeout: Option<u64>,
    /// Use mock responses instead of calling an API (`true` / `false`).
    #[arg(short = 'o', long)]
    offline: Option<bool>,
    /// Disable the config-level offline default (force live mode unless overridden per-case).
    #[arg(short = 'O', long)]
    no_offline_default: bool,
    /// Directory to load or write mock responses from.
    #[arg(short = 'm', long)]
    pub(super) mock_dir: Option<PathBuf>,
    #[arg(skip)]
    pub(super) prompt: Option<super::project::Prompt>,
    /// Stop after the first failing case.
    #[arg(short = 'F', long)]
    fail_fast: bool,
    /// Base URL for a custom agent endpoint (required when generator model is 'custom').
    #[arg(long)]
    generator_endpoint: Option<String>,
    /// Exit 1 only when a failing case's severity is at or above this level
    /// (P0 most severe). Failures below it are reported but don't fail the run;
    /// failures in cases without a severity still fail it. Default: any failure fails.
    #[arg(long = "fail-on-severity", value_name = "P0|P1|P2|P3")]
    fail_on_severity: Option<crate::core::Severity>,
}

pub fn run_test(args: TestArgs, config: &ResolvedConfig, globals: &GlobalOptions) -> i32 {
    let fixture_paths = collect_fixture_paths(&args.paths);
    if fixture_paths.is_empty() {
        return super::output::failure(
            globals.json,
            "test",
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
                    "test",
                    ExitCode::ConfigError,
                    format!("failed to load fixture {}: {err}", path.display()),
                );
            }
        }
    }

    let concurrency = args
        .concurrency
        .or(config.runner.concurrency)
        .or_else(default_concurrency)
        .unwrap_or(1);
    let default_offline = config.runner.offline;
    let offline = if args.no_offline_default {
        false
    } else {
        args.offline.unwrap_or(default_offline)
    };
    let mock_dir = config.runner.resolve_mock_dir(args.mock_dir.as_deref());
    let format = config.output.format.clone();

    let runner_config = RunnerConfig {
        concurrency,
        timeout_secs: args.timeout.unwrap_or(config.runner.timeout_secs),
        offline,
        mock_dir,
        generation_mode: GenerationMode::MockOnly,
        generator_model: Some(config.generator.model.clone()),
        generator_max_tokens: config.generator.max_tokens,
        generator_endpoint: args
            .generator_endpoint
            .clone()
            .or_else(|| config.generator.endpoint.clone()),
        fail_fast: args.fail_fast,
        mock_strict: std::env::var("agentcarousel_MOCK_STRICT").ok().as_deref() == Some("1"),
        command: "test".to_string(),
        agentcarousel_version: env!("CARGO_PKG_VERSION").to_string(),
        config_hash: config_hash(config),
        run_id: args.run_id.clone(),
        batch_collect_id: None,
        agent: None,
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_time()
        .build()
        .expect("tokio runtime");
    let mut subject =
        super::subject::build_run_subject(&fixture_paths, &fixtures, "mock", None, None);
    if let Some(prompt) = args.prompt {
        subject.system_prompt = prompt.resolve(&mut fixtures, false);
    }
    let mut run = runtime.block_on(run_fixtures(fixtures, runner_config));
    run.subject = Some(subject);

    if let Err(err) = persist_run(&run) {
        return super::output::failure(
            globals.json,
            "test",
            ExitCode::RuntimeError,
            err.to_string(),
        );
    }

    let blocks_test = |case: &crate::core::CaseResult| {
        super::severity::is_failed_status(case)
            || case.status == crate::core::CaseStatus::NeedsHumanReview
    };
    let gate_tally = args
        .fail_on_severity
        .map(|gate| (gate, super::severity::tally(&run.cases, blocks_test)));
    let failed = match &gate_tally {
        None => run.cases.iter().any(blocks_test),
        Some((gate, tally)) => tally.fails_gate(*gate),
    };

    if globals.json {
        let value = serde_json::to_value(&run).unwrap_or(serde_json::Value::Null);
        JsonOutput::ok("test", value).print();
    } else {
        match format.as_str() {
            "json" => print_json(&run),
            _ => {
                if globals.quiet {
                    crate::reporters::print_terminal_summary(&run);
                } else {
                    print_terminal(&run, globals.verbose > 0);
                }
            }
        }
    }

    if let Some((_, tally)) = &gate_tally {
        super::severity::print_gate_summary(tally);
    }

    if failed {
        ExitCode::Failed.as_i32()
    } else {
        ExitCode::Ok.as_i32()
    }
}
