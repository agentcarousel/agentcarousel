//! Contract test for `agentcarousel::embed`, the API that other programs build on.
//!
//! Every item `embed` re-exports is named here, and the main paths are exercised: load a
//! fixture, run it in mock mode through `run_eval`, and read the results. If a change renames,
//! removes or changes the signature of an embed item, this file stops compiling. Update
//! `docs/embedding.md` and the CHANGELOG with any intentional change.
use agentcarousel::embed::{
    generate_case_output, load_config, load_fixture, lookup_pricing, prefetch_pricing, run,
    run_eval, run_with, run_with_args, scrub_case_results, AgentAdapterConfig, AgentArgs,
    AgentDescriptor, Case, CaseResult, CaseStatus, CliExtension, CliOptions, ConfigArg,
    ConfigError, EvalConfig, EvalSettings, ExecutionTrace, ExtensionContext, FixtureFile,
    FixtureLoadError, GenerationMode, GenerationResult, GeneratorError, GeneratorSettings,
    GlobalOptions, HttpAgentConfig, JudgeSettings, MockEngine, MockError, MockStub, ModelPricing,
    OutputSettings, ReportSettings, ResolvedConfig, Run, RunnerConfig, RunnerSettings,
    SecretScrubber, TraceSource, TraceStep, ValidateSettings,
};
use std::fs;
use std::path::{Path, PathBuf};

const FIXTURE: &str = r#"schema_version: 1
skill_or_agent: embed-demo
cases:
  - id: embed-demo/greets
    input:
      messages:
        - role: user
          content: Say hello.
    expected:
      output:
        - kind: equals
          value: "Hello, world!"
"#;

const MOCKS: &str = r#"[
  {"tool": "agent_response", "args_match": {"case_id": "embed-demo/greets"}, "response": "Hello, world!"}
]"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "agc-embed-api-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("mocks")).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn runner_config(mock_dir: PathBuf, mode: GenerationMode) -> RunnerConfig {
    RunnerConfig {
        concurrency: 1,
        timeout_secs: 30,
        offline: true,
        mock_dir,
        generation_mode: mode,
        generator_model: None,
        generator_max_tokens: None,
        generator_endpoint: None,
        fail_fast: false,
        mock_strict: false,
        command: "embed-api-test".to_string(),
        agentcarousel_version: env!("CARGO_PKG_VERSION").to_string(),
        config_hash: String::new(),
        run_id: None,
        batch_collect_id: None,
        agent: None::<AgentAdapterConfig>,
    }
}

#[test]
fn mock_eval_through_embed() {
    let dir = TempDir::new();
    let fixture_path = dir.path().join("cases.yaml");
    fs::write(&fixture_path, FIXTURE).unwrap();
    fs::write(dir.path().join("mocks/embed-demo.json"), MOCKS).unwrap();

    let fixture: FixtureFile = load_fixture(&fixture_path).unwrap();
    let cases: &[Case] = &fixture.cases;
    assert_eq!(cases.len(), 1);
    let _: Option<&AgentDescriptor> = fixture.agent.as_ref();

    let engine: MockEngine = MockEngine::load_dir(&dir.path().join("mocks")).unwrap();
    assert!(engine
        .match_response(
            "agent_response",
            &serde_json::json!({"case_id": "embed-demo/greets"})
        )
        .is_some());

    let config = EvalConfig {
        runner: runner_config(dir.path().join("mocks"), GenerationMode::MockOnly),
        runs: 1,
        seed: 7,
        evaluator: "rules".to_string(),
        judge: false,
        judge_model: None,
        judge_max_tokens: None,
        judge_endpoint: None,
        effectiveness_threshold: 0.7,
        progress: false,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut run: Run = runtime.block_on(run_eval(vec![fixture], config));
    let results: &mut [CaseResult] = &mut run.cases;
    scrub_case_results(results);
    let case = &results[0];
    assert_eq!(case.case_id.0, "embed-demo/greets");
    assert_eq!(case.status, CaseStatus::Passed, "{case:?}");
    let trace: &ExecutionTrace = &case.trace;
    let _: Vec<(&TraceStep, Option<&TraceSource>)> = trace
        .steps
        .iter()
        .map(|step| (step, step.source.as_ref()))
        .collect();
}

#[test]
fn generation_mode_names() {
    let names: Vec<&str> = [
        GenerationMode::MockOnly,
        GenerationMode::Live,
        GenerationMode::Batch,
    ]
    .iter()
    .map(|mode| mode.as_str())
    .collect();
    assert_eq!(names, ["mock", "live", "batch"]);
}

#[test]
fn signatures_are_stable() {
    // Names and shapes that embedders rely on. These are compile-time checks.
    let _: fn(&Path) -> Result<FixtureFile, FixtureLoadError> = load_fixture;
    let _: fn(Option<&Path>) -> Result<ResolvedConfig, ConfigError> = load_config;
    let _: fn(&str) -> Option<&'static ModelPricing> = lookup_pricing;
    let _: fn() = prefetch_pricing;
    let _: fn(&mut [CaseResult]) = scrub_case_results;
    let _: fn(&Path) -> Result<MockEngine, MockError> = MockEngine::load_dir;
    async fn _generate(
        case: &Case,
        config: &RunnerConfig,
    ) -> Result<GenerationResult, GeneratorError> {
        generate_case_output(case, config).await
    }
    let _: Option<(
        RunnerSettings,
        ValidateSettings,
        EvalSettings,
        GeneratorSettings,
        JudgeSettings,
        ReportSettings,
        OutputSettings,
    )> = None;
    let _: Option<(MockStub, HttpAgentConfig, SecretScrubber)> = None;
    let _: fn() -> i32 = run;
    let _: fn(CliOptions) -> i32 = run_with;
    let _: fn(CliOptions, Vec<String>) -> i32 = run_with_args::<Vec<String>, String>;
    let _: Option<(AgentArgs, ConfigArg)> = None;
    let _: Option<&dyn CliExtension> = None;
    let _: Option<&ExtensionContext<'_>> = None;
    let _ = CliOptions::new().version_suffix("x").extensions.len();
    let _ = GlobalOptions {
        quiet: true,
        verbose: 0,
        json: false,
    };
}
