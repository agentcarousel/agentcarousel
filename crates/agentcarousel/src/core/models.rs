use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use thiserror::Error;
use ulid::Ulid;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid fixture: {0}")]
    InvalidFixture(String),
}

pub fn new_run_id() -> RunId {
    // Skip the 10-char timestamp prefix; take 10 chars from the random portion of the ULID.
    RunId(Ulid::new().to_string()[10..20].to_string())
}

/// Opaque identifier for a single **run** (persisted history, exports, registry).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunId(pub String);

/// Identifier for one **case** inside a fixture file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CaseId(pub String);

/// One fixture file: metadata, optional defaults, and a list of [`Case`] definitions.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct FixtureFile {
    pub schema_version: u32,
    pub skill_or_agent: String,
    pub defaults: Option<CaseDefaults>,
    pub cases: Vec<Case>,
    pub bundle_id: Option<String>,
    pub bundle_version: Option<String>,
    pub certification_track: Option<CertificationTrack>,
    pub risk_tier: Option<RiskTier>,
    pub data_handling: Option<DataHandling>,
    /// Declared logical identity of the agent under test (assurance spec §1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentDescriptor>,
    /// Cases removed by `--filter` / `--filter-tags`. Not part of the file format; runners
    /// record them as not tested (`CaseStatus::Skipped`) so a run never hides suite cases.
    #[serde(skip)]
    pub excluded_cases: Vec<Case>,
}

/// Logical agent identity, mirroring the assurance spec `agent.schema.json`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AgentDescriptor {
    /// Absolute URI naming the logical agent (e.g. a `tag:` URI).
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framework: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_class: Option<String>,
    /// Tools the agent is permitted to call, with granted scopes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<AgentTool>,
    /// Identifiers for this agent in other systems (inventories, GRC platforms).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_ids: Vec<AgentExternalId>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AgentTool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AgentExternalId {
    pub system: String,
    pub id: String,
}

/// A file identified by path and content digest (`sha256:<hex>` of its raw bytes).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FileDigest {
    pub path: String,
    pub sha256: String,
}

/// Judge settings that affect scores.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct JudgeSettings {
    pub model: String,
    pub temperature: f32,
}

/// What exactly a run evaluated: the configuration identity of assurance spec §1.3.
/// Recorded at run time so evidence can be bound to content digests.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct RunSubject {
    /// Frozen plan settings for comparison. Absent means unknown, never equal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Conditions>,
    /// Declared agent identity, when every fixture in the run declares the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentDescriptor>,
    /// `mock`, `live`, or `batch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_mode: Option<String>,
    /// Every fixture file in the suite, including cases later filtered out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixture_files: Vec<FileDigest>,
    /// Number of cases the suite defines (executed or not).
    #[serde(default)]
    pub suite_case_count: u32,
    /// `prompt.md` used for cases without an inline system message, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<FileDigest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub golden_files: Vec<FileDigest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<JudgeSettings>,
    /// The agent targeted through the agent adapter, when the run used one. Its absence
    /// means outputs came from a model provider or from mocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_adapter: Option<AgentAdapterIdentity>,
}

/// Agent adapter identity, bound to the launch files or the selected HTTP destination.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AgentAdapterIdentity {
    /// Wire protocol, e.g. `agc-agent/1`.
    pub protocol: String,
    /// Program and arguments, secrets scrubbed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    /// Digests of command-line arguments that name regular files (e.g. `agent.py`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileDigest>,
    /// Digest of the canonical HTTP destination, when using HTTP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_sha256: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CaseDefaults {
    pub timeout_secs: Option<u64>,
    pub tags: Option<Vec<String>>,
    pub evaluator: Option<String>,
}

/// Executable example: input messages, expected tool/output assertions, tags, and timeouts.
impl Case {
    /// True when any rubric item is marked critical, the case's severity is `P0`, or the case
    /// forbids any tool.
    ///
    /// `severity: P0` is the suite author designating the case critical, so P0
    /// failures count as critical failures in evidence. A call to a forbidden tool is a
    /// critical failure too. (`promote` gates on critical rubric items only.)
    pub fn is_critical(&self) -> bool {
        self.severity == Some(Severity::P0)
            || self
                .expected
                .forbidden_tools
                .as_ref()
                .is_some_and(|tools| !tools.is_empty())
            || self
                .expected
                .rubric
                .as_ref()
                .is_some_and(|items| items.iter().any(|item| item.critical == Some(true)))
    }
}

/// AgentCarousel severity scale for a case's failure: `P0` critical, `P1` major,
/// `P2` significant, `P3` minor. Set by the suite author; it describes how bad a
/// failure of this case would be, not whether it failed.
///
/// Ordering runs from most to least severe (`P0 < P1 < P2 < P3`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    P0,
    P1,
    P2,
    P3,
}

impl Severity {
    pub const ALL: [Severity; 4] = [Severity::P0, Severity::P1, Severity::P2, Severity::P3];

    /// True when `self` is as severe as `threshold` or more (e.g. P0 and P1 meet P1).
    pub fn meets(self, threshold: Severity) -> bool {
        self <= threshold
    }
}

impl std::str::FromStr for Severity {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "P0" => Ok(Severity::P0),
            "P1" => Ok(Severity::P1),
            "P2" => Ok(Severity::P2),
            "P3" => Ok(Severity::P3),
            other => Err(format!(
                "unknown severity `{other}` (expected P0, P1, P2 or P3)"
            )),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Case {
    pub id: CaseId,
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub input: CaseInput,
    pub expected: Expected,
    pub evaluator_config: Option<EvaluatorConfig>,
    pub timeout_secs: Option<u64>,
    pub seed: Option<u64>,
    /// How severe a failure of this case is (see [`Severity`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CaseInput {
    pub messages: Vec<Message>,
    pub context: Option<Value>,
    pub env_overrides: Option<HashMap<String, String>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    // "model" is Gemini's name for the assistant turn — accept it as an alias.
    #[serde(alias = "model")]
    Assistant,
    System,
    Tool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Expected {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<crate::evaluators::diagnostics::Decision>,
    #[serde(default)]
    pub tool_sequence: Option<Vec<ToolCallExpectation>>,
    /// Tool names the agent must never call. Checked against tool calls the agent was observed
    /// making; a call to any of them fails the case as a critical failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbidden_tools: Option<Vec<String>>,
    pub output: Option<Vec<OutputAssertion>>,
    pub rubric: Option<Vec<RubricItem>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ToolCallExpectation {
    // Accept "name" and "tool_name" as aliases — LLMs frequently emit those variants.
    #[serde(alias = "name", alias = "tool_name")]
    pub tool: String,
    pub args_match: Option<Value>,
    #[serde(default = "default_tool_order")]
    pub order: ToolOrder,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ToolOrder {
    Strict,
    Subsequence,
    Unordered,
}

fn default_tool_order() -> ToolOrder {
    ToolOrder::Subsequence
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OutputAssertion {
    pub kind: AssertionKind,
    pub value: String,
    pub field: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AssertionKind {
    Contains,
    NotContains,
    Equals,
    Regex,
    JsonPath,
    GoldenDiff,
    /// Whole reply and observed adapter exchange. Only allowed in expected.output.
    Outcome,
    /// The output must not match the regex. With a scoping prefix such as `<section>[^<]*`, it
    /// rules a pattern out of one part of the output, which `not_contains` cannot do.
    NotRegex,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RubricItem {
    pub id: String,
    pub description: String,
    pub weight: f32,
    pub auto_check: Option<OutputAssertion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critical: Option<bool>,
    /// Removed in 0.14.0. Kept only so that a leftover `fuzzy:` key is rejected at load time
    /// instead of being ignored, which would silently turn a partial check into a full pass.
    /// Remove the item's `auto_check` instead: an item with no check needs human review.
    #[serde(default, skip_serializing)]
    pub fuzzy: Option<serde_json::Value>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EvaluatorConfig {
    pub evaluator: String,
    pub golden_path: Option<PathBuf>,
    pub golden_threshold: Option<f32>,
    /// When true, collapse whitespace before diffing golden output.
    /// Useful for structured output (YAML, JSON, code) where indentation varies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub golden_normalize_whitespace: Option<bool>,
    pub process_cmd: Option<Vec<String>>,
    pub judge_prompt: Option<String>,
    pub effectiveness_threshold: Option<f32>,
}

/// Result of executing one or more fixtures: case outcomes, [`RunSummary`], provenance fields.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Run {
    pub id: RunId,
    pub schema_version: u32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_sha: Option<String>,
    pub agentcarousel_version: String,
    pub config_hash: String,
    pub cases: Vec<CaseResult>,
    pub summary: RunSummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixture_bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixture_bundle_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_or_agent: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub runner_offline: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub runner_mock_strict: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub runner_mock_only: bool,
    /// Second-pass run-level judge analysis: classifies whether failures are due to prompt
    /// design, model capability, or fixture miscalibration, and emits actionable fixes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_audit: Option<PromptAudit>,
    /// Configuration identity and content digests (assurance spec §1.3). `None` on runs
    /// recorded before subjects were captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<RunSubject>,
}

/// Root-cause classification produced by the prompt-audit judge pass.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PromptAuditFailureMode {
    /// Prompt is underspecified; fixing the prompt is likely to fix the failures.
    Prompt,
    /// Model cannot follow these instructions at this capability level regardless of prompt wording.
    Model,
    /// Rubric thresholds or expectations are miscalibrated; the model output is actually reasonable.
    Fixture,
    /// Multiple factors are contributing.
    Mixed,
}

/// One systematic failure pattern found across the run.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AuditFinding {
    /// Human-readable description of the systematic failure pattern (e.g. "All seven cases lack `[T####]` citations").
    pub pattern: String,
    /// Number of cases exhibiting this pattern.
    pub affected_case_count: u32,
    /// What in the prompt (or model / fixture) caused this pattern.
    pub root_cause: String,
}

/// Result of the run-level prompt-audit judge pass.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PromptAudit {
    pub failure_mode: PromptAuditFailureMode,
    /// Judge's confidence in the failure_mode classification (0.0–1.0).
    pub confidence: f32,
    pub findings: Vec<AuditFinding>,
    /// Concrete, actionable fixes the prompt author should apply.
    pub suggested_fixes: Vec<String>,
    /// Fully worked prompt text for each fix — parallel to suggested_fixes.
    /// Each element is the actual markdown content to paste into prompt.md.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_implementations: Vec<String>,
    /// Where in prompt.md to apply each implementation — parallel to suggested_implementations.
    /// Each element is a unique substring of prompt.md (e.g. a section header like "## Instructions")
    /// used to locate the insertion point. Empty string means append to end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_locations: Vec<String>,
    pub overall_rationale: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_out: Option<u64>,
}

/// Outcome for a single [`Case`]: status, optional error string, [`ExecutionTrace`], [`Metrics`],
/// and optional [`EvalScores`] after evaluation.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CaseResult {
    pub case_id: CaseId,
    pub status: CaseStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub trace: ExecutionTrace,
    pub metrics: Metrics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_scores: Option<EvalScores>,
    /// Input messages from the fixture case; stored for human review in reports and dashboard.
    #[serde(default)]
    pub input: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discrimination_score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discrimination_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Why the case was not executed; set only when `status` is `Skipped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
    /// The case carries at least one critical rubric item (assurance spec INV-2).
    #[serde(default, skip_serializing_if = "is_false")]
    pub critical: bool,
    /// Severity the suite assigns to a failure of this case, copied from the fixture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CaseStatus {
    Passed,
    Failed,
    /// Defined by the suite but not executed (see [`CaseResult::skip_reason`]). Never counted
    /// as passed; excluded from pass-rate denominators.
    Skipped,
    Flaky,
    TimedOut,
    Error,
    /// Executed, no check failed, and at least one rubric item was decided by no check or judge.
    /// A qualified human must decide before the case counts as passed. Never counted as passed;
    /// counted in pass-rate denominators.
    NeedsHumanReview,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ExecutionTrace {
    pub steps: Vec<TraceStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_output: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub redacted: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TraceStep {
    pub index: u32,
    pub kind: StepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_in: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_out: Option<u32>,
    /// Provenance of this step (assurance spec INV-3). `None` on runs recorded before
    /// provenance was tracked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TraceSource>,
}

/// Where a [`TraceStep`] came from.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TraceSource {
    /// Emitted by the model or agent under test and captured by the runner.
    Observed,
    /// Supplied by a fixture mock rather than a real tool or model.
    Mock,
    /// Synthesized by the runner from the case's own `expected.tool_sequence`; shows nothing
    /// about what the agent would actually call.
    FixtureExpectation,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    LlmCall,
    ToolCall,
    ToolResult,
    AgentDecision,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Metrics {
    #[serde(skip)]
    pub judge_attempted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_v1: Option<super::UsageV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome_plan: Option<super::OutcomePlan>,
    /// Additive history and run.json extension. Absent for older and unexecuted cases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotations_v1: Option<Rotations>,
    pub total_latency_ms: u64,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub llm_calls: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub tool_calls: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub total_steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_out: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_out: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_variance_ms2: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_stddev_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effectiveness_variance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effectiveness_stddev: Option<f32>,
    #[serde(default)]
    pub runs_attempted: u32,
    /// Older records may give the attempt total without a success count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_succeeded: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_rate: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consistency_score: Option<f32>,
    #[serde(default, skip_serializing_if = "ProviderErrorMetrics::is_empty")]
    pub provider_errors: ProviderErrorMetrics,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ProviderErrorMetrics {
    pub status_429: u32,
    pub status_500: u32,
    pub status_503: u32,
    pub status_504: u32,
}

impl ProviderErrorMetrics {
    pub fn is_empty(&self) -> bool {
        self.status_429 == 0 && self.status_500 == 0 && self.status_503 == 0 && self.status_504 == 0
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EvalScores {
    pub evaluator: String,
    pub rubric_scores: Vec<RubricScore>,
    pub effectiveness_score: f32,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_rationale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_out: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RubricScore {
    pub rubric_id: String,
    pub score: f32,
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    /// How the score was decided (assurance spec INV-4). `None` on runs recorded before
    /// evaluator provenance was tracked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ScoreSource>,
    /// Copied from the rubric item's `critical` flag.
    #[serde(default, skip_serializing_if = "is_false")]
    pub critical: bool,
    /// The LLM judge's own score for this item, recorded whenever the judge scored it, including
    /// when a failing `auto_check` overrode it. Averaged across `--repeat`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_score: Option<f32>,
    /// Outcome of the item's `auto_check`, when it has one and the judge also ran. With
    /// `judge_score` this pairs the deterministic and judged outcome of one item, so the two
    /// can be compared. Across `--repeat`, `true` only if the check passed in every run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_check_passed: Option<bool>,
}

impl RubricScore {
    /// No check or judge decided this item, so a qualified human must. It is left out of the
    /// effectiveness score, and it holds an otherwise passing case at `NeedsHumanReview`.
    pub fn needs_human_review(&self) -> bool {
        self.source == Some(ScoreSource::NeedsHumanReview)
    }
}

/// Rationale recorded on a rubric item that no check or judge decided.
pub const NEEDS_HUMAN_REVIEW_RATIONALE: &str =
    "needs human review: no automated check or judge score decided this item";

/// Method that produced a [`RubricScore`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScoreSource {
    /// A rule or pattern check (`auto_check`, output assertions, tool-sequence checks).
    Deterministic,
    /// Similarity against a golden reference output.
    Golden,
    /// An external process evaluator.
    Process,
    /// An LLM judge.
    LlmJudge,
    /// No check or judge decided this item (e.g. no auto_check and no judge score); a qualified
    /// human must. Its 0.0 is a placeholder and is left out of the effectiveness score. Runs
    /// recorded before 0.14.0 stored this as `not_evaluated`.
    #[serde(alias = "not_evaluated")]
    NeedsHumanReview,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(remote = "Self")]
pub struct RunSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_v1: Option<super::UsageV1>,
    /// Derived from a known plan and original settlements. Absent for aggregate-only history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reliability: Option<super::reliability::Report>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcomes: Option<super::OutcomeSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<IntegrationIdentity>,
    pub total: u32,
    pub passed: u32,
    pub failed: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub skipped: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub flaky: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub errored: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub timed_out: u32,
    /// Cases held because a rubric item needs human review.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub needs_human_review: u32,
    pub pass_rate: f32,
    pub mean_latency_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_effectiveness_score: Option<f32>,
    #[serde(default, skip_serializing_if = "ProviderErrorMetrics::is_empty")]
    pub provider_errors: ProviderErrorMetrics,
    pub overall_status: OverallStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_out: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_tokens_per_judged_case: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_p95_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_p99_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens_out: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gen_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_line: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OverallStatus {
    Pass,
    Fail,
    ValidationError,
    ConfigError,
    RuntimeError,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum CertificationTrack {
    None,
    Candidate,
    Stable,
    Trusted,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum RiskTier {
    Low,
    Medium,
    High,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum DataHandling {
    SyntheticOnly,
    NoPii,
    PiiReviewed,
}

/// Identifies approved execution settings independently of the application under test.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct IntegrationIdentity {
    pub framework: String,
    pub target: String,
    pub application_sha256: String,
    pub integration_sha256: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Rotations {
    pub required: Vec<String>,
    pub forbidden: Vec<String>,
    pub attempts: Vec<Attempt>,
    /// Entry i counts variant i + 1 in this case only. Older runs may lack counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_counts: Option<Vec<usize>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Attempt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<crate::evaluators::diagnostics::Diagnostics>,
    pub status: CaseStatus,
    pub observed_calls: Vec<String>,
    pub simulated_results: usize,
}

/// Lives only for the current case. Never serialize the response lookup.
#[derive(Default)]
pub(crate) struct ResponseVariants {
    replies: std::collections::HashMap<String, usize>,
    ids: Vec<Option<usize>>,
    counts: Vec<usize>,
}

impl ResponseVariants {
    pub(crate) fn observe(&mut self, output: Option<&str>) {
        let id = output.map(|text| {
            let index = *self.replies.entry(text.to_owned()).or_insert_with(|| {
                self.counts.push(0);
                self.counts.len() - 1
            });
            self.counts[index] += 1;
            index + 1
        });
        self.ids.push(id);
    }
}

impl Rotations {
    pub(crate) fn record(case: &Case, results: &[CaseResult], variants: ResponseVariants) -> Self {
        assert_eq!(results.len(), variants.ids.len());
        let attempts = results
            .iter()
            .enumerate()
            .map(|(index, result)| {
                let steps = &result.trace.steps;
                let variant = variants.ids[index];
                Attempt {
                    number: Some(index + 1),
                    diagnostics: Some(crate::evaluators::diagnostics::diagnose(
                        case, result, variant,
                    )),
                    status: result.status.clone(),
                    observed_calls: steps
                        .iter()
                        .filter(|s| {
                            s.kind == StepKind::ToolCall && s.source == Some(TraceSource::Observed)
                        })
                        .filter_map(|s| s.tool.clone())
                        .collect(),
                    simulated_results: steps
                        .iter()
                        .filter(|s| {
                            s.kind == StepKind::ToolResult && s.source == Some(TraceSource::Mock)
                        })
                        .count(),
                }
            })
            .collect();
        Self {
            required: case
                .expected
                .tool_sequence
                .iter()
                .flatten()
                .map(|call| call.tool.clone())
                .collect(),
            forbidden: case.expected.forbidden_tools.clone().unwrap_or_default(),
            attempts,
            variant_counts: Some(variants.counts),
        }
    }

    pub(crate) fn count(&self, status: CaseStatus) -> usize {
        self.attempts.iter().filter(|a| a.status == status).count()
    }

    pub(crate) fn variable(&self) -> bool {
        self.count(CaseStatus::Passed) > 0 && self.count(CaseStatus::Failed) > 0
    }
}

/// Comparison inputs for a reviewed fixture plan. Each string is a SHA-256
/// digest of the corresponding settings. No defaults on read. A missing test
/// key prevents matching. Restore the original evidence or repeat the run.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Conditions {
    pub grant: String,
    pub evaluator: String,
    pub generation: String,
    /// Selected test ID to input, rubric and seed digests, respectively.
    pub tests: std::collections::BTreeMap<String, [String; 3]>,
}
