//! Bind observations at the point where the session saw each interaction.
use super::contracts::*;
use super::execution::Capture;
use super::observations::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, num::NonZeroU32};

pub(crate) struct Recorder {
    expected: AttemptIdentity,
    records: Vec<Observation>,
    turn: NonZeroU32,
    current: Turn,
    consulted: bool,
    witness: bool,
    ids: HashSet<RequestId>,
    pending: Vec<Request>,
}

fn fingerprint(value: &impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    Ok(format!(
        "sha256:{}",
        crate::core::hex_util::hex_lower(&Sha256::digest(bytes))
    ))
}

fn tool(call: &ToolRequest) -> Request {
    Request {
        id: RequestId(call.id.clone()),
        action: Action::Tool {
            name: call.name.clone(),
            arguments: call.arguments.clone(),
        },
    }
}

impl Recorder {
    pub(crate) fn new(expected: AttemptIdentity) -> Result<Self, String> {
        if !expected.valid_identity() {
            return Err(AttributionError::Identity.to_string());
        }
        Ok(Self {
            expected,
            records: Vec::new(),
            turn: NonZeroU32::MIN,
            current: Turn::default(),
            consulted: false,
            witness: false,
            ids: HashSet::new(),
            pending: Vec::new(),
        })
    }

    /// Used only by AGC's own catalog loader. Protocol messages cannot mark
    /// hidden operations as witnessed by the host.
    pub(crate) fn with_local_loader(mut self) -> Self {
        self.witness = true;
        self
    }

    fn append(&mut self, source: Source, event: Event) -> Result<(), String> {
        let sequence = u32::try_from(self.records.len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .and_then(NonZeroU32::new)
            .ok_or("too many observations")?;
        let item = Observation::new(self.expected.clone(), self.turn, sequence, source, event)
            .map_err(|e| e.to_string())?;
        // Reject contradictory reports before any further dispatch. The final
        // bind also checks the complete request and outcome history.
        self.current.observe(&item).map_err(|e| e.to_string())?;
        self.records.push(item);
        Ok(())
    }

    fn start(&mut self, source: Source, request: Request) -> Result<(), String> {
        if !self.ids.insert(request.id.clone()) {
            return Err("duplicate request ID".into());
        }
        self.append(
            source,
            Event::Requested {
                request: request.clone(),
            },
        )?;
        self.pending.push(request);
        Ok(())
    }

    fn complete(
        &mut self,
        source: Source,
        request: Request,
        result: Response,
        tool_output: Option<ToolOutput>,
    ) -> Result<(), String> {
        let index = self
            .pending
            .iter()
            .position(|r| *r == request)
            .ok_or("unmatched response")?;
        self.append(
            source,
            Event::Returned {
                request,
                result,
                tool_output,
            },
        )?;
        self.pending.remove(index);
        Ok(())
    }

    fn mark_missing(&mut self) -> Result<(), String> {
        for request in std::mem::take(&mut self.pending) {
            self.append(
                Source::Recorder,
                Event::Returned {
                    request,
                    result: Response::Unavailable {
                        reason: "no result recorded for this request".into(),
                    },
                    tool_output: None,
                },
            )?;
        }
        Ok(())
    }
}

impl ObservationRecorder for Recorder {
    type Report = Event;
    type Metadata = Option<Selection>;
    type Capture = Capture;
    type Evidence = AttemptEvidence;

    fn reported(&mut self, event: Event) -> Result<(), String> {
        let source = match event {
            Event::CatalogSupplied { .. }
            | Event::SkillSelection { .. }
            | Event::InstructionsSupplied { .. }
            | Event::SkillLoaded { .. } => {
                if self.witness {
                    Source::Runtime
                } else {
                    Source::AgentReport
                }
            }
            Event::Unavailable {
                responsibility:
                    Responsibility::Selection
                    | Responsibility::SkillLoading
                    | Responsibility::Instructions
                    | Responsibility::Catalog,
                ..
            } => Source::Recorder,
            _ => return Err("unsupported runtime report".into()),
        };
        self.append(source, event)
    }

    fn consulting(&mut self, request: &ModelRequest<'_>) -> Result<(), String> {
        let input_sha256 = fingerprint(request)?;
        self.mark_missing()?;
        if self.consulted {
            self.turn = self.turn.checked_add(1).ok_or("too many turns")?;
            self.current = Turn::default();
        }
        self.consulted = true;
        self.start(
            Source::Recorder,
            Request {
                id: RequestId(format!("model/{}", self.turn)),
                action: Action::Model { input_sha256 },
            },
        )
    }

    fn exchanged(
        &mut self,
        _: &ModelRequest<'_>,
        reply: &AssistantTurn,
        selection: Self::Metadata,
    ) -> Result<(), String> {
        let request = self.pending.first().ok_or("missing model request")?.clone();
        self.complete(
            Source::Provider,
            request,
            Response::Model {
                output_sha256: fingerprint(reply)?,
            },
            None,
        )?;
        // Preserve every proposed call, including those the runtime never submits.
        for call in &reply.requests {
            self.start(Source::Provider, tool(call))?;
        }
        if let Some(choice) = selection {
            self.append(Source::Provider, Event::SkillSelection { choice })?;
        }
        Ok(())
    }

    fn requested(&mut self, call: &ToolRequest) -> Result<Option<String>, String> {
        let request = tool(call);
        if !self.pending.contains(&request) {
            // An adapter may issue its own calls. Reusing an ID with different
            // arguments is rejected before execution, even across turns.
            self.start(Source::Runtime, request)?;
        }
        Ok((self.expected.mode == Mode::Real)
            .then(|| self.expected.runtime.sandbox_plan.clone())
            .flatten())
    }

    fn resolved(
        &mut self,
        call: &ToolRequest,
        output: &ToolOutput,
        capture: Capture,
    ) -> Result<(), String> {
        let (source, result) = capture.into_parts();
        self.complete(source, tool(call), result, Some(output.clone()))
    }

    fn finish(mut self, response: AttemptResult<String>) -> Result<AttemptEvidence, String> {
        self.mark_missing()?;
        match response {
            Ok(text) => self.append(Source::Runtime, Event::FinalResponse { text })?,
            Err(error) => {
                let reason = match error {
                    AttemptError::Provider(_) => "provider failed",
                    AttemptError::Runtime(_) => "runtime failed",
                    AttemptError::Execution(_) => "execution failed",
                    AttemptError::Recording(_) => "recording failed",
                    AttemptError::Interrupted => "operation interrupted",
                };
                self.append(
                    Source::Recorder,
                    Event::Unavailable {
                        responsibility: Responsibility::FinalResponse,
                        reason: reason.into(),
                    },
                )?;
            }
        }
        AttemptEvidence::bind(&self.expected, self.records).map_err(|e| e.to_string())
    }
}

/// Only the evaluator receives the finished transcript and the reviewed check.
/// Do not expose the model-facing output as an independent observation.
pub(crate) fn verify_outcomes(
    expected: &AttemptIdentity,
    evidence: AttemptEvidence,
    mut check: impl FnMut(&Request, &Response, &str) -> Option<bool>,
) -> Result<AttemptEvidence, String> {
    let mut recorder = Recorder::new(expected.clone())?;
    let records = evidence.observations();
    if records.first().is_none_or(|item| &item.attempt != expected) {
        return Err(AttributionError::WrongAttempt.to_string());
    }
    let Some(Observation {
        turn,
        event: Event::FinalResponse { text },
        ..
    }) = records.last()
    else {
        return Ok(evidence);
    };
    recorder.turn = *turn;
    recorder.records = records.to_vec();
    for item in records {
        if let Event::Returned {
            request,
            result: result @ (Response::Captured { .. } | Response::Simulated { .. }),
            ..
        } = &item.event
        {
            if let Some(matches) = check(request, result, text) {
                recorder.append(
                    Source::Verifier,
                    Event::OutcomeChecked {
                        request_id: request.id.clone(),
                        matches,
                    },
                )?;
            }
        }
    }
    AttemptEvidence::bind(expected, recorder.records).map_err(|e| e.to_string())
}
