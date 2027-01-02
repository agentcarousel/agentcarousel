//! Versioned trial semantics shared by the planner and conformance checks.
//! A lifecycle records scheduling decisions. Only the adapter can grant access,
//! and only an evaluator and the evidence verifier can establish the outcome.
use crate::runtime::observations::Mode;
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU32, NonZeroUsize};

/// Version of the domain rules, independent of the crate and archive formats.
pub const VERSION: &str = "1.0.0";
/// Maximum trials or total dispatches in one local plan.
pub const MAX_TRIALS: usize = 4096;

/// Address of one trial within a fixed run. Both coordinates start at one.
/// The planner must check membership against the authorized track and modes.
/// Attempt ordinals are deliberately outside this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialKey<'a> {
    pub run: &'a str,
    pub position: NonZeroUsize,
    pub repetition: NonZeroU32,
    pub mode: Mode,
}

/// Only running work can settle. A settlement may be an observed failure.
/// Cancelled, interrupted and review-required trials retain their denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Planned,
    Running,
    Retryable,
    Settled,
    Cancelled,
    Interrupted,
    ReviewRequired,
}

/// Dispatch and refuse refer to the next attempt. The other events refer
/// to the running attempt. Retry applies only to an infrastructure failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    Dispatch,
    Refuse,
    Retry,
    Settle,
    Cancel,
}

/// An invalid plan, out-of-order event or stale attempt leaves no new result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransitionError {
    #[error("Use a run ID and positive coordinates and limits within the plan budget")]
    Plan,
    #[error("Check the current trial state and attempt before dispatch or settlement")]
    OutOfOrder,
}

/// A single trial. Create this from the resolved plan, never from an agent's
/// report. There is no setter or deserializer for an accepted settlement.
#[derive(Debug)]
pub struct Lifecycle<'a> {
    key: TrialKey<'a>,
    state: State,
    limit: NonZeroU32,
    attempts: u32,
}

impl<'a> Lifecycle<'a> {
    /// Start in Planned with no attempts. The limit includes the first dispatch.
    pub fn new(key: TrialKey<'a>, limit: NonZeroU32) -> Result<Self, TransitionError> {
        if key.run.is_empty()
            || key.run.trim() != key.run
            || key.run.chars().any(char::is_control)
            || key.position.get() > MAX_TRIALS
            || key.repetition.get() as usize > MAX_TRIALS
            || limit.get() as usize > MAX_TRIALS
        {
            return Err(TransitionError::Plan);
        }
        Ok(Self {
            key,
            limit,
            state: State::Planned,
            attempts: 0,
        })
    }

    pub fn key(&self) -> TrialKey<'a> {
        self.key
    }
    pub fn state(&self) -> State {
        self.state
    }
    /// Count actual dispatches only. Refusing a retry does not spend an attempt.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Record a decision on this trial. Callers recheck current authorization
    /// before every Dispatch, including retries. Errors leave the state intact.
    pub fn advance(&mut self, event: Event, attempt: u32) -> Result<State, TransitionError> {
        use State::*;
        self.state = match (self.state, event) {
            (Planned | Retryable, Event::Dispatch | Event::Refuse)
                if attempt == self.attempts + 1 && attempt <= self.limit.get() =>
            {
                if event == Event::Refuse {
                    ReviewRequired
                } else {
                    self.attempts = attempt;
                    Running
                }
            }
            (Running, Event::Retry) if attempt == self.attempts => {
                if attempt == self.limit.get() {
                    Interrupted
                } else {
                    Retryable
                }
            }
            (Running, Event::Settle) if attempt == self.attempts => Settled,
            (Running, Event::Cancel) if attempt == self.attempts => Cancelled,
            _ => return Err(TransitionError::OutOfOrder),
        };
        Ok(self.state)
    }
}
