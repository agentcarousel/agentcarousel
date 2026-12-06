//! A small, stable API for programs that embed agc.
//!
//! The crate's other modules are public so the CLI and the library can share code. Their
//! layout and item names change between releases. `embed` is the subset that other programs
//! can build on: the fixture and run model, running an eval, the mock engine, configuration,
//! pricing, secret scrubbing and single-case generation.
//!
//! Changes to anything re-exported here are listed in the CHANGELOG. `tests/embed_api.rs`
//! uses every item, so a change that breaks this API fails the test suite. See
//! `docs/embedding.md` for an example.

// Fixture and run model.
pub use crate::core::{
    AgentDescriptor, Case, CaseResult, CaseStatus, ExecutionTrace, FixtureFile, Run, TraceSource,
    TraceStep,
};

// Loading fixtures and running them.
pub use crate::fixtures::{load_fixture, FixtureLoadError, MockEngine, MockError, MockStub};
pub use crate::runner::{
    run_eval, AgentAdapterConfig, EvalConfig, GenerationMode, HttpAgentConfig, RunnerConfig,
};

// Generating one case's output with the configured generator model.
pub use crate::runner::generator::{generate_case_output, GenerationResult, GeneratorError};

// Configuration (`agentcarousel.toml`) and global CLI options.
pub use crate::cli::config::{
    load_config, ConfigError, EvalSettings, GeneratorSettings, JudgeSettings, OutputSettings,
    ReportSettings, ResolvedConfig, RunnerSettings, ValidateSettings,
};
pub use crate::cli::GlobalOptions;

// Building your own agc with extra commands.
pub use crate::cli::{
    run, run_with, run_with_args, AgentArgs, CliExtension, CliOptions, ConfigArg, ExtensionContext,
};

// Pricing and secret scrubbing.
pub use crate::core::{lookup_pricing, prefetch_pricing, ModelPricing};
pub use crate::runner::{scrub_case_results, SecretScrubber};
