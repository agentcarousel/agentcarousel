# Embedding agc

`agentcarousel::embed` is the part of the library that other Rust programs can build on. Use it to load suites, run them, and read the results from your own tool.

The crate's other modules are public so the `agc` binary and the library can share code. Their layout changes between releases. `embed` changes only when the [CHANGELOG](../CHANGELOG.md) says so, and `tests/embed_api.rs` fails if any of its items change shape.

## What's in it

| Area | Items |
|---|---|
| Fixtures and runs | `FixtureFile`, `Case`, `AgentDescriptor`, `Run`, `CaseResult`, `CaseStatus`, `ExecutionTrace`, `TraceStep`, `TraceSource` |
| Running | `load_fixture`, `run_eval`, `EvalConfig`, `RunnerConfig`, `GenerationMode`, `AgentAdapterConfig`, `HttpAgentConfig` |
| Mocks | `MockEngine`, `MockStub`, `MockError` |
| One-case generation | `generate_case_output`, `GenerationResult`, `GeneratorError` |
| Configuration | `load_config`, `ResolvedConfig` and its settings structs, `ConfigError`, `GlobalOptions` |
| Your own `agc` with extra commands | `run_with`, `run_with_args`, `run`, `CliOptions`, `CliExtension`, `ExtensionContext`, `ConfigArg`, `AgentArgs` |
| Pricing and scrubbing | `prefetch_pricing`, `lookup_pricing`, `ModelPricing`, `scrub_case_results`, `SecretScrubber` |

## Example

Run a suite against its mocks and print each case's status:

```rust
use agentcarousel::embed::{load_fixture, run_eval, EvalConfig, GenerationMode, RunnerConfig};
use std::path::{Path, PathBuf};

fn main() {
    let fixture = load_fixture(Path::new("fixtures/my-agent/cases.yaml")).unwrap();
    let config = EvalConfig {
        runner: RunnerConfig {
            concurrency: 4,
            timeout_secs: 30,
            offline: true,
            mock_dir: PathBuf::from("mocks"),
            generation_mode: GenerationMode::MockOnly,
            generator_model: None,
            generator_max_tokens: None,
            generator_endpoint: None,
            fail_fast: false,
            mock_strict: false,
            command: "my-tool".into(),
            agentcarousel_version: "my-tool 1.0".into(),
            config_hash: String::new(),
            run_id: None,
            batch_collect_id: None,
            agent: None,
        },
        runs: 1,
        seed: 1,
        evaluator: "rules".into(),
        judge: false,
        judge_model: None,
        judge_max_tokens: None,
        judge_endpoint: None,
        effectiveness_threshold: 0.7,
        progress: false,
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let run = runtime.block_on(run_eval(vec![fixture], config));
    for case in &run.cases {
        println!("{} {:?}", case.case_id.0, case.status);
    }
}
```

`run_eval` returns the run and does not write it to the history database. Save it yourself if you want `agc report` or `agc compare` to see it.

`tests/embed_api.rs` runs the same steps and is kept in sync with this API.

## Adding commands

A program can build its own `agc` binary with extra top-level commands. Only the stock entry point registers the upstream self-updater. An embedding program can register its own `update` extension. Command names and aliases must be unique.

```rust
use agentcarousel::embed::{run_with, AgentArgs, CliExtension, CliOptions, ConfigArg, ExtensionContext};
use clap::{ArgMatches, Args, FromArgMatches};

struct Hello;

impl CliExtension for Hello {
    fn command(&self) -> clap::Command {
        let cmd = ConfigArg::augment_args(clap::Command::new("hello"));
        AgentArgs::augment_args(cmd).about("Say hello to the agent under test")
    }
    fn help_group(&self) -> &'static str {
        "Extras"
    }
    fn run(&self, matches: &ArgMatches, context: &ExtensionContext<'_>) -> i32 {
        let agent = AgentArgs::from_arg_matches(matches).unwrap();
        if !context.globals.quiet {
            println!("agent: {:?}, timeout: {}s", agent.agent_cmd, context.config.runner.timeout_secs);
        }
        0
    }
}

fn main() {
    let options = CliOptions::new().extension(Hello).version_suffix("hello 1.0");
    std::process::exit(run_with(options));
}
```

- `help_group` names the `agc --help` group to list the command under. A built-in group name ("Write a suite", "Run it", "Results", "Evidence", "Maintenance") joins that group; any other name adds a group after them.
- agc loads the config before calling `run`. When the command has an argument with id `config` (flatten or add `ConfigArg`), the file it names is loaded instead of `agentcarousel.toml`.
- `AgentArgs` gives a command the same `--agent-cmd`, `--agent-url`, `--agent-token-env` and `--allow-loopback-agent-http` flags as `agc eval`, and `AgentArgs::adapter_config` checks and builds the adapter.
- Set the command's `about` after adding `ConfigArg` or `AgentArgs`, as above.
- These types use `clap` 4. Depend on the same major version.
