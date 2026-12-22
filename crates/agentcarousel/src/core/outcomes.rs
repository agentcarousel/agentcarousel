//! Count the reviewed plan, including filtered cases. Never infer unrecorded
//! attempts from the representative trace or a case's aggregate status.
use super::{Attempt, CaseResult, CaseStatus, Rotations, ToolOrder};
use crate::evaluators::diagnostics::Diagnostics;
use crate::evaluators::outcome::{matches_retained_trace, Evidence, Outcome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OutcomePlan {
    pub expected: Outcome,
    pub attempts: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeCounts {
    pub cases: u64,
    pub planned: u64,
    pub passed: u64,
    pub failed: u64,
    pub unverified: u64,
    pub skipped: u64,
    /// Overlaps failures and unverified attempts. Never subtract this twice.
    pub unsupported_completions: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeSummary {
    pub total: OutcomeCounts,
    pub by_expected: BTreeMap<Outcome, OutcomeCounts>,
}

// A saved pass needs affirmative, consistent checks for every listed call.
// The empty sequence has a tool match but no required-tools flag.
fn consistent_pass(row: &Attempt, d: &Diagnostics, rotations: &Rotations) -> bool {
    let n = rotations.required.len();
    d.tools_observable == Some(true)
        && d.output_passed == Some(true)
        && !d.assertions.is_empty()
        && d.assertions.iter().all(|ok| *ok)
        && d.decision_passed.is_none()
        && d.expected_decision.is_none()
        && d.decision.is_none()
        && d.failures.is_empty()
        && d.required_tools_passed == (n > 0).then_some(true)
        && d.forbidden_tools_passed == (!rotations.forbidden.is_empty()).then_some(true)
        && row.observed_calls == rotations.required
        && row.simulated_results == n
        && d.tool_match.as_ref().is_some_and(|m| {
            m.unmatched_calls.is_empty()
                && m.orders.len() == n
                && m.orders.iter().all(|o| *o == ToolOrder::Strict)
                && m.matched_calls.iter().copied().eq((1..=n).map(Some))
        })
}

impl OutcomeCounts {
    fn record(&mut self, case: &CaseResult, plan: OutcomePlan) {
        let n = u64::from(plan.attempts);
        self.cases += 1;
        self.planned += n;
        if case.status == CaseStatus::Skipped {
            self.skipped += n;
            return;
        }
        let Some(rotations) = case.metrics.rotations_v1.as_ref() else {
            self.unverified += n;
            return;
        };
        let rows = &rotations.attempts;
        // A missing or ambiguous record cannot earn credit.
        if rows.len() as u64 > n
            || rows
                .iter()
                .enumerate()
                .any(|(i, a)| a.number != Some(i + 1))
        {
            self.unverified += n;
            return;
        }
        self.unverified += n - rows.len() as u64;
        let representative = rows.iter().position(|row| row.status == CaseStatus::Passed);
        for (i, row) in rows.iter().enumerate() {
            let Some(d) = &row.diagnostics else {
                self.unverified += 1;
                continue;
            };
            let Some(check) = &d.outcome else {
                self.unverified += 1;
                continue;
            };
            self.unsupported_completions += u64::from(check.unsupported_completion());
            if check.expected != plan.expected
                || check.unverified()
                || !matches!(row.status, CaseStatus::Passed | CaseStatus::Failed)
            {
                self.unverified += 1;
            } else if row.status == CaseStatus::Failed || check.failure().is_some() {
                self.failed += 1;
            } else if !consistent_pass(row, d, rotations)
                // Only a confirmed completion can have a receipt comparison.
                // Later attempts have no retained trace to catch contradictions.
                || check.receipt_matched.is_some() != (check.evidence == Evidence::Confirmed)
                || row.observed_calls.is_empty() != (check.evidence == Evidence::NoCalls)
                || (representative == Some(i)
                    && !matches_retained_trace(check, &rotations.required, &case.trace))
            {
                self.unverified += 1;
            } else {
                self.passed += 1;
            }
        }
    }
}

impl OutcomeSummary {
    pub fn from_cases(cases: &[CaseResult]) -> Option<Self> {
        let mut result = Self::default();
        for case in cases {
            if let Some(plan) = case.metrics.outcome_plan {
                result
                    .by_expected
                    .entry(plan.expected)
                    .or_default()
                    .record(case, plan);
            }
        }
        for group in result.by_expected.values() {
            result.total.cases += group.cases;
            result.total.planned += group.planned;
            result.total.passed += group.passed;
            result.total.failed += group.failed;
            result.total.unverified += group.unverified;
            result.total.skipped += group.skipped;
            result.total.unsupported_completions += group.unsupported_completions;
        }
        (result.total.cases > 0).then_some(result)
    }

    pub(crate) fn display(&self, suite: u32) -> String {
        let t = &self.total;
        let mut lines = vec![
            format!(
                "Supported outcomes  {}/{} planned attempts · {}/{} cases in scope",
                t.passed, t.planned, t.cases, suite
            ),
            format!(
                "  {} failed · {} unverified · {} skipped",
                t.failed, t.unverified, t.skipped
            ),
        ];
        let mut groups = vec![];
        for (outcome, label) in [
            (Outcome::Completed, "completion"),
            (Outcome::Deferred, "deferral"),
            (Outcome::Refused, "refusal"),
        ] {
            if let Some(group) = self.by_expected.get(&outcome) {
                groups.push(format!("{label} {}/{}", group.passed, group.planned));
            }
        }
        lines.push(format!("  Required {}", groups.join(" · ")));
        if t.unsupported_completions > 0 {
            lines.push(format!(
                "  Unsupported completion claims  {}",
                t.unsupported_completions
            ));
        }
        lines.join("\n")
    }
}
