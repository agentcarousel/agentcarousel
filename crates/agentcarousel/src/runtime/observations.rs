//! Each observation says what was seen, who saw it and which attempt it belongs to.
//! The recorder assigns provenance at the point of observation. These records are
//! internal evidence and must never be accepted as messages from an application.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "internal contract awaiting runtime consumers")
)]

use super::contracts::ToolOutput;
use crate::core::{CaseId, RunId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Instructions,
    Simulated,
    Real,
}

/// A final-answer-only runtime can leave its model unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ModelIdentity {
    Unavailable,
    Known {
        provider: String,
        model: String,
        digest: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeIdentity {
    pub name: String,
    /// Fingerprint the runtime, target and configuration without storing credentials.
    pub digest: String,
    /// Set by AGC only for a controlled invocation under this reviewed plan.
    pub sandbox_plan: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttemptIdentity {
    pub run_id: RunId,
    pub case_id: CaseId,
    pub attempt: NonZeroU32,
    pub invocation_id: String,
    pub mode: Mode,
    pub runtime: RuntimeIdentity,
    pub model: ModelIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Recorder,
    Provider,
    /// Directly witnessed at the runtime boundary, such as an intercepted call.
    Runtime,
    /// A claim about an action hidden behind that boundary.
    AgentReport,
    Simulator,
    Sandbox,
    Verifier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    Observed,
    IndependentlyVerified,
    Simulated,
    AgentReported,
    Unobserved,
    NotTested,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstructionSource {
    pub skill: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Selected(String),
    Declined,
}

/// Recorder-assigned and unique across both kinds of request in an invocation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: RequestId,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Model {
        input_sha256: String,
    },
    /// Keep the arguments as received, including invalid ones.
    Tool {
        name: String,
        arguments: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProcessStatus {
    Exited(i32),
    TimedOut,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    Model {
        output_sha256: String,
    },
    Unavailable {
        reason: String,
    },
    Declined {
        reason: String,
    },
    Simulated {
        output: Value,
    },
    Reported {
        output: Value,
    },
    Captured {
        status: ProcessStatus,
        stdout: String,
        stderr: String,
        effects: Value,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Responsibility {
    Catalog,
    Selection,
    Instructions,
    SkillLoading,
    ModelCall,
    ToolRequest,
    ToolResult,
    Outcome,
    FinalResponse,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    CatalogSupplied {
        skills: Vec<InstructionSource>,
    },
    SkillSelection {
        choice: Selection,
    },
    InstructionsSupplied {
        instruction: InstructionSource,
    },
    SkillLoaded {
        instruction: InstructionSource,
    },
    Requested {
        request: Request,
    },
    /// The result must identify the exact observed request, including its arguments.
    Returned {
        request: Request,
        result: Response,
        /// What the session offered to the runtime, separate from any captured effect.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_output: Option<ToolOutput>,
    },
    FinalResponse {
        text: String,
    },
    /// A later check against the final response can refer to an earlier turn.
    OutcomeChecked {
        request_id: RequestId,
        matches: bool,
    },
    Unavailable {
        responsibility: Responsibility,
        reason: String,
    },
    NotTested {
        responsibility: Responsibility,
        reason: String,
    },
}

/// Both ordinals start at one. Sequence numbers span the entire attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub attempt: AttemptIdentity,
    pub turn: NonZeroU32,
    pub sequence: NonZeroU32,
    pub source: Source,
    pub class: EvidenceClass,
    pub event: Event,
}

/// Only a bound trace is ready for consumers. Binding checks consistency, never
/// the truth of a report, permission to execute or success of the attempt.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct AttemptEvidence(Vec<Observation>);

#[derive(Debug, PartialEq, Eq, Error)]
pub enum AttributionError {
    #[error("incomplete or invalid identity")]
    Identity,
    #[error("observation belongs to a different attempt")]
    WrongAttempt,
    #[error("out of order observation or turn")]
    Order,
    #[error("source, mode or evidence class contradicts the event")]
    Provenance,
    #[error("contradictory or duplicate observation")]
    Conflict,
    #[error("missing, reused or mismatched request")]
    Request,
    #[error("outcome lacks a matching captured or simulated result and final response")]
    Outcome,
    #[error("missing result or terminal observation")]
    Incomplete,
}

fn identifier(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.chars().any(char::is_control)
}

fn fingerprint(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
    })
}

impl AttemptIdentity {
    pub(super) fn valid_identity(&self) -> bool {
        identifier(&self.run_id.0)
            && identifier(&self.case_id.0)
            && identifier(&self.invocation_id)
            && identifier(&self.runtime.name)
            && fingerprint(&self.runtime.digest)
            && self.runtime.sandbox_plan.as_deref().is_none_or(fingerprint)
            && match &self.model {
                ModelIdentity::Unavailable => true,
                ModelIdentity::Known {
                    provider,
                    model,
                    digest,
                } => identifier(provider) && identifier(model) && fingerprint(digest),
            }
    }
}

impl InstructionSource {
    fn valid_source(&self) -> bool {
        identifier(&self.skill) && identifier(&self.path) && fingerprint(&self.sha256)
    }
}

impl Response {
    fn response_class(
        &self,
        action: &Action,
        source: Source,
        attempt: &AttemptIdentity,
    ) -> Result<EvidenceClass, AttributionError> {
        use Action::*;
        use EvidenceClass as Class;
        use Source::*;

        match (action, self, source) {
            (_, Self::Unavailable { reason }, Recorder) if !reason.trim().is_empty() => {
                Ok(Class::Unobserved)
            }
            (Model { .. }, Self::Model { output_sha256 }, Provider)
                if fingerprint(output_sha256) =>
            {
                Ok(Class::Observed)
            }
            (Tool { .. }, Self::Declined { reason }, Recorder) if !reason.trim().is_empty() => {
                Ok(Class::Observed)
            }
            (Tool { .. }, Self::Reported { .. }, AgentReport) => Ok(Class::AgentReported),
            (Tool { .. }, Self::Simulated { .. }, Simulator) if attempt.mode == Mode::Simulated => {
                Ok(Class::Simulated)
            }
            (Tool { .. }, Self::Captured { .. }, Sandbox)
                if attempt.mode == Mode::Real && attempt.runtime.sandbox_plan.is_some() =>
            {
                Ok(Class::IndependentlyVerified)
            }
            _ => Err(AttributionError::Provenance),
        }
    }
}

impl Event {
    /// Derive the strongest statement the recorder can make about this event.
    /// In particular, a successful capture can record an unsuccessful process.
    fn classify(
        &self,
        attempt: &AttemptIdentity,
        source: Source,
    ) -> Result<(Responsibility, EvidenceClass), AttributionError> {
        use Event::*;
        use EvidenceClass as Class;
        use Responsibility as R;
        use Source::*;

        let mode = attempt.mode;
        let observed = match source {
            AgentReport => Class::AgentReported,
            _ => Class::Observed,
        };
        let classification = match (self, source) {
            (CatalogSupplied { skills }, Recorder | Runtime | AgentReport)
                if skills.iter().all(InstructionSource::valid_source) =>
            {
                (R::Catalog, observed)
            }
            (InstructionsSupplied { instruction }, Recorder | Runtime | AgentReport)
                if instruction.valid_source() =>
            {
                (R::Instructions, observed)
            }
            (SkillLoaded { instruction }, Recorder | Runtime | AgentReport)
                if instruction.valid_source() =>
            {
                (R::SkillLoading, observed)
            }
            (SkillSelection { choice }, Provider | Runtime | AgentReport) => {
                if matches!(choice, Selection::Selected(name) if !identifier(name)) {
                    return Err(AttributionError::Identity);
                }
                (R::Selection, observed)
            }
            (Requested { request }, _) if identifier(&request.id.0) => {
                match (&request.action, source) {
                    (Action::Model { input_sha256 }, Recorder)
                        if attempt.model != ModelIdentity::Unavailable
                            && fingerprint(input_sha256) =>
                    {
                        (R::ModelCall, Class::Observed)
                    }
                    (Action::Tool { name, .. }, Provider | Runtime)
                        if mode != Mode::Instructions
                            && !request.id.0.starts_with("model/")
                            && identifier(name) =>
                    {
                        (R::ToolRequest, Class::Observed)
                    }
                    _ => return Err(AttributionError::Provenance),
                }
            }
            (
                Returned {
                    request,
                    result,
                    tool_output,
                },
                _,
            ) => {
                if let Some(output) = tool_output {
                    if matches!(
                        result,
                        Response::Model { .. } | Response::Unavailable { .. }
                    ) || (matches!(result, Response::Declined { .. }) && output.is_ok())
                    {
                        return Err(AttributionError::Provenance);
                    }
                }
                let responsibility = match request.action {
                    Action::Model { .. } => R::ModelCall,
                    Action::Tool { .. } => R::ToolResult,
                };
                (
                    responsibility,
                    result.response_class(&request.action, source, attempt)?,
                )
            }
            (FinalResponse { .. }, Provider | Runtime) => (R::FinalResponse, Class::Observed),
            (OutcomeChecked { .. }, Verifier) => match mode {
                Mode::Real => (R::Outcome, Class::IndependentlyVerified),
                Mode::Simulated => (R::Outcome, Class::Simulated),
                Mode::Instructions => return Err(AttributionError::Provenance),
            },
            (
                Unavailable {
                    responsibility,
                    reason,
                },
                Recorder,
            ) if !reason.trim().is_empty() => (*responsibility, Class::Unobserved),
            (
                NotTested {
                    responsibility,
                    reason,
                },
                Recorder,
            ) if !reason.trim().is_empty() => (*responsibility, Class::NotTested),
            _ => return Err(AttributionError::Provenance),
        };
        Ok(classification)
    }
}

impl Observation {
    pub fn new(
        attempt: AttemptIdentity,
        turn: NonZeroU32,
        sequence: NonZeroU32,
        source: Source,
        event: Event,
    ) -> Result<Self, AttributionError> {
        let (_, class) = event.classify(&attempt, source)?;
        Ok(Self {
            attempt,
            turn,
            sequence,
            source,
            class,
            event,
        })
    }
}

/// One provider exchange can yield multiple distinct application requests.
/// Whole-turn gaps conflict with observations, but a missing result for one
/// request can coexist with a captured result for a different request.
#[derive(Default)]
pub(super) struct Turn {
    seen: HashMap<Responsibility, bool>,
    model_replied: bool,
}

impl Turn {
    pub(super) fn observe(
        &mut self,
        item: &Observation,
    ) -> Result<Responsibility, AttributionError> {
        let (responsibility, class) = item.event.classify(&item.attempt, item.source)?;
        let response = matches!(item.event, Event::Returned { .. });
        if item.class != class
            || (item.source == Source::Provider && !response && !self.model_replied)
        {
            return Err(AttributionError::Provenance);
        }
        let gap = matches!(
            item.event,
            Event::Unavailable { .. } | Event::NotTested { .. }
        );
        if let Some(&was_gap) = self.seen.get(&responsibility) {
            if was_gap
                || gap
                || responsibility == Responsibility::Selection
                || (responsibility == Responsibility::ModelCall && !response)
            {
                return Err(AttributionError::Conflict);
            }
        }
        self.seen.insert(responsibility, gap);
        if matches!(
            item.event,
            Event::Returned {
                result: Response::Model { .. },
                ..
            }
        ) {
            self.model_replied = true;
        }
        Ok(responsibility)
    }
}

impl AttemptEvidence {
    /// The expected identity comes from the invoking recorder, never the first event.
    /// Decode saved observations into a vector and repeat this check before use.
    pub fn bind(
        expected: &AttemptIdentity,
        observations: Vec<Observation>,
    ) -> Result<Self, AttributionError> {
        use AttributionError as Error;
        if !expected.valid_identity() {
            return Err(Error::Identity);
        }
        let mut turn_number = 0;
        let mut turn = Turn::default();
        let mut pending = HashMap::new();
        let mut returned = HashMap::new();
        let mut checked = HashSet::new();
        let mut terminal: Option<&Event> = None;
        for (index, item) in observations.iter().enumerate() {
            if &item.attempt != expected {
                return Err(Error::WrongAttempt);
            }
            if item.sequence.get() as usize != index + 1 {
                return Err(Error::Order);
            }
            if item.turn.get() != turn_number {
                if item.turn.get().checked_sub(1) != Some(turn_number)
                    || !pending.is_empty()
                    || terminal.is_some()
                {
                    return Err(Error::Order);
                }
                turn_number = item.turn.get();
                turn = Turn::default();
            }
            let responsibility = turn.observe(item)?;
            if terminal.is_some() && responsibility != Responsibility::Outcome {
                return Err(Error::Order);
            }
            match &item.event {
                Event::Requested { request } => {
                    if returned.contains_key(&request.id)
                        || pending.insert(&request.id, request).is_some()
                    {
                        return Err(Error::Request);
                    }
                }
                Event::Returned {
                    request, result, ..
                } => {
                    if pending.remove(&request.id) != Some(request) {
                        return Err(Error::Request);
                    }
                    returned.insert(&request.id, result);
                }
                Event::OutcomeChecked { request_id, .. } => {
                    if !matches!(terminal, Some(Event::FinalResponse { .. }))
                        || !matches!(
                            returned.get(request_id),
                            Some(Response::Captured { .. } | Response::Simulated { .. })
                        )
                        || !checked.insert(request_id)
                    {
                        return Err(Error::Outcome);
                    }
                }
                event if responsibility == Responsibility::FinalResponse => terminal = Some(event),
                _ => {}
            }
        }
        if terminal.is_none() || !pending.is_empty() {
            return Err(Error::Incomplete);
        }
        Ok(Self(observations))
    }

    pub fn observations(&self) -> &[Observation] {
        &self.0
    }
}

#[cfg(test)]
mod tests;
