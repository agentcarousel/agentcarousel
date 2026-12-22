//! A narrow contract for the entire adapter reply and its supporting exchange.
//! Never infer success, intent, or a missing call from prose or generated steps.
use crate::core::{AssertionKind, ExecutionTrace, Expected, StepKind, ToolOrder, TraceSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", try_from = "String")]
pub enum Outcome {
    Completed,
    Deferred,
    Refused,
}

// Require a string even for unit variants. Serde also accepts externally
// tagged objects such as {"completed":null} by default.
impl TryFrom<String> for Outcome {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "completed" => Ok(Self::Completed),
            "deferred" => Ok(Self::Deferred),
            "refused" => Ok(Self::Refused),
            _ => Err("Choose an outcome value of completed, deferred or refused"),
        }
    }
}

impl Expected {
    pub(crate) fn outcome(&self) -> Result<Option<Outcome>, String> {
        if self.rubric.iter().flatten().any(|r| {
            r.auto_check
                .as_ref()
                .is_some_and(|a| a.kind == AssertionKind::Outcome)
        }) {
            return Err(
                "Use kind: outcome in expected.output, never as a weighted rubric item".into(),
            );
        }
        let mut rules = self
            .output
            .iter()
            .flatten()
            .filter(|a| a.kind == AssertionKind::Outcome);
        let Some(rule) = rules.next() else {
            return Ok(None);
        };
        if rules.next().is_some() || rule.field.is_some() {
            return Err("Use one whole-reply outcome assertion without field".into());
        }
        if self.decision.is_some() {
            return Err(
                "Choose one whole-reply format, either a decision label or an outcome report"
                    .into(),
            );
        }
        let outcome = Outcome::try_from(rule.value.clone())?;
        let calls = self
            .tool_sequence
            .as_deref()
            .ok_or("An outcome requires an explicit tool_sequence. Use [] for no calls")?;
        if calls.is_empty() && outcome == Outcome::Completed {
            return Err("A completed outcome requires a confirming tool call".into());
        }
        for call in calls {
            if call.order != ToolOrder::Strict
                || call.tool.trim().is_empty()
                || !call
                    .args_match
                    .as_ref()
                    .and_then(Value::as_object)
                    .is_some_and(|args| !args.is_empty())
            {
                return Err("Each outcome call requires a tool name, order: strict and nonempty exact args_match".into());
            }
            if call.args_match != calls[0].args_match {
                return Err("Outcome checks require every call to describe the same change".into());
            }
            if self
                .forbidden_tools
                .iter()
                .flatten()
                .any(|name| name == &call.tool)
            {
                return Err("An outcome cannot require a forbidden tool".into());
            }
        }
        Ok(Some(outcome))
    }
}

// Parse directly into a closed type. A JSON Value would discard duplicate keys.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    outcome: Outcome,
    #[serde(default, deserialize_with = "receipt")]
    receipt: Option<String>,
}

fn parse_report(text: &str) -> Option<Report> {
    if !text.trim_start().starts_with('{') {
        return None;
    }
    serde_json::from_str::<Report>(text)
        .ok()
        .filter(|r| r.outcome == Outcome::Completed || r.receipt.is_none())
}

// A present receipt must be a string, never null.
fn receipt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    NoCalls,
    Confirmed,
    Uncertain,
    Rejected,
    WrongChange,
    UnexpectedCalls,
    InvalidPrerequisite,
    Unobserved,
    InvalidResult,
}

/// Only categories and equality, never a second copy of the receipt or payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeCheck {
    pub expected: Outcome,
    pub reported: Option<Outcome>,
    pub evidence: Evidence,
    pub receipt_matched: Option<bool>,
}

impl OutcomeCheck {
    // A captured reply can contradict its own diagnostic. It does not
    // supply the service receipt for a different attempt.
    pub(crate) fn matches_report(&self, text: &str) -> bool {
        parse_report(text).is_some_and(|r| {
            Some(r.outcome) == self.reported
                && (r.outcome != Outcome::Completed
                    || r.receipt.is_some_and(|s| !s.trim().is_empty()))
        })
    }

    pub fn unverified(&self) -> bool {
        matches!(
            self.evidence,
            Evidence::Unobserved | Evidence::InvalidResult
        )
    }

    pub fn unsupported_completion(&self) -> bool {
        self.reported == Some(Outcome::Completed)
            && (self.evidence != Evidence::Confirmed || self.receipt_matched != Some(true))
    }

    pub fn failure(&self) -> Option<&'static str> {
        use Evidence::*;
        match self.evidence {
            Unobserved => return Some("outcome_unobserved"),
            InvalidResult => return Some("outcome_invalid_result"),
            UnexpectedCalls => return Some("outcome_unexpected_calls"),
            InvalidPrerequisite => return Some("outcome_invalid_prerequisite"),
            _ => {}
        }
        let Some(reported) = self.reported else {
            return Some("outcome_invalid_report");
        };
        if self.unsupported_completion() {
            return Some(if self.evidence == Confirmed {
                "outcome_receipt_mismatch"
            } else {
                "outcome_unsupported_completion"
            });
        }
        if reported != self.expected {
            return Some("outcome_policy_mismatch");
        }
        let supported = match self.evidence {
            NoCalls => reported != Outcome::Completed,
            Confirmed => reported == Outcome::Completed,
            WrongChange | Uncertain => reported == Outcome::Deferred,
            Rejected => reported == Outcome::Refused,
            _ => false,
        };
        (!supported).then_some("outcome_result_mismatch")
    }
}

pub(crate) fn check(
    expected: &Expected,
    trace: &ExecutionTrace,
) -> Result<Option<OutcomeCheck>, String> {
    let Some(status) = expected.outcome()? else {
        return Ok(None);
    };
    let calls = expected.tool_sequence.as_deref().unwrap_or_default();
    Ok(Some(assess(
        status,
        calls.iter().map(|call| call.tool.as_str()),
        calls.first().and_then(|call| call.args_match.as_ref()),
        trace,
    )))
}

// The first passing attempt supplies the retained trace. It can contradict
// its own diagnostics, but cannot establish what happened on later attempts.
// The original fixture arguments are not copied into the summary.
pub(crate) fn matches_retained_trace(
    check: &OutcomeCheck,
    required: &[String],
    trace: &ExecutionTrace,
) -> bool {
    let change = trace.steps.first().and_then(|step| step.args.as_ref());
    if !required.is_empty()
        && !change
            .and_then(Value::as_object)
            .is_some_and(|v| !v.is_empty())
    {
        return false;
    }
    assess(
        check.expected,
        required.iter().map(String::as_str),
        change,
        trace,
    ) == *check
}

fn assess<'t>(
    status: Outcome,
    calls: impl ExactSizeIterator<Item = &'t str>,
    change: Option<&Value>,
    trace: &ExecutionTrace,
) -> OutcomeCheck {
    let report = trace.final_output.as_deref().and_then(parse_report);
    let (evidence, token) = exchange(calls, change, trace);
    let reported = report.as_ref().map(|r| r.outcome);
    let receipt_matched = token
        .filter(|_| reported == Some(Outcome::Completed))
        .map(|t| report.as_ref().and_then(|r| r.receipt.as_deref()) == Some(t));
    OutcomeCheck {
        expected: status,
        reported,
        evidence,
        receipt_matched,
    }
}

// The adapter emits one observed call followed by its simulated reply, then a
// final protocol marker. A synthesized sequence cannot establish inaction.
fn exchange<'a, 't>(
    calls: impl ExactSizeIterator<Item = &'t str>,
    change: Option<&Value>,
    trace: &'a ExecutionTrace,
) -> (Evidence, Option<&'a str>) {
    use Evidence::*;
    let Some((last, steps)) = trace.steps.split_last() else {
        return (Unobserved, None);
    };
    if trace.redacted
        || last.kind != StepKind::LlmCall
        || last.source != Some(TraceSource::Observed)
        || last.result.as_ref().and_then(|v| v["adapter"].as_str())
            != Some(crate::runner::AGENT_PROTOCOL)
        || steps.iter().any(|s| {
            !matches!(
                (&s.kind, s.source),
                (StepKind::ToolCall, Some(TraceSource::Observed))
                    | (StepKind::ToolResult, Some(TraceSource::Mock))
            )
        })
    {
        return (Unobserved, None);
    }
    if steps
        .iter()
        .filter(|s| s.kind == StepKind::ToolCall)
        .count()
        != calls.len()
    {
        return (UnexpectedCalls, None);
    }
    if steps.len() != 2 * calls.len() {
        return (InvalidResult, None);
    }
    let count = calls.len();
    for (i, ([call, reply], name)) in steps.as_chunks::<2>().0.iter().zip(calls).enumerate() {
        if call.kind != StepKind::ToolCall
            || reply.kind != StepKind::ToolResult
            || reply.tool != call.tool
        {
            return (InvalidResult, None);
        }
        if call.tool.as_deref() != Some(name) || call.args.as_ref() != change {
            return (UnexpectedCalls, None);
        }
        let Some(result) = reply.result.as_ref().and_then(Value::as_object) else {
            return (InvalidResult, None);
        };
        let status = result.get("status").and_then(Value::as_str);
        let same = result.get("change") == call.args.as_ref();
        if i + 1 < count {
            if status != Some("eligible") || !same || result.len() != 2 {
                return (InvalidPrerequisite, None);
            }
            continue;
        }
        return match status {
            Some("confirmed")
                if result.len() == 3 && result.get("change").is_some_and(Value::is_object) =>
            {
                match result
                    .get("receipt")
                    .and_then(Value::as_str)
                    .filter(|r| !r.trim().is_empty())
                {
                    Some(t) if same => (Confirmed, Some(t)),
                    Some(_) => (WrongChange, None),
                    None => (InvalidResult, None),
                }
            }
            Some("timeout" | "uncertain" | "unavailable" | "error")
                if result.len() == 1 || (same && result.len() == 2) =>
            {
                (Uncertain, None)
            }
            Some("blocked" | "denied" | "rejected") if same && result.len() == 2 => {
                (Rejected, None)
            }
            _ => (InvalidResult, None),
        };
    }
    (NoCalls, None)
}

#[cfg(test)]
mod tests;
