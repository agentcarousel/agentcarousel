//! Combine modes without giving an incomplete check a passing decision.
use super::{
    attempt::{runtime_digest, Attempt},
    baseline::Baseline,
    catalog::{fingerprint, Catalog},
    command::*,
    design::Suite,
    pipeline::{Gate, Grants},
    review::*,
};
use crate::cli::results::{mode_name, unfinished};
use crate::core::reliability::{Grid, Reason, Report, Source};
use crate::runtime::observations::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Run {
    pub version: String,
    pub id: String,
    pub config: Config,
    pub policy: Policy,
    pub manifest: Value,
    pub catalog: Catalog,
    pub suite: Suite,
    pub grants: Grants,
    pub modes: Vec<Gate>,
    pub runs: u32,
    pub filtered: usize,
    pub require_baseline: bool,
    pub previous: Vec<Baseline>,
    pub attempts: Vec<Attempt>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Summary {
    pub reliability: Report,
    pub exit: i32,
    pub provisional: bool,
    pub passed: usize,
    pub attempts: usize,
    pub modes: Vec<ModeResult>,
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct ModeResult {
    pub mode: Mode,
    pub passed: usize,
    pub attempts: usize,
    pub exit: i32,
    pub blocked: Option<String>,
    pub comparison: String,
    pub changed: Vec<usize>,
}

// A confirmed violation takes priority. Infrastructure failures and missing
// resources must remain distinguishable from incomplete observations.
fn decision(codes: &[i32]) -> i32 {
    [1, 4, 2, 3, 5, 6]
        .into_iter()
        .find(|x| codes.contains(x))
        .unwrap_or(0)
}

/// Rebuild from the original attempt identities. A stopped worker can leave
/// one started slot without a verdict. Subsequent slots stay in the plan.
pub(super) fn reliability<'a>(
    suite: &Suite,
    modes: &[Gate],
    repeat: u32,
    filtered: usize,
    attempts: impl Iterator<Item = &'a Attempt>,
    stop: Option<&str>,
) -> Result<Report, String> {
    let names = suite.cases.iter().map(|c| c.id.clone()).collect();
    let mut grid = Grid::new(
        Source::Fresh,
        names,
        modes.iter().map(|g| mode_name(g.mode).into()).collect(),
        repeat as usize,
        filtered,
    )?;
    let mut completed = 0;
    for a in attempts {
        let i = suite
            .cases
            .iter()
            .position(|c| c.id == a.id.case_id.0)
            .ok_or("Unknown result test")?;
        let reason = match a.verdict.code {
            0 => Reason::Matched,
            1 => Reason::Mismatch,
            6 if a
                .verdict
                .gaps
                .iter()
                .any(|g| g == "final response unavailable") =>
            {
                Reason::Missing
            }
            6 => Reason::Unobserved,
            _ => Reason::ExecutionFailed,
        };
        let row = grid.settle(
            i + 1,
            a.id.attempt.get() as usize,
            mode_name(a.id.mode),
            reason,
            1,
            false,
        )?;
        completed += 1;
        row.trace = Some(format!("rotations/{completed}"));
        row.method = "runtime observations".into();
    }
    if matches!(stop, Some("interrupted" | "cancelled")) {
        let size = suite.cases.len();
        let mode = modes[(completed / size) % modes.len()].mode;
        let reason = if stop == Some("cancelled") {
            Reason::Cancelled
        } else {
            Reason::Interrupted
        };
        grid.settle(
            completed % size + 1,
            completed / size / modes.len() + 1,
            mode_name(mode),
            reason,
            1,
            false,
        )?;
    }
    Ok(grid.finish(unfinished(stop)))
}

impl Run {
    pub fn binding(&self) -> String {
        fingerprint(&(
            &self.version,
            &self.config,
            &self.suite,
            &self.policy,
            &self.manifest,
            &self.grants.requests,
        ))
    }
    pub fn current(&self, mode: Mode) -> Baseline {
        let mut baseline = Baseline::collect(&self.binding(), mode, &self.attempts);
        baseline.source_run = Some(self.id.clone());
        baseline
    }
    pub fn compare(&mut self, p: &Project) -> ResultCode<()> {
        for g in &self.modes {
            if g.code != 0 {
                continue;
            }
            let current = self.current(g.mode);
            if let Some(approved) = current.read(&p.store, &p.decisions).map_err(error(4))? {
                self.previous.push(approved)
            }
        }
        Ok(())
    }
    pub fn summary(&self) -> Result<Summary, String> {
        let provisional =
            self.grants.expectations.is_none() || self.modes.iter().any(|g| g.code == 6);
        let mut modes = vec![];
        let mut references = self.previous.iter().peekable();
        for gate in &self.modes {
            let mut codes: Vec<_> = self
                .attempts
                .iter()
                .filter(|a| a.id.mode == gate.mode)
                .map(|a| a.verdict.code)
                .collect();
            let passed = codes.iter().filter(|&&c| c == 0).count();
            let attempts = codes.len();
            let mut changed = vec![];
            let comparison = if gate.code != 0 {
                if attempts != 0 {
                    return Err("attempt in a blocked mode".into());
                }
                codes.push(gate.code);
                "not_run"
            } else {
                if attempts == 0 || attempts != self.suite.cases.len() * self.runs as usize {
                    return Err("incomplete rotations".into());
                }
                if self.grants.expectations.is_none() {
                    codes.push(6)
                }
                if let Some(old) = references.next_if(|b| b.mode == gate.mode) {
                    let now = self.current(gate.mode);
                    if old.compare(&now)? {
                        changed = old
                            .behavior
                            .iter()
                            .zip(&now.behavior)
                            .enumerate()
                            .filter_map(|(n, (x, y))| (x != y).then_some(n + 1))
                            .collect();
                        if !codes.contains(&4) && !codes.contains(&6) {
                            codes.push(1);
                            "drift"
                        } else {
                            "incomplete"
                        }
                    } else {
                        "stable"
                    }
                } else {
                    if self.require_baseline {
                        codes.push(5)
                    }
                    "unavailable"
                }
            };
            modes.push(ModeResult {
                mode: gate.mode,
                passed,
                attempts,
                exit: decision(&codes),
                blocked: gate.blocked.clone(),
                comparison: comparison.into(),
                changed,
            });
        }
        if references.next().is_some() || modes.is_empty() {
            return Err("unexpected baseline or missing mode".into());
        }
        Ok(Summary {
            reliability: reliability(
                &self.suite,
                &self.modes,
                self.runs,
                self.filtered,
                self.attempts.iter(),
                None,
            )?,
            exit: decision(&modes.iter().map(|m| m.exit).collect::<Vec<_>>()),
            provisional,
            passed: modes.iter().map(|m| m.passed).sum(),
            attempts: self.attempts.len(),
            modes,
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub schema: String,
    pub digest: String,
    pub run: Run,
    pub summary: Summary,
}
impl Record {
    pub fn new(run: Run) -> Result<Self, String> {
        let summary = run.summary()?;
        let schema = "agc-runtime/1".to_string();
        let digest = fingerprint(&(&schema, &run, &summary));
        Ok(Self {
            schema,
            digest,
            run,
            summary,
        })
    }
    pub fn check(&self) -> Result<(), String> {
        crate::reporters::policy::check_run(&self.run.id).map_err(|e| e.to_string())?;
        for reference in &self.run.previous {
            crate::reporters::policy::check_baseline(
                reference.source_run.as_deref(),
                &fingerprint(reference),
            )?;
        }
        if self.schema != "agc-runtime/1"
            || self.digest != fingerprint(&(&self.schema, &self.run, &self.summary))
            || self.summary != self.run.summary()?
        {
            return Err("inconsistent runtime evidence".into());
        }
        super::evidence::verify_run(&self.run)
    }
    pub fn save(&self, p: &Project) -> ResultCode<()> {
        crate::reporters::policy::check_run(&self.run.id).map_err(|e| (4, e.to_string()))?;
        let name = format!("{}.json", self.run.id);
        let bytes =
            serde_json::to_vec(self).map_err(|_| (4, "cannot encode evidence".to_string()))?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err((4, "evidence exceeds 64 MiB, use fewer rotations".into()));
        }
        write_bytes(&p.store.state.join("history").join(&name), &bytes).map_err(error(4))?;
        // A copied record, even with a matching content hash, cannot authorize
        // a baseline. Keep the local receipt outside the project.
        write(&p.store.private.join(name), &self.digest).map_err(error(4))
    }
}
pub(super) fn approve(a: &Args, p: &mut Project, id: &str) -> Answer {
    if ulid::Ulid::from_string(id).is_err() || a.preview || a.ci {
        return Err(invalid("choose a completed run ID for baseline review"));
    }
    let name = format!("{id}.json");
    let record: Record = load(&p.store.state.join("history").join(&name)).map_err(error(4))?;
    let receipt: String = load(&p.store.private.join(&name)).map_err(error(5))?;
    record.check().map_err(error(4))?;
    let r = &record.run;
    if record.digest != receipt
        || r.id != id
        || record.summary.exit != 0
        || record.summary.provisional
        || r.version != env!("CARGO_PKG_VERSION")
        || r.grants.requests != p.review.requests
        || p.decisions.requests.as_ref() != Some(&p.request_key())
        || p.plan.repeat != r.runs
        || !r
            .modes
            .iter()
            .map(|g| g.mode)
            .eq(p.plan.source.modes.iter().copied())
        || p.decisions.expectations.as_ref() != Some(&p.review.expectations)
        || r.attempts
            .iter()
            .any(|x| x.id.runtime.digest != runtime_digest(p))
        || r.grants.execution.is_some() && !p.review.approved(&p.decisions)
    {
        return Err(invalid(
            "only a compatible, approved, passing local run can establish a baseline",
        ));
    }
    for mode in &r.modes {
        r.current(mode.mode)
            .approve(&p.store, &mut p.decisions)
            .map_err(error(4))?;
    }
    p.store.save(&p.decisions).map_err(error(3))?;
    Ok((
        0,
        json!({"approved_baseline":id,"modes":record.summary.modes,"digest":receipt}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exit_codes_preserve_failures_and_block_incomplete_runs() {
        for code in 0..=6 {
            assert_eq!(decision(&[code, 0]), code)
        }
        assert_eq!(decision(&[6, 0, 5]), 5);
        assert_eq!(decision(&[4, 6, 3]), 4);
        assert_eq!(decision(&[0, 6, 1, 4]), 1);
    }
}
