//! One immutable projection per selection and source. See docs/reference.md#compare-runs.
use serde::{Deserialize, Serialize};

/// Counts in executions except selected, perfect, inconsistent and filtered
/// (tests), attempts and retries (worker attempts). Missing and critical overlap
/// inconclusive and failed respectively. Empty selections have no rate.
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Counts {
    pub planned: usize,
    pub completed: usize,
    pub passed: usize,
    pub failed: usize,
    pub inconclusive: usize,
    pub review: usize,
    pub error: usize,
    pub missing: usize,
    pub critical: usize,
    pub pending: usize,
    pub skipped: usize,
    pub cancelled: usize,
    pub interrupted: usize,
    pub attempts: usize,
    pub retries: usize,
    pub selected: usize,
    pub perfect: usize,
    pub inconsistent: usize,
    pub filtered: usize,
}

/// Only a matched observation earns credit. Missing output, unknown action
/// evidence and work never scored remain distinct from an observed mismatch.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Matched,
    Mismatch,
    Missing,
    Unobserved,
    ReviewRequired,
    ExecutionFailed,
    Pending,
    Skipped,
    Interrupted,
    Cancelled,
}

/// One population. Never pool recordings, local fixtures and fresh executions.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Fresh,
    Recorded,
    Fixture,
}

/// Original settlement or unfinished slot. Coordinates start at one. The
/// enclosing report supplies the source. Trace is a local ordinal reference,
/// never a URL or access grant. No evidence text is copied from the target.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Execution {
    pub position: usize,
    pub repetition: usize,
    pub mode: String,
    pub reason: Reason,
    pub attempts: usize,
    pub critical: bool,
    pub trace: Option<String>,
    pub method: String,
    pub origin: String,
    pub expected: String,
    pub actual: Option<String>,
    pub message: String,
}

/// Ordered per-test counts across modes. Inconsistency requires a pass and
/// failure within at least one mode. Names are display data only.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Test {
    pub name: String,
    pub passed: usize,
    pub planned: usize,
    pub inconsistent: bool,
    pub failed: usize,
}

/// Derived display facts for one run. Never use a deserialized projection as
/// evidence, authority, or a substitute for verifying the original.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub source: Source,
    #[serde(flatten)]
    pub counts: Counts,
    pub modes: std::collections::BTreeMap<String, Counts>,
    pub tests: Vec<Test>,
    pub executions: Vec<Execution>,
}

/// Fixed selection, positive repeat and distinct modes from a validated plan.
/// A second settlement or invalid coordinate rejects the projection.
pub(crate) struct Grid {
    source: Source,
    names: Vec<String>,
    modes: Vec<String>,
    repeat: usize,
    filtered: usize,
    slots: Vec<Option<Execution>>,
}
impl Grid {
    pub(crate) fn new(
        source: Source,
        names: Vec<String>,
        modes: Vec<String>,
        repeat: usize,
        filtered: usize,
    ) -> Result<Self, String> {
        let len = names
            .len()
            .checked_mul(repeat)
            .and_then(|n| n.checked_mul(modes.len()));
        if repeat == 0
            || modes.is_empty()
            || modes
                .iter()
                .enumerate()
                .any(|(i, m)| m.is_empty() || modes[..i].contains(m))
            || len.is_none_or(|n| n > super::domain::MAX_TRIALS)
        {
            return Err("Invalid result plan".into());
        }
        Ok(Self {
            source,
            names,
            modes,
            repeat,
            filtered,
            slots: vec![None; len.unwrap()],
        })
    }

    pub(crate) fn settle(
        &mut self,
        position: usize,
        repetition: usize,
        mode: &str,
        reason: Reason,
        attempts: usize,
        critical: bool,
    ) -> Result<&mut Execution, String> {
        let m = self
            .modes
            .iter()
            .position(|s| s == mode)
            .ok_or("Unknown result mode")?;
        if !(1..=self.names.len()).contains(&position)
            || !(1..=self.repeat).contains(&repetition)
            || attempts > super::domain::MAX_TRIALS
            || (attempts == 0 && reason.scored())
        {
            return Err("Invalid result coordinates or attempt count".into());
        }
        let index = ((position - 1) * self.repeat + repetition - 1) * self.modes.len() + m;
        if self.slots[index].is_some() {
            return Err("Duplicate settlement".into());
        }
        let (message, actual) = reason.description();
        Ok(self.slots[index].insert(Execution {
            position,
            repetition,
            mode: mode.into(),
            reason,
            attempts,
            critical: critical && reason == Reason::Mismatch,
            trace: None,
            method: "test assertions".into(),
            origin: if actual.is_some() {
                match self.source {
                    Source::Fresh => "observed",
                    Source::Recorded => "recorded",
                    Source::Fixture => "simulated",
                }
            } else {
                "unavailable"
            }
            .into(),
            expected: "All required assertions pass".into(),
            actual: actual.map(String::from),
            message: message.into(),
        }))
    }

    pub(crate) fn finish(mut self, remaining: Reason) -> Report {
        assert!(!remaining.scored());
        let width = self.modes.len();
        for i in 0..self.slots.len() {
            if self.slots[i].is_none() {
                let mode = self.modes[i % width].clone();
                self.settle(
                    i / width / self.repeat + 1,
                    i / width % self.repeat + 1,
                    &mode,
                    remaining,
                    0,
                    false,
                )
                .unwrap();
            }
        }
        let executions: Vec<_> = self.slots.into_iter().flatten().collect();
        let empty = Counts {
            selected: self.names.len(),
            filtered: self.filtered,
            ..Default::default()
        };
        let mut counts = empty.clone();
        let mut modes: std::collections::BTreeMap<_, _> = self
            .modes
            .iter()
            .map(|m| (m.clone(), empty.clone()))
            .collect();
        let mut tests = Vec::new();
        for (name, rows) in self
            .names
            .into_iter()
            .zip(executions.chunks(width * self.repeat))
        {
            let mut test = Test {
                name,
                passed: 0,
                planned: rows.len(),
                inconsistent: false,
                failed: 0,
            };
            for (m, mode) in self.modes.iter().enumerate() {
                let c = modes.get_mut(mode).unwrap();
                let (p, f) = (c.passed, c.failed);
                for row in rows.iter().skip(m).step_by(width) {
                    counts.add(row);
                    c.add(row);
                }
                let mixed = c.passed > p && c.failed > f;
                c.inconsistent += usize::from(mixed);
                c.perfect += usize::from(c.passed - p == self.repeat);
                test.inconsistent |= mixed;
                test.passed += c.passed - p;
                test.failed += c.failed - f;
            }
            counts.perfect += usize::from(test.passed == test.planned);
            counts.inconsistent += usize::from(test.inconsistent);
            tests.push(test);
        }
        Report {
            source: self.source,
            counts,
            modes,
            tests,
            executions,
        }
    }
}

impl Reason {
    fn scored(self) -> bool {
        !matches!(
            self,
            Self::Pending | Self::Interrupted | Self::Skipped | Self::Cancelled
        )
    }
    fn description(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Matched => ("All required checks passed.", Some("Matched")),
            Self::Mismatch => ("At least one check failed.", Some("Mismatch")),
            Self::Missing => ("No output was captured.", None),
            Self::Unobserved => ("Required observations were unavailable.", None),
            Self::ReviewRequired => ("An authorized assessment is required.", None),
            Self::ExecutionFailed => ("Execution failed. Check the runtime.", None),
            Self::Pending => ("Awaiting settlement.", None),
            Self::Skipped => ("Skipped after planning.", None),
            Self::Interrupted => ("Execution was interrupted.", None),
            Self::Cancelled => ("Run cancelled.", None),
        }
    }
}
impl Counts {
    fn add(&mut self, row: &Execution) {
        self.planned += 1;
        self.completed += usize::from(row.reason.scored());
        self.attempts += row.attempts;
        self.retries += row.attempts.saturating_sub(1);
        self.critical += usize::from(row.critical);
        match row.reason {
            Reason::Matched => self.passed += 1,
            Reason::Mismatch => self.failed += 1,
            Reason::Missing | Reason::Unobserved => {
                self.inconclusive += 1;
                self.missing += 1
            }
            Reason::ReviewRequired => self.review += 1,
            Reason::ExecutionFailed => self.error += 1,
            Reason::Skipped => self.skipped += 1,
            Reason::Pending => self.pending += 1,
            Reason::Cancelled => self.cancelled += 1,
            Reason::Interrupted => self.interrupted += 1,
        }
    }
    /// Explicit severity policy can waive observed failures only.
    pub(crate) fn exit(&self, waive: bool) -> i32 {
        if self.error > 0 {
            4
        } else if self.failed > 0 && !waive {
            1
        } else if self.planned == 0 || self.passed + self.failed != self.planned {
            6
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Grid, Reason::*, Source};

    fn grid(n: usize, repeat: usize, modes: &[&str]) -> Grid {
        Grid::new(
            Source::Fresh,
            (1..=n).map(|i| format!("Test {i}")).collect(),
            modes.iter().map(|m| m.to_string()).collect(),
            repeat,
            2,
        )
        .unwrap()
    }

    #[test]
    fn fixed_denominators() {
        for (tests, exception, passed, perfect, inconsistent, missing, exit) in [
            (12, Mismatch, 59, 11, 1, 0, 1),
            (16, Missing, 79, 15, 0, 1, 6),
            (16, Matched, 80, 16, 0, 0, 0),
            (16, Unobserved, 79, 15, 0, 1, 6),
            (12, ReviewRequired, 59, 11, 0, 0, 6),
            (12, ExecutionFailed, 59, 11, 0, 0, 4),
            (0, Matched, 0, 0, 0, 0, 6),
        ] {
            let mut g = grid(tests, 5, &["session"]);
            for i in 1..=tests {
                for n in 1..=5 {
                    let special = (i, n) == (1, 3);
                    let attempts = if special && exception == Matched {
                        2
                    } else {
                        1
                    };
                    g.settle(
                        i,
                        n,
                        "session",
                        if special { exception } else { Matched },
                        attempts,
                        false,
                    )
                    .unwrap();
                }
            }
            let report = g.finish(Pending);
            let c = &report.counts;
            assert_eq!(
                (c.planned, c.completed, c.selected, c.filtered),
                (tests * 5, tests * 5, tests, 2)
            );
            assert_eq!(
                (
                    c.passed,
                    c.perfect,
                    c.inconsistent,
                    c.missing,
                    c.exit(false)
                ),
                (passed, perfect, inconsistent, missing, exit)
            );
            if tests == 16 && exception == Matched {
                assert_eq!((c.attempts, c.retries), (81, 1))
            }
            assert_eq!(report.modes["session"], *c);
        }
    }

    #[test]
    fn settlement_and_modes() {
        let mut g = grid(1, 3, &["a"]);
        for n in 1..=3 {
            g.settle(1, n, "a", Matched, if n == 2 { 2 } else { 1 }, false)
                .unwrap();
        }
        assert!(g.settle(1, 2, "a", Mismatch, 3, true).is_err());
        assert!(g.settle(1, 4, "a", Matched, 1, false).is_err());
        assert!(g.settle(1, 1, "b", Matched, 1, false).is_err());
        let c = g.finish(Pending).counts;
        assert_eq!((c.planned, c.passed, c.attempts, c.retries), (3, 3, 4, 1));
        let mut g = grid(1, 2, &["a", "b"]);
        for n in 1..=2 {
            g.settle(1, n, "a", Matched, 1, false).unwrap();
            g.settle(1, n, "b", Mismatch, 1, true).unwrap();
        }
        let r = g.finish(Pending);
        assert_eq!(r.modes["a"].perfect, 1);
        assert_eq!(r.modes["b"].failed, 2);
        let c = r.counts;
        assert_eq!(
            (c.planned, c.passed, c.perfect, c.inconsistent, c.critical),
            (4, 2, 0, 0, 2)
        );
    }

    #[test]
    fn partial_work() {
        let mut g = grid(1, 5, &["a"]);
        for (i, reason) in [Matched, Matched, Interrupted, Skipped]
            .into_iter()
            .enumerate()
        {
            g.settle(1, i + 1, "a", reason, usize::from(reason != Skipped), false)
                .unwrap();
        }
        let c = g.finish(Pending).counts;
        assert_eq!(
            (
                c.completed,
                c.passed,
                c.attempts,
                c.interrupted,
                c.skipped,
                c.pending,
                c.exit(true)
            ),
            (2, 2, 3, 1, 1, 1, 6)
        );
        let mut g = grid(1, 5, &["a"]);
        g.settle(1, 1, "a", Matched, 1, false).unwrap();
        g.settle(1, 2, "a", Matched, 1, false).unwrap();
        g.settle(1, 3, "a", Cancelled, 1, false).unwrap();
        let c = g.finish(Cancelled).counts;
        assert_eq!(
            (c.planned, c.completed, c.cancelled, c.attempts),
            (5, 2, 3, 3)
        );
    }
}
