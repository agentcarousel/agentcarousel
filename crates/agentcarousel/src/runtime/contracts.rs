//! A runtime can report decisions, consult a model and submit tool requests.
//! Only the recorder sees provider metadata and independent execution captures.
//! The caller supplies a fresh runtime, environment and recorder for each attempt.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;

/// Transport values for a model exchange. These carry no permissions or scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToolRequest {
    /// Correlate replies even when a turn requests the same tool twice.
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// A tool can return an error to the model without aborting the attempt.
pub(crate) type ToolOutput = Result<Value, String>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssistantTurn {
    pub text: String,
    pub requests: Vec<ToolRequest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) enum ChatMessage {
    System(String),
    User(String),
    Assistant(AssistantTurn),
    Tool {
        id: String,
        name: String,
        output: ToolOutput,
    },
}

#[derive(Serialize)]
pub(crate) struct ModelRequest<'a> {
    pub messages: &'a [ChatMessage],
    pub tools: &'a [ToolDefinition],
}

/// Exchange a full history with the selected model. Report unsupported
/// capabilities as errors. Never change the model or silently discard tools.
pub(crate) trait ModelProvider: Send {
    type Metadata;

    fn exchange(
        &mut self,
        request: &ModelRequest<'_>,
    ) -> impl Future<Output = Result<(AssistantTurn, Self::Metadata), String>> + Send;
}

/// The engine configures disabled, simulated or controlled execution and binds
/// any reviewed permissions here. The runtime can only submit an untrusted call.
pub(crate) trait ExecutionEnvironment: Send {
    type Capture;

    fn invoke(
        &mut self,
        request: &ToolRequest,
        expected_plan: Option<&str>,
    ) -> impl Future<Output = Result<(ToolOutput, Self::Capture), String>> + Send;
}

/// Bind the recorder to the expected attempt identity before running the agent.
/// Normalize each source separately. A runtime report cannot supply a capture.
/// Errors describe the failure without including private inputs or credentials.
pub(crate) trait ObservationRecorder: Send {
    type Report;
    type Metadata;
    type Capture;
    type Evidence;

    fn reported(&mut self, report: Self::Report) -> Result<(), String>;
    fn consulting(&mut self, request: &ModelRequest<'_>) -> Result<(), String>;
    fn exchanged(
        &mut self,
        request: &ModelRequest<'_>,
        reply: &AssistantTurn,
        metadata: Self::Metadata,
    ) -> Result<(), String>;
    /// Return the expected sandbox digest for correlation. It grants no authority.
    fn requested(&mut self, request: &ToolRequest) -> Result<Option<String>, String>;
    fn resolved(
        &mut self,
        request: &ToolRequest,
        output: &ToolOutput,
        capture: Self::Capture,
    ) -> Result<(), String>;
    fn finish(self, response: AttemptResult<String>) -> Result<Self::Evidence, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AttemptError {
    Runtime(String),
    Provider(String),
    Execution(String),
    Recording(String),
    Interrupted,
}

pub(crate) type AttemptResult<T> = Result<T, AttemptError>;

/// A single session. Supply only the agent's inputs, never fixture expectations.
/// Report selection, instruction delivery and unavailable observations separately.
pub(crate) trait AgentRuntime: Send {
    type Input: Send;
    type Report;

    fn run<P, E, R>(
        self,
        input: Self::Input,
        session: &mut Session<P, E, R>,
    ) -> impl Future<Output = AttemptResult<String>> + Send
    where
        P: ModelProvider,
        E: ExecutionEnvironment,
        R: ObservationRecorder<Report = Self::Report, Metadata = P::Metadata, Capture = E::Capture>;
}

/// Keep the recorder, provider and execution authority out of the runtime's hands.
pub(crate) struct Session<P, E, R> {
    provider: P,
    environment: E,
    recorder: R,
    active: AttemptResult<()>,
}

impl<P, E, R> Session<P, E, R>
where
    P: ModelProvider,
    E: ExecutionEnvironment,
    R: ObservationRecorder<Metadata = P::Metadata, Capture = E::Capture>,
{
    // While awaiting an external operation, assume interruption until its
    // result arrives. Dropping the future must not let a runtime claim success.
    fn check<T>(&mut self, result: AttemptResult<T>) -> AttemptResult<T> {
        self.active = result.as_ref().map(|_| ()).map_err(Clone::clone);
        result
    }

    pub(crate) fn report(&mut self, report: R::Report) -> AttemptResult<()> {
        self.active.clone()?;
        let result = self.recorder.reported(report);
        self.check(result.map_err(AttemptError::Recording))
    }

    pub(crate) async fn consult(
        &mut self,
        request: ModelRequest<'_>,
    ) -> AttemptResult<AssistantTurn> {
        self.active.clone()?;
        let recorded = self.recorder.consulting(&request);
        self.check(recorded.map_err(AttemptError::Recording))?;
        self.active = Err(AttemptError::Interrupted);
        let result = self.provider.exchange(&request).await;
        let (reply, metadata) = self.check(result.map_err(AttemptError::Provider))?;
        let recorded = self.recorder.exchanged(&request, &reply, metadata);
        self.check(recorded.map_err(AttemptError::Recording))?;
        Ok(reply)
    }

    /// Log even a denied request before validation. Return only the tool's
    /// model-facing output, paired with the original call identifier and name.
    pub(crate) async fn submit(&mut self, request: &ToolRequest) -> AttemptResult<ChatMessage> {
        self.active.clone()?;
        let recorded = self.recorder.requested(request);
        let plan = self.check(recorded.map_err(AttemptError::Recording))?;
        self.active = Err(AttemptError::Interrupted);
        let result = self.environment.invoke(request, plan.as_deref()).await;
        let (output, capture) = self.check(result.map_err(AttemptError::Execution))?;
        let recorded = self.recorder.resolved(request, &output, capture);
        self.check(recorded.map_err(AttemptError::Recording))?;
        Ok(ChatMessage::Tool {
            id: request.id.clone(),
            name: request.name.clone(),
            output,
        })
    }
}

/// Finish once, including after a failed interaction. Success here means the
/// recorder produced evidence. Only a separate evaluator can judge the attempt.
pub(crate) async fn run_attempt<A, P, E, R>(
    runtime: A,
    input: A::Input,
    provider: P,
    environment: E,
    recorder: R,
) -> AttemptResult<R::Evidence>
where
    A: AgentRuntime,
    P: ModelProvider,
    E: ExecutionEnvironment,
    R: ObservationRecorder<Report = A::Report, Metadata = P::Metadata, Capture = E::Capture>,
{
    let mut session = Session {
        provider,
        environment,
        recorder,
        active: Ok(()),
    };
    let response = runtime.run(input, &mut session).await;
    session
        .recorder
        .finish(session.active.and(response))
        .map_err(AttemptError::Recording)
}

#[cfg(test)]
mod tests;
