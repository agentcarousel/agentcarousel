//! Count expected usage records separately for each role. Cache hits add no judge record.
use super::{CaseResult, CaseStatus, RunSummary};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct UsageV1 {
    pub generator: RoleUsage,
    pub judge: RoleUsage,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct RoleUsage {
    pub expected: u64,
    pub input: TokenCoverage,
    pub output: TokenCoverage,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct TokenCoverage {
    pub observed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

impl TokenCoverage {
    fn merge(&mut self, previous: u64, next: Self) {
        self.total = if previous == 0 {
            next.total
        } else {
            self.total
                .zip(next.total)
                .and_then(|(a, b)| a.checked_add(b))
        };
        self.observed += next.observed;
    }

    pub(crate) fn mean(self) -> Option<u64> {
        self.total?.checked_div(self.observed)
    }
}

impl RoleUsage {
    fn single(input: Option<u64>, output: Option<u64>) -> Self {
        let field = |total: Option<u64>| TokenCoverage {
            observed: u64::from(total.is_some()),
            total,
        };
        Self {
            expected: 1,
            input: field(input),
            output: field(output),
        }
    }

    fn merge(&mut self, next: Self) {
        if next.expected == 0 {
            return;
        }
        self.input.merge(self.expected, next.input);
        self.output.merge(self.expected, next.output);
        self.expected += next.expected;
    }

    pub(crate) fn combined(self) -> Option<u64> {
        self.input.total?.checked_add(self.output.total?)
    }

    fn valid(self) -> bool {
        [self.input, self.output].iter().all(|f| {
            f.observed <= self.expected
                && (f.total.is_none() || (f.observed > 0 && f.observed == self.expected))
        })
    }
}

impl UsageV1 {
    pub(crate) fn collect_usage(rows: &[CaseResult]) -> Self {
        let mut usage = Self::default();
        for row in rows.iter().filter(|r| r.status != CaseStatus::Skipped) {
            let m = &row.metrics;
            // Aggregated cases carry original sums. The scalar metrics are rounded means.
            if let Some(case) = m.usage_v1 {
                usage.generator.merge(case.generator);
                usage.judge.merge(case.judge);
            } else {
                usage
                    .generator
                    .merge(RoleUsage::single(m.tokens_in, m.tokens_out));
                if m.judge_attempted || m.judge_tokens_in.is_some() || m.judge_tokens_out.is_some()
                {
                    usage
                        .judge
                        .merge(RoleUsage::single(m.judge_tokens_in, m.judge_tokens_out));
                }
            }
        }
        usage
    }

    pub(crate) fn combined(self) -> Option<u64> {
        let generator = self.generator.combined()?;
        if self.judge.expected == 0 {
            Some(generator)
        } else {
            generator.checked_add(self.judge.combined()?)
        }
    }
}

// Let serde derive the wire format, then enforce the version boundary on every typed read.
impl Serialize for RunSummary {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RunSummary::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RunSummary {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut s = RunSummary::deserialize(deserializer)?;
        let usage = s.usage_v1.unwrap_or_default();
        if !usage.generator.valid() || !usage.judge.valid() {
            return Err(serde::de::Error::custom("inconsistent token coverage"));
        }
        // Legacy totals could be sums of truncated means or synthetic zeros.
        s.tokens_in = usage.generator.input.total;
        s.tokens_out = usage.generator.output.total;
        s.judge_tokens_in = usage.judge.input.total;
        s.judge_tokens_out = usage.judge.output.total;
        s.mean_tokens_per_judged_case = usage
            .generator
            .combined()
            .and_then(|v| v.checked_div(u64::from(s.total.saturating_sub(s.skipped))));
        if usage.generator.combined().is_none() {
            s.gen_cost_usd = None;
        }
        if usage.judge.combined().is_none() {
            s.judge_cost_usd = None;
        }
        if usage
            .complete_cost(s.gen_cost_usd, s.judge_cost_usd)
            .is_none()
        {
            s.total_cost_usd = None;
        }
        Ok(s)
    }
}

impl UsageV1 {
    pub(crate) fn complete_cost(self, generator: Option<f64>, judge: Option<f64>) -> Option<f64> {
        self.generator.combined()?;
        if self.judge.expected == 0 {
            generator
        } else {
            self.judge.combined()?;
            Some(generator? + judge?)
        }
    }
}
