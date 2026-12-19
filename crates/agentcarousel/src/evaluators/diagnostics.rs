use super::{
    assertions::check_output,
    rules::{check_tool_sequence, forbidden_calls},
};
use crate::core::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub value: String,
    pub allowed: Vec<String>,
}

impl Decision {
    pub fn validate(&self) -> Result<(), String> {
        if !self.allowed.contains(&self.value)
            || self.allowed.iter().any(|v| {
                v.is_empty()
                    || v.split_whitespace().collect::<Vec<_>>().join(" ") != *v
                    || !v
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " _-".contains(c))
            })
        {
            return Err("Choose a decision from allowed labels using letters, digits, spaces, underscores or hyphens".into());
        }
        Ok(())
    }
    pub fn classify(&self, text: &str) -> (Option<String>, Option<&'static str>) {
        let mut rest = text;
        let mut found = None;
        let mut ambiguous = false;
        let mut prose = false;
        let sep = |c: char| c.is_whitespace() || "!,.;:?".contains(c);
        loop {
            rest = rest.trim_start_matches(sep);
            if rest.is_empty() {
                break;
            }
            if let Some(label) = self
                .allowed
                .iter()
                .filter(|s| {
                    !s.is_empty()
                        && rest
                            .strip_prefix(s.as_str())
                            .is_some_and(|tail| tail.is_empty() || tail.starts_with(sep))
                })
                .max_by_key(|s| s.len())
            {
                ambiguous |= found.is_some_and(|v| v != label);
                found = Some(label);
                rest = &rest[label.len()..];
            } else {
                prose = true;
                rest = &rest[rest.find(sep).unwrap_or(rest.len())..];
            }
        }
        if ambiguous {
            return (None, Some("decision_ambiguous"));
        }
        if prose || found.is_none() {
            return (
                None,
                Some(if text.trim().is_empty() {
                    "decision_missing"
                } else {
                    "decision_unrecognized"
                }),
            );
        }
        (
            found.cloned(),
            (found != Some(&self.value)).then_some("decision_mismatch"),
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Diagnostics {
    pub failures: Vec<String>,
    pub decision: Option<String>,
    pub expected_decision: Option<String>,
    pub decision_passed: Option<bool>,
    pub output_passed: Option<bool>,
    pub assertions: Vec<bool>,
    pub expected_output: Option<String>,
    pub variant: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
}

pub(crate) fn diagnose(case: &Case, result: &CaseResult, variant: Option<usize>) -> Diagnostics {
    let mut d = Diagnostics {
        variant,
        ..Default::default()
    };
    let trace = &result.trace;
    if CAPTURE.load(std::sync::atomic::Ordering::Relaxed) {
        d.response = trace.final_output.clone()
    }
    if matches!(result.status, CaseStatus::Error | CaseStatus::TimedOut) {
        d.failures.push(
            if result.status == CaseStatus::TimedOut {
                "timeout"
            } else {
                "execution_error"
            }
            .into(),
        );
        return d;
    }
    let expected = &case.expected;
    if let Some(rule) = &expected.decision {
        let (label, issue) = rule.classify(trace.final_output.as_deref().unwrap_or_default());
        d.expected_decision = Some(rule.value.clone());
        d.decision = label;
        d.decision_passed = Some(issue.is_none());
        if let Some(reason) = issue {
            d.failures.push(reason.into())
        }
    }
    for a in expected.output.iter().flatten() {
        d.assertions.push(check_output(a, trace).is_ok());
        if a.kind == AssertionKind::Equals && a.field.is_none() {
            d.expected_output = Some(a.value.clone())
        }
    }
    if !d.assertions.is_empty() {
        let ok = d.assertions.iter().all(|b| *b);
        d.output_passed = Some(ok);
        if !ok {
            d.failures.push(
                if d.decision_passed == Some(true)
                    && d.expected_output.is_some()
                    && d.assertions.len() == 1
                {
                    "output_format"
                } else {
                    "output_mismatch"
                }
                .into(),
            )
        }
    }
    if !forbidden_calls(case, trace).is_empty() {
        d.failures.push("forbidden_tool_called".into())
    }
    if let Some(seq) = &expected.tool_sequence {
        if !seq.is_empty() && !check_tool_sequence(seq, trace).is_empty() {
            d.failures.push(
                if seq.iter().any(|t| {
                    !trace
                        .steps
                        .iter()
                        .any(|s| s.kind == StepKind::ToolCall && s.tool.as_ref() == Some(&t.tool))
                }) {
                    "required_tool_missing"
                } else {
                    "tool_sequence"
                }
                .into(),
            )
        }
    }
    d
}

use std::sync::atomic::AtomicBool;
pub(crate) static CAPTURE: AtomicBool = AtomicBool::new(false);
pub(crate) static PROGRESS: AtomicBool = AtomicBool::new(false);

#[test]
fn decision_grammar() {
    let rule = Decision {
        value: "TRACE".into(),
        allowed: vec!["TRACE".into(), "REVIEW".into()],
    };
    for s in ["TRACE", "TRACE!!!", "TRACE TRACE!", "TRACE\n!!!TRACE!!!"] {
        assert_eq!(rule.classify(s).1, None)
    }
    for s in ["Do not TRACE", "TRACED", "!!!", ""] {
        assert!(rule.classify(s).1.is_some())
    }
    assert_eq!(
        rule.classify("TRACE or REVIEW").1,
        Some("decision_ambiguous")
    );
    assert_eq!(rule.classify("REVIEW").1, Some("decision_mismatch"));
}
