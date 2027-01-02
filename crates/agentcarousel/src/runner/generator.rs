use crate::core::{compute_backoff_ms, is_retryable_status, retry_policy, Case, Message, Role};
use serde_json::json;
use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use super::sandbox::CaseEnv;
use super::RunnerConfig;
use crate::providers::custom::{self, CustomError};
use crate::providers::{
    AnthropicMessage, AnthropicRequest, AnthropicResponse, AnthropicSystemBlock, GeminiContent,
    GeminiGenerationConfig, GeminiPart, GeminiRequest, GeminiResponse, OpenAiMessage,
    OpenAiRequest, OpenAiResponse,
};

static ASYNC_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static CUSTOM_ASYNC_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn shared_client() -> &'static reqwest::Client {
    ASYNC_CLIENT.get_or_init(|| {
        crate::core::tls::client_builder(crate::core::tls::Policy::RequirePq)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("reqwest async client")
    })
}

fn shared_custom_client() -> &'static reqwest::Client {
    CUSTOM_ASYNC_CLIENT.get_or_init(|| {
        crate::core::tls::client_builder(crate::core::tls::Policy::RequirePq)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest custom async client")
    })
}

/// Map a request error. A refused post-quantum handshake is `Fatal`: it repeats for every case.
fn send_error(err: reqwest::Error) -> GeneratorError {
    if crate::core::tls::is_pq_handshake_failure(&err) {
        GeneratorError::Fatal(crate::core::tls::request_error_message(err))
    } else {
        GeneratorError::Transient(err.without_url().to_string())
    }
}

/// Generator error that distinguishes permanent failures from transient ones.
///
/// `Fatal` errors (bad API key, wrong model name, missing config) will repeat for every
/// subsequent case and trigger the generator circuit-breaker so remaining cases are skipped.
/// `Transient` errors (rate limits exhausted, server errors) may not recur.
#[derive(Debug)]
pub enum GeneratorError {
    /// Permanent failure — will affect every subsequent case.
    Fatal(String),
    /// Transient failure — may not recur on the next case.
    Transient(String),
}

impl GeneratorError {
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::Fatal(_))
    }
}

impl fmt::Display for GeneratorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fatal(msg) | Self::Transient(msg) => write!(f, "{msg}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneratorProvider {
    Gemini,
    OpenAi,
    Anthropic,
    OpenRouter,
    /// Arbitrary HTTP endpoint; set `--generator-endpoint <URL>` to use.
    Custom,
}

impl GeneratorProvider {
    pub fn from_model(model: &str) -> Self {
        if model == "custom" || model.starts_with("custom/") || model.starts_with("ollama/") {
            return Self::Custom;
        }
        let normalized = model.to_ascii_lowercase();
        if normalized.starts_with("openrouter/") {
            return Self::OpenRouter;
        }
        // OpenRouter model IDs are typically provider-prefixed (e.g. anthropic/...)
        // and often include suffixes like :free.
        if normalized.contains(":free")
            || normalized.starts_with("anthropic/")
            || normalized.starts_with("google/")
            || normalized.starts_with("openai/")
        {
            return Self::OpenRouter;
        }
        if normalized.starts_with("claude") {
            return Self::Anthropic;
        }
        if normalized.starts_with("gpt")
            || normalized.starts_with("o1")
            || normalized.starts_with("o3")
            || normalized.starts_with("o4")
        {
            return Self::OpenAi;
        }
        Self::Gemini
    }

    pub fn key_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Gemini => &[
                "AGENTCAROUSEL_GENERATOR_KEY",
                "agentcarousel_GENERATOR_KEY",
                "GEMINI_API_KEY",
                "GOOGLE_API_KEY",
                "AGENTCAROUSEL_JUDGE_KEY",
                "agentcarousel_JUDGE_KEY",
            ],
            Self::OpenAi => &[
                "AGENTCAROUSEL_GENERATOR_KEY",
                "agentcarousel_GENERATOR_KEY",
                "OPENAI_API_KEY",
                "AGENTCAROUSEL_JUDGE_KEY",
                "agentcarousel_JUDGE_KEY",
            ],
            Self::Anthropic => &[
                "AGENTCAROUSEL_GENERATOR_KEY",
                "agentcarousel_GENERATOR_KEY",
                "ANTHROPIC_API_KEY",
                "AGENTCAROUSEL_JUDGE_KEY",
                "agentcarousel_JUDGE_KEY",
            ],
            Self::OpenRouter => &[
                "OPENROUTER_API_KEY",
                "AGENTCAROUSEL_GENERATOR_KEY",
                "agentcarousel_GENERATOR_KEY",
                "AGENTCAROUSEL_JUDGE_KEY",
                "agentcarousel_JUDGE_KEY",
            ],
            Self::Custom => &[],
        }
    }
}

#[derive(Debug)]
pub struct GenerationResult {
    /// The trace describes the final response. A prior failed request leaves total usage unknown.
    pub retried: bool,
    pub output: String,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
}

pub async fn generate_case_output(
    case: &Case,
    config: &RunnerConfig,
) -> Result<GenerationResult, GeneratorError> {
    let model = config
        .generator_model
        .as_ref()
        .ok_or_else(|| GeneratorError::Fatal("generator model is not configured".to_string()))?;
    let provider = GeneratorProvider::from_model(model);
    let max_tokens = config.generator_max_tokens;

    if let GeneratorProvider::Custom = provider {
        let endpoint = config.generator_endpoint.as_deref().ok_or_else(|| {
            GeneratorError::Fatal(
                "--generator-endpoint <URL> is required when generator model is 'custom' or 'ollama/<name>'"
                    .to_string(),
            )
        })?;
        return generate_custom_model(endpoint, model, case, config.timeout_secs, max_tokens).await;
    }

    let case_env = CaseEnv::with_overrides(case.input.env_overrides.as_ref());
    let key = resolve_generator_key_in(provider, &case_env)?;
    let system = resolve_system_prompt(case);
    let turns = build_message_turns(case);
    match provider {
        GeneratorProvider::Gemini => {
            generate_with_gemini(&key, model, &system, &turns, max_tokens).await
        }
        GeneratorProvider::OpenAi => {
            generate_with_openai(&key, model, &system, &turns, max_tokens).await
        }
        GeneratorProvider::Anthropic => {
            generate_with_anthropic(&key, model, &system, &turns, max_tokens).await
        }
        GeneratorProvider::OpenRouter => {
            generate_with_openrouter(&key, model, &system, &turns, max_tokens).await
        }
        GeneratorProvider::Custom => unreachable!(),
    }
}

// Preserve whitespace for exact assertions and response variation.
fn generation_text(text: &str) -> Option<String> {
    (!text.trim().is_empty()).then(|| text.to_owned())
}

#[test]
fn generation_text_preserves_spacing() {
    assert_eq!(generation_text(" TRACE \n").as_deref(), Some(" TRACE \n"));
    assert_eq!(generation_text("   "), None);
}

/// Keep authored turns intact. Supply missing instructions once and give
/// fixture context user authority, even if the last turn came from a tool.
fn ollama_messages(case: &Case) -> Vec<Message> {
    let mut messages = case.input.messages.clone();
    if !messages.iter().any(|m| m.role == Role::System) {
        messages.insert(
            0,
            Message {
                role: Role::System,
                content: resolve_system_prompt(case),
            },
        );
    }
    if let Some(context) = &case.input.context {
        let block = format!("Context:\n{context}");
        if let Some(user) = messages.iter_mut().rev().find(|m| m.role == Role::User) {
            user.content.push_str("\n\n");
            user.content.push_str(&block);
        } else {
            messages.push(Message {
                role: Role::User,
                content: block,
            });
        }
    }
    messages
}

/// Build a provider request from the qualified model ID. Only Ollama chat
/// adds derived messages. Custom endpoints keep the original fixture input.
pub(super) fn custom_request(
    endpoint: &str,
    model: &str,
    case: &Case,
    max_tokens: Option<u32>,
) -> serde_json::Value {
    let ollama = model.strip_prefix("ollama/");
    let model_name = ollama
        .or_else(|| model.strip_prefix("custom/"))
        .filter(|s| !s.is_empty());
    let messages = if ollama.is_some() && endpoint.ends_with("/api/chat") {
        json!(ollama_messages(case))
    } else {
        json!(case.input.messages)
    };
    custom::request_body(
        endpoint,
        model_name,
        ollama.is_some(),
        max_tokens,
        messages,
        || {
            let system = resolve_system_prompt(case);
            let user = build_user_prompt(case);
            if system.is_empty() {
                user
            } else {
                format!("{system}\n\n{user}")
            }
        },
    )
}

async fn generate_custom_model(
    endpoint: &str,
    model: &str,
    case: &Case,
    timeout_secs: u64,
    max_tokens: Option<u32>,
) -> Result<GenerationResult, GeneratorError> {
    let body = custom_request(endpoint, model, case, max_tokens);
    let viewer = crate::providers::live_view::Viewer::start("generator", model, &body);
    let output = custom::generate(
        shared_custom_client(),
        endpoint,
        &body,
        Duration::from_secs(timeout_secs),
    )
    .await
    .map_err(|err| match err {
        CustomError::TlsPolicy(message) => GeneratorError::Fatal(message),
        CustomError::Connection(message)
        | CustomError::Unavailable(message)
        | CustomError::InvalidOutput(message) => GeneratorError::Transient(message),
    })?;
    crate::providers::live_view::response("generator", model, &output);
    if let Some(viewer) = viewer {
        viewer.complete(&output);
    }
    Ok(GenerationResult {
        retried: false,
        output,
        tokens_in: None,
        tokens_out: None,
    })
}

pub(super) fn resolve_generator_key(provider: GeneratorProvider) -> Result<String, GeneratorError> {
    resolve_generator_key_in(provider, &CaseEnv::process())
}

/// Find the generator key in a case's environment (its overrides, then the process).
fn resolve_generator_key_in(
    provider: GeneratorProvider,
    env: &CaseEnv,
) -> Result<String, GeneratorError> {
    let key = provider
        .key_candidates()
        .iter()
        .find_map(|k| env.var(k))
        .ok_or_else(|| {
            GeneratorError::Fatal(format!(
                "missing generator API key; set one of {}",
                provider.key_candidates().join(", ")
            ))
        })?;
    reqwest::header::HeaderValue::from_str(&key).map_err(|_| {
        GeneratorError::Fatal("generator API key contains invalid header characters".to_string())
    })?;
    Ok(key)
}

/// Resolve the system prompt for a case.
///
/// Priority:
///   1. An explicit `role: system` message in the fixture's input.messages.
///   2. `fixtures/<skill>/prompt.md` where skill is the prefix of the case ID before `/`.
///   3. A minimal generic fallback so generation still works for fixture-less cases.
pub(super) fn resolve_system_prompt(case: &Case) -> String {
    if let Some(msg) = case.input.messages.iter().find(|m| m.role == Role::System) {
        return msg.content.clone();
    }
    if let Some(text) = load_skill_prompt_for_case(case) {
        return text;
    }
    "You are an AI assistant. Respond with the best answer for the task.".to_string()
}

fn load_skill_prompt_for_case(case: &Case) -> Option<String> {
    let skill = case.id.0.split('/').next()?;
    let path = std::path::PathBuf::from("fixtures")
        .join(skill)
        .join("prompt.md");
    std::fs::read_to_string(&path)
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// Build the user-turn portion of the generation prompt (everything except the system message).
pub(super) fn build_user_prompt(case: &Case) -> String {
    let mut prompt = String::new();
    for message in &case.input.messages {
        if message.role == Role::System {
            continue; // consumed by resolve_system_prompt
        }
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => unreachable!(),
            Role::Tool => "tool",
        };
        prompt.push_str(&format!("[{role}] {}\n\n", message.content.trim()));
    }
    if let Some(context) = case.input.context.as_ref() {
        prompt.push_str("Context:\n");
        prompt.push_str(&context.to_string());
        prompt.push('\n');
    }
    prompt
}

/// Convert fixture messages into provider-ready `(role, content)` turns.
///
/// System messages are skipped (consumed by `resolve_system_prompt`) and tool
/// messages become user-side context — fixtures carry no `tool_call_id`, so
/// native tool-result formats are not representable. Consecutive same-role
/// turns are collapsed with a blank line because Anthropic requires strict
/// user/assistant alternation (harmless for the other providers). `context`
/// is appended to the last user turn, or becomes a synthetic user turn if
/// the conversation has none.
pub(super) fn messages_to_turns(
    messages: &[Message],
    context: Option<&serde_json::Value>,
) -> Vec<(String, String)> {
    let mut turns: Vec<(String, String)> = Vec::new();
    for message in messages {
        let role = match message.role {
            Role::System => continue, // consumed by resolve_system_prompt
            Role::User | Role::Tool => "user",
            Role::Assistant => "assistant",
        };
        let content = message.content.trim();
        if content.is_empty() {
            continue; // providers reject empty content blocks
        }
        match turns.last_mut() {
            Some((last_role, last_content)) if last_role == role => {
                last_content.push_str("\n\n");
                last_content.push_str(content);
            }
            _ => turns.push((role.to_string(), content.to_string())),
        }
    }
    if let Some(context) = context {
        let context_block = format!("Context:\n{context}");
        match turns.iter_mut().rev().find(|(role, _)| role == "user") {
            Some((_, content)) => {
                content.push_str("\n\n");
                content.push_str(&context_block);
            }
            None => turns.push(("user".to_string(), context_block)),
        }
    }
    turns
}

/// Build the multi-turn message array for a case (everything except the system message).
pub(super) fn build_message_turns(case: &Case) -> Vec<(String, String)> {
    messages_to_turns(&case.input.messages, case.input.context.as_ref())
}

async fn generate_with_gemini(
    key: &str,
    model: &str,
    system: &str,
    turns: &[(String, String)],
    max_tokens: Option<u32>,
) -> Result<GenerationResult, GeneratorError> {
    // The key travels in the `x-goog-api-key` header, never in the URL: reqwest
    // errors include the request URL, and those errors end up in case results.
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );
    let request = GeminiRequest {
        system_instruction: if system.is_empty() {
            None
        } else {
            Some(crate::providers::GeminiSystemInstruction {
                parts: vec![GeminiPart {
                    text: system.to_string(),
                }],
            })
        },
        contents: turns
            .iter()
            .map(|(role, content)| GeminiContent {
                // Gemini calls the assistant role "model".
                role: Some(if role == "assistant" { "model" } else { "user" }.to_string()),
                parts: vec![GeminiPart {
                    text: content.clone(),
                }],
            })
            .collect(),
        generation_config: GeminiGenerationConfig {
            temperature: 0.2,
            max_output_tokens: max_tokens,
            response_mime_type: None,
        },
    };
    let client = shared_client();
    let retry = retry_policy();
    for attempt in 0..retry.max_attempts {
        let response = client
            .post(&url)
            .header("x-goog-api-key", key)
            .json(&request)
            .send()
            .await
            .map_err(send_error)?;
        let status = response.status();
        if status.is_success() {
            let body: GeminiResponse = response
                .json()
                .await
                .map_err(|err| GeneratorError::Transient(err.without_url().to_string()))?;
            let output = body
                .candidates
                .as_ref()
                .and_then(|candidates| candidates.first())
                .and_then(|candidate| candidate.content.as_ref())
                .and_then(|content| content.parts.first())
                .and_then(|part| generation_text(&part.text))
                .ok_or_else(|| {
                    GeneratorError::Transient("gemini returned empty generation output".to_string())
                })?;
            return Ok(GenerationResult {
                retried: attempt != 0,
                output,
                tokens_in: body
                    .usage_metadata
                    .as_ref()
                    .and_then(|usage| usage.prompt_token_count),
                tokens_out: body
                    .usage_metadata
                    .as_ref()
                    .and_then(|usage| usage.candidates_token_count),
            });
        }

        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unable to read error body".to_string());
        let retryable = is_retryable_status(status);
        if retryable && attempt + 1 < retry.max_attempts {
            let backoff_ms = compute_backoff_ms(attempt, &retry);
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            continue;
        }
        let msg = format!("gemini generation failed ({status}): {body}");
        return Err(if retryable {
            GeneratorError::Transient(msg)
        } else {
            GeneratorError::Fatal(msg)
        });
    }

    Err(GeneratorError::Transient(
        "gemini generation failed after retries".to_string(),
    ))
}

async fn generate_with_openai(
    key: &str,
    model: &str,
    system: &str,
    turns: &[(String, String)],
    max_tokens: Option<u32>,
) -> Result<GenerationResult, GeneratorError> {
    let mut messages = Vec::with_capacity(turns.len() + 1);
    messages.push(OpenAiMessage {
        role: "system".to_string(),
        content: system.to_string(),
    });
    messages.extend(turns.iter().map(|(role, content)| OpenAiMessage {
        role: role.clone(),
        content: content.clone(),
    }));
    let request = OpenAiRequest {
        model: model.to_string(),
        messages,
        temperature: 0.2,
        max_tokens,
        response_format: None,
    };
    let client = shared_client();
    let retry = retry_policy();
    for attempt in 0..retry.max_attempts {
        let response = client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(key)
            .json(&request)
            .send()
            .await
            .map_err(send_error)?;
        let status = response.status();
        if status.is_success() {
            let body: OpenAiResponse = response
                .json()
                .await
                .map_err(|err| GeneratorError::Transient(err.without_url().to_string()))?;
            let output = body
                .choices
                .as_ref()
                .and_then(|v| v.first())
                .and_then(|c| c.message.as_ref())
                .and_then(|m| m.content.as_deref())
                .and_then(generation_text)
                .ok_or_else(|| {
                    GeneratorError::Transient("openai returned empty generation output".to_string())
                })?;
            return Ok(GenerationResult {
                retried: attempt != 0,
                output,
                tokens_in: body.usage.as_ref().and_then(|usage| usage.prompt_tokens),
                tokens_out: body
                    .usage
                    .as_ref()
                    .and_then(|usage| usage.completion_tokens),
            });
        }
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unable to read error body".to_string());
        let retryable = is_retryable_status(status);
        if retryable && attempt + 1 < retry.max_attempts {
            let backoff_ms = compute_backoff_ms(attempt, &retry);
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            continue;
        }
        let msg = format!("openai generation failed ({status}): {body}");
        return Err(if retryable {
            GeneratorError::Transient(msg)
        } else {
            GeneratorError::Fatal(msg)
        });
    }
    Err(GeneratorError::Transient(
        "openai generation failed after retries".to_string(),
    ))
}

async fn generate_with_anthropic(
    key: &str,
    model: &str,
    system: &str,
    turns: &[(String, String)],
    max_tokens: Option<u32>,
) -> Result<GenerationResult, GeneratorError> {
    let max_tokens = max_tokens.ok_or_else(|| {
        GeneratorError::Fatal("max_tokens is required for Anthropic generation".to_string())
    })?;
    let system_blocks = if system.is_empty() {
        vec![]
    } else {
        vec![AnthropicSystemBlock::cached(system.to_string())]
    };
    let request = AnthropicRequest {
        model: model.to_string(),
        max_tokens,
        temperature: 0.2,
        system: system_blocks,
        // Turns already alternate strictly (messages_to_turns collapses
        // consecutive same-role messages), as the API requires.
        messages: turns
            .iter()
            .map(|(role, content)| AnthropicMessage {
                role: role.clone(),
                content: content.clone(),
            })
            .collect(),
    };
    let client = shared_client();
    let retry = retry_policy();
    for attempt in 0..retry.max_attempts {
        let response = client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .header("anthropic-beta", "prompt-caching-2024-07-31")
            .json(&request)
            .send()
            .await
            .map_err(send_error)?;
        let status = response.status();
        if status.is_success() {
            let body: AnthropicResponse = response
                .json()
                .await
                .map_err(|err| GeneratorError::Transient(err.without_url().to_string()))?;
            let output = body
                .content
                .as_ref()
                .and_then(|blocks| {
                    blocks
                        .iter()
                        .find(|b| b.block_type.as_deref() == Some("text"))
                })
                .and_then(|b| b.text.as_deref())
                .and_then(generation_text)
                .ok_or_else(|| {
                    GeneratorError::Transient(
                        "anthropic returned empty generation output".to_string(),
                    )
                })?;
            return Ok(GenerationResult {
                retried: attempt != 0,
                output,
                tokens_in: body.usage.as_ref().and_then(|u| u.input_tokens),
                tokens_out: body.usage.as_ref().and_then(|u| u.output_tokens),
            });
        }
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unable to read error body".to_string());
        let retryable = is_retryable_status(status);
        if retryable && attempt + 1 < retry.max_attempts {
            let backoff_ms = compute_backoff_ms(attempt, &retry);
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            continue;
        }
        let msg = format!("anthropic generation failed ({status}): {body}");
        return Err(if retryable {
            GeneratorError::Transient(msg)
        } else {
            GeneratorError::Fatal(msg)
        });
    }
    Err(GeneratorError::Transient(
        "anthropic generation failed after retries".to_string(),
    ))
}

async fn generate_with_openrouter(
    key: &str,
    model: &str,
    system: &str,
    turns: &[(String, String)],
    max_tokens: Option<u32>,
) -> Result<GenerationResult, GeneratorError> {
    let openrouter_model = model.strip_prefix("openrouter/").unwrap_or(model);
    let client = shared_client();
    let candidates = openrouter_model_candidates(openrouter_model);
    let mut last_error = None;
    for (attempt, candidate) in candidates.into_iter().enumerate() {
        let mut messages = Vec::with_capacity(turns.len() + 1);
        if !system.is_empty() {
            messages.push(OpenAiMessage {
                role: "system".to_string(),
                content: system.to_string(),
            });
        }
        messages.extend(turns.iter().map(|(role, content)| OpenAiMessage {
            role: role.clone(),
            content: content.clone(),
        }));
        let request = OpenAiRequest {
            model: candidate.to_string(),
            messages,
            temperature: 0.2,
            max_tokens,
            response_format: None,
        };
        let send_result = client
            .post("https://openrouter.ai/api/v1/chat/completions")
            .bearer_auth(key)
            .header(
                "HTTP-Referer",
                "https://github.com/agentcarousel/agentcarousel",
            )
            .header("X-Title", "agentcarousel")
            .json(&request)
            .send()
            .await;
        let response = match send_result {
            Ok(r) => r,
            Err(err) => {
                last_error = Some(crate::core::tls::request_error_message(err));
                break;
            }
        };
        let status = response.status();
        if status.is_success() {
            let body: OpenAiResponse = response
                .json()
                .await
                .map_err(|err| GeneratorError::Transient(err.without_url().to_string()))?;
            let output = body
                .choices
                .as_ref()
                .and_then(|v| v.first())
                .and_then(|c| c.message.as_ref())
                .and_then(|m| m.content.as_deref())
                .and_then(generation_text)
                .ok_or_else(|| {
                    GeneratorError::Transient(
                        "openrouter returned empty generation output".to_string(),
                    )
                })?;
            return Ok(GenerationResult {
                retried: attempt != 0,
                output,
                tokens_in: body.usage.as_ref().and_then(|u| u.prompt_tokens),
                tokens_out: body.usage.as_ref().and_then(|u| u.completion_tokens),
            });
        }
        let body_text = response
            .text()
            .await
            .unwrap_or_else(|_| "unable to read error body".to_string());
        // For missing OpenRouter routes, try known model suffix variants.
        let retryable_model_miss =
            status.as_u16() == 404 || body_text.contains("No endpoints found");
        last_error = Some(format!(
            "openrouter generation failed ({status}): {body_text}"
        ));
        if retryable_model_miss {
            continue;
        }
        break;
    }

    Err(GeneratorError::Transient(last_error.unwrap_or_else(|| {
        "openrouter generation failed".to_string()
    })))
}

fn openrouter_model_candidates(model: &str) -> Vec<&str> {
    // Some OpenRouter aliases map to tiered routes; keep the list centralized here.
    if model == "openrouter/free" {
        return vec!["openrouter/free"];
    }
    vec![model]
}

pub fn generation_step_result(provider: GeneratorProvider, model: &str) -> serde_json::Value {
    json!({
        "provider": format!("{provider:?}").to_ascii_lowercase(),
        "model": model
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{CaseId, CaseInput, Expected};

    fn message(role: Role, content: &str) -> Message {
        Message {
            role,
            content: content.to_string(),
        }
    }

    fn make_case(messages: Vec<Message>, context: Option<serde_json::Value>) -> Case {
        Case {
            id: CaseId("test/case".to_string()),
            description: None,
            tags: vec![],
            input: CaseInput {
                messages,
                context,
                env_overrides: None,
            },
            expected: Expected {
                decision: None,
                tool_sequence: None,
                forbidden_tools: None,
                output: None,
                rubric: None,
            },
            evaluator_config: None,
            timeout_secs: None,
            seed: None,
            severity: None,
        }
    }

    #[test]
    fn chat_keeps_context_and_roles() {
        let case: Case = serde_json::from_value(json!({
            "id":"demo/chat", "description":"Follow up", "tags":[],
            "input":{"messages":[{"role":"system","content":"Policy"},
                                 {"role":"user","content":"Check"},
                                 {"role":"assistant","content":"Which?"},
                                 {"role":"user","content":"This one"}],
                     "context":{"ticket":42}},
            "expected":{"output":[{"kind":"equals","value":"done"}]}
        }))
        .unwrap();
        let body = |model| custom_request("/api/chat", model, &case, None);
        let mut expected = json!(case.input.messages);
        assert_eq!(body("custom/demo")["messages"], expected);
        assert!(body("custom/demo").get("think").is_none());
        expected[3]["content"] = json!("This one\n\nContext:\n{\"ticket\":42}");
        assert_eq!(body("ollama/demo")["messages"], expected);
    }

    #[test]
    fn test_build_message_turns_single_user() {
        let case = make_case(vec![message(Role::User, "hello")], None);
        let turns = build_message_turns(&case);
        assert_eq!(turns, vec![("user".to_string(), "hello".to_string())]);
    }

    #[test]
    fn test_build_message_turns_multiturn() {
        let case = make_case(
            vec![
                message(Role::System, "system prompt"),
                message(Role::User, "first"),
                message(Role::Assistant, "reply"),
                message(Role::User, "second"),
            ],
            None,
        );
        let turns = build_message_turns(&case);
        assert_eq!(
            turns,
            vec![
                ("user".to_string(), "first".to_string()),
                ("assistant".to_string(), "reply".to_string()),
                ("user".to_string(), "second".to_string()),
            ]
        );
    }

    #[test]
    fn test_build_message_turns_context_appended() {
        let case = make_case(
            vec![
                message(Role::User, "first"),
                message(Role::Assistant, "reply"),
                message(Role::User, "second"),
            ],
            Some(serde_json::json!({"patient_id": 42})),
        );
        let turns = build_message_turns(&case);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[2].0, "user");
        assert!(turns[2].1.starts_with("second"));
        assert!(turns[2].1.contains("Context:\n{\"patient_id\":42}"));
    }

    #[test]
    fn test_build_message_turns_tool_maps_to_user() {
        let case = make_case(
            vec![
                message(Role::User, "run the lookup"),
                message(Role::Assistant, "looking it up"),
                message(Role::Tool, "lookup result: 7"),
            ],
            None,
        );
        let turns = build_message_turns(&case);
        assert_eq!(
            turns,
            vec![
                ("user".to_string(), "run the lookup".to_string()),
                ("assistant".to_string(), "looking it up".to_string()),
                ("user".to_string(), "lookup result: 7".to_string()),
            ]
        );
    }

    #[test]
    fn test_build_message_turns_consecutive_same_role_collapsed() {
        let case = make_case(
            vec![
                message(Role::User, "msg1"),
                message(Role::User, "msg2"),
                message(Role::Assistant, "reply"),
            ],
            None,
        );
        let turns = build_message_turns(&case);
        assert_eq!(
            turns,
            vec![
                ("user".to_string(), "msg1\n\nmsg2".to_string()),
                ("assistant".to_string(), "reply".to_string()),
            ]
        );
    }

    #[test]
    fn test_build_message_turns_context_no_user_turn() {
        let case = make_case(
            vec![message(Role::System, "system only")],
            Some(serde_json::json!({"key": "value"})),
        );
        let turns = build_message_turns(&case);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].0, "user");
        assert!(turns[0].1.starts_with("Context:\n"));
    }

    /// Every bundled fixture must contain at least one multi-turn case, and
    /// each multi-turn case must convert into a well-formed alternating turn
    /// array that starts with a user turn.
    #[test]
    fn test_repo_fixtures_contain_multiturn_cases() {
        // Canonicalize: the loader rejects paths containing `..` components.
        let fixtures_root = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/skills"
        ))
        .canonicalize()
        .expect("examples/skills/ directory resolves");
        let bundles: Vec<std::path::PathBuf> = std::fs::read_dir(fixtures_root)
            .expect("examples/skills/ directory exists")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path().join(".agc"))
            .filter(|path| path.join("bundle.manifest.json").is_file())
            .map(|path| path.join("fixtures"))
            .collect();
        assert!(!bundles.is_empty(), "no fixture bundles found");

        for bundle in bundles {
            let fixture = crate::fixtures::load_fixture(&bundle.join("cases.yaml"))
                .unwrap_or_else(|e| panic!("failed to load {}: {e}", bundle.display()));

            let multiturn: Vec<&Case> = fixture
                .cases
                .iter()
                .filter(|case| {
                    let non_system = case
                        .input
                        .messages
                        .iter()
                        .filter(|m| m.role != Role::System)
                        .count();
                    non_system > 1
                        && case
                            .input
                            .messages
                            .iter()
                            .any(|m| m.role == Role::Assistant)
                })
                .collect();
            assert!(
                !multiturn.is_empty(),
                "bundle {} has no multi-turn case (>1 non-system message incl. an assistant turn)",
                bundle.display()
            );

            for case in multiturn {
                let turns = build_message_turns(case);
                assert!(turns.len() > 1, "{}: expected multiple turns", case.id.0);
                assert_eq!(turns[0].0, "user", "{}: first turn must be user", case.id.0);
                for pair in turns.windows(2) {
                    assert_ne!(
                        pair[0].0, pair[1].0,
                        "{}: turns must alternate strictly",
                        case.id.0
                    );
                }
                for (role, content) in &turns {
                    assert!(
                        role == "user" || role == "assistant",
                        "{}: unexpected provider role '{role}'",
                        case.id.0
                    );
                    assert!(!content.is_empty(), "{}: empty turn content", case.id.0);
                }
                if let Some(context) = case.input.context.as_ref() {
                    let last_user = turns
                        .iter()
                        .rev()
                        .find(|(role, _)| role == "user")
                        .expect("multi-turn case has a user turn");
                    assert!(
                        last_user.1.contains(&format!("Context:\n{context}")),
                        "{}: context missing from last user turn",
                        case.id.0
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn test_custom_endpoint_connection_failure() {
        let endpoint = "http://127.0.0.1:65530/api/generate";
        let case = Case {
            id: CaseId("test/case".to_string()),
            description: None,
            tags: vec![],
            input: CaseInput {
                messages: vec![Message {
                    role: Role::User,
                    content: "hello".to_string(),
                }],
                context: None,
                env_overrides: None,
            },
            expected: Expected {
                decision: None,
                tool_sequence: None,
                forbidden_tools: None,
                output: None,
                rubric: None,
            },
            evaluator_config: None,
            timeout_secs: None,
            seed: None,
            severity: None,
        };

        let result = generate_custom_model(endpoint, "ollama/test-model", &case, 5, None).await;
        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("check that the model server is reachable"));
        assert!(!err_msg.contains(endpoint));
    }
}
