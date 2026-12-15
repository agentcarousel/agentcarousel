# Embedding agc

You can use AgentCarousel from the command line, or call it from another Rust program. The `agentcarousel::embed` library lets your program load test cases, run them, and read the results. This guide shows what is available and how to use it.

The crate's other modules are public so the `agc` binary and the library can share code. Their layout changes between releases. `embed` changes only when the [CHANGELOG](../CHANGELOG.md) says so, and `tests/embed_api.rs` fails if any of its items change shape.

## What's in it

| Area | Items |
|---|---|
| Fixtures and runs | `FixtureFile`, `Case`, `AgentDescriptor`, `Run`, `CaseResult`, `CaseStatus`, `ExecutionTrace`, `TraceStep`, `TraceSource` |
| Running | `load_fixture`, `run_eval`, `EvalConfig`, `RunnerConfig`, `GenerationMode`, `AgentAdapterConfig`, `HttpAgentConfig` |
| Mocks | `MockEngine`, `MockStub`, `MockReply`, `MockError` |
| One-case generation | `generate_case_output`, `GenerationResult`, `GeneratorError` |
| Configuration | `load_config`, `ResolvedConfig` and its settings structs, `ConfigError`, `GlobalOptions` |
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
