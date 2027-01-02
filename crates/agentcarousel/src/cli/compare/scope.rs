//! Checked comparison of planned fixture observations. See docs/reference.md#compare-runs.
use crate::cli::view::{Layout, Mark};
use crate::core::{
    reliability::{Counts, Source, Test},
    Run,
};
use serde::Serialize;
use std::collections::BTreeMap;

/// Raw counts retain both plans. Only matched tests can support change claims.
/// Missing settings, incomplete observations and partial selections limit scope.
/// Never infer causation. Restore missing records or repeat the original plan.
#[derive(Debug, Serialize)]
pub(super) struct Scope {
    previous: Counts,
    latest: Counts,
    source: [Source; 2],
    target_versions: [Option<String>; 2],
    conditions: BTreeMap<&'static str, &'static str>,
    pub(super) matched: BTreeMap<String, [Test; 2]>,
    added: Vec<String>,
    additional_executions: usize,
    removed: Vec<String>,
    changed: Vec<String>,
    incomparable: Vec<String>,
    previous_inconsistent: Vec<String>,
    latest_inconsistent: Vec<String>,
    #[serde(skip)]
    pub(super) raw_pair: bool,
    pub(super) full: bool,
    execution_delta_pp: f64,
    perfect_delta_pp: f64,
}

fn index(tests: &[Test]) -> BTreeMap<&str, &Test> {
    tests.iter().map(|t| (t.name.as_str(), t)).collect()
}
fn inconsistent(tests: &[Test]) -> Vec<String> {
    tests
        .iter()
        .filter(|t| t.inconsistent)
        .map(|t| t.name.clone())
        .collect()
}
fn state(same: bool) -> &'static str {
    if same {
        "same"
    } else {
        "changed"
    }
}

impl Scope {
    pub(super) fn assess(a: &Run, b: &Run) -> Option<Self> {
        let (x, y) = a
            .summary
            .reliability
            .as_ref()
            .zip(b.summary.reliability.as_ref())?;
        let (l, r) = (a.subject.as_ref(), b.subject.as_ref());
        let settings = l
            .and_then(|s| s.conditions.as_ref())
            .zip(r.and_then(|s| s.conditions.as_ref()));
        let agents = [l, r].map(|s| s.and_then(|v| v.agent.as_ref()));
        let versions = agents.map(|s| s.and_then(|v| v.version.clone()));
        let mut factors = BTreeMap::new();
        let same_target = a.skill_or_agent == b.skill_or_agent
            && agents[0].map(|v| &v.id) == agents[1].map(|v| &v.id);
        factors.insert(
            "target",
            if !same_target
                || l.map(|s| (&s.agent, &s.system_prompt, &s.agent_adapter))
                    != r.map(|s| (&s.agent, &s.system_prompt, &s.agent_adapter))
                || a.summary.integration != b.summary.integration
            {
                "changed"
            } else if versions[0].is_none()
                && l.is_none_or(|s| s.system_prompt.is_none() && s.agent_adapter.is_none())
            {
                "unknown"
            } else {
                "same"
            },
        );
        factors.insert(
            "suite",
            state(
                (
                    l.map(|s| &s.fixture_files),
                    &a.fixture_bundle_id,
                    &a.fixture_bundle_version,
                ) == (
                    r.map(|s| &s.fixture_files),
                    &b.fixture_bundle_id,
                    &b.fixture_bundle_version,
                ),
            ),
        );
        factors.insert(
            "mode",
            state(
                x.modes.keys().eq(y.modes.keys())
                    && a.runner_offline == b.runner_offline
                    && l.map(|s| &s.generation_mode) == r.map(|s| &s.generation_mode),
            ),
        );
        factors.insert("origin", state(x.source == y.source));
        factors.insert(
            "repetitions",
            state(x.tests[0].planned == y.tests[0].planned),
        );
        factors.insert(
            "judge",
            state(
                a.summary.judge_model == b.summary.judge_model
                    && l.map(|s| &s.judge) == r.map(|s| &s.judge),
            ),
        );
        // Run summaries preserve declarations only. Optional calls can be
        // absent or partial and cannot prove the revision for a whole run.
        let fixture = x.source == Source::Fixture && y.source == Source::Fixture;
        let declared = match (&a.summary.generator_model, &b.summary.generator_model) {
            (Some(p), Some(q))
                if [p, q]
                    .iter()
                    .all(|v| !v.trim().is_empty() && v.trim() != "unknown") =>
            {
                state(p == q)
            }
            _ => "unknown",
        };
        factors.insert("model_name", declared);
        factors.insert("model", if fixture { "not_applicable" } else { "unknown" });
        factors.insert(
            "grant",
            settings.map_or("unknown", |(p, q)| {
                state(
                    p.grant == q.grant
                        && agents[0].map(|v| &v.tools) == agents[1].map(|v| &v.tools),
                )
            }),
        );
        factors.insert(
            "evaluator",
            settings.map_or("unknown", |(p, q)| {
                state(
                    p.evaluator == q.evaluator
                        && a.agentcarousel_version == b.agentcarousel_version
                        && l.map(|s| &s.golden_files) == r.map(|s| &s.golden_files),
                )
            }),
        );
        factors.insert(
            "generation",
            settings.map_or("unknown", |(p, q)| {
                state(p.generation == q.generation && a.runner_mock_strict == b.runner_mock_strict)
            }),
        );
        let compatible = same_target
            && factors.iter().all(|(k, v)| {
                matches!(*k, "suite" | "target" | "model")
                    || (*k == "model_name"
                        && a.summary.generator_model == b.summary.generator_model)
                    || matches!(*v, "same" | "not_applicable")
            });
        let (old, new) = (index(&x.tests), index(&y.tests));
        let mut raw_pair = false;
        let mut matched = BTreeMap::new();
        let (mut added, mut changed, mut incomparable) = (vec![], vec![], vec![]);
        let mut additional_executions = 0;
        let mut revisions = [None; 3];
        for t in &y.tests {
            let id = &t.name;
            let Some(prev) = old.get(id.as_str()) else {
                added.push(id.clone());
                additional_executions += t.planned;
                continue;
            };
            let pair = settings.and_then(|(p, q)| p.tests.get(id).zip(q.tests.get(id)));
            let complete = |t: &Test| t.passed + t.failed == t.planned;
            for i in 0..3 {
                if let Some((p, q)) = pair {
                    revisions[i] = Some(revisions[i].unwrap_or(true) && p[i] == q[i]);
                }
            }
            if pair.is_some_and(|(p, q)| p != q) {
                changed.push(id.clone())
            } else if !compatible || pair.is_none() || !complete(t) || !complete(prev) {
                incomparable.push(id.clone())
            } else {
                // Automatic history selection still offers a descriptive
                // pair when only the serving revision lacks evidence.
                raw_pair = true;
                if fixture {
                    matched.insert(id.clone(), [(*prev).clone(), t.clone()]);
                } else {
                    incomparable.push(id.clone());
                }
            }
        }
        for (k, v) in ["inputs", "rubric", "seeds"].into_iter().zip(revisions) {
            factors.insert(k, v.map_or("unknown", state));
        }
        let removed = x
            .tests
            .iter()
            .filter(|t| !new.contains_key(t.name.as_str()))
            .map(|t| t.name.clone())
            .collect();
        let (p, q) = (&x.counts, &y.counts);
        let full = a.id != b.id
            && matched.len() == old.len()
            && matched.len() == new.len()
            && p.filtered == 0
            && q.filtered == 0
            && factors["suite"] == "same"
            && x.tests
                .iter()
                .map(|t| &t.name)
                .eq(y.tests.iter().map(|t| &t.name));
        Some(Self {
            previous: p.clone(),
            latest: q.clone(),
            source: [x.source, y.source],
            target_versions: versions,
            conditions: factors,
            matched,
            added,
            additional_executions,
            removed,
            changed,
            incomparable,
            previous_inconsistent: inconsistent(&x.tests),
            latest_inconsistent: inconsistent(&y.tests),
            raw_pair,
            full,
            execution_delta_pp: 100.
                * super::fraction_delta((p.passed, p.planned), (q.passed, q.planned)),
            perfect_delta_pp: 100.
                * super::fraction_delta((p.perfect, p.selected), (q.perfect, q.selected)),
        })
    }

    /// A changed evaluator or observation population invalidates even a
    /// raw gate. A different sample size still admits a descriptive rate.
    pub(super) fn incompatible(&self) -> bool {
        [
            "origin",
            "mode",
            "judge",
            "evaluator",
            "grant",
            "model_name",
            "generation",
        ]
        .iter()
        .any(|k| self.conditions[k] == "changed")
            || (!self.changed.is_empty() && !self.raw_pair)
    }

    pub(super) fn print(&self, result: &super::CompareResult) {
        let ui = Layout::stdout();
        let rate = |a: usize, b: usize| ui.rate(a as u64, b as u64);
        println!(
            "{}",
            ui.heading(result.skill_or_agent.as_deref().unwrap_or("Compare"))
        );
        let short = |s: &str| s.chars().take(8).collect::<String>();
        let arrow = if ui.ascii { "->" } else { "→" };
        println!(
            "{}",
            ui.identifier(&format!(
                "{} {arrow} {}",
                short(&result.baseline_run_id),
                short(&result.current_run_id)
            ))
        );
        if self.matched.is_empty() {
            println!(
                "{}",
                ui.status(Mark::Review, "No comparable cases in the checked plans.")
            )
        }
        for (label, value) in [
            ("Previous", &result.baseline_run_id),
            ("Latest", &result.current_run_id),
        ] {
            println!("{}", ui.identifier_field(label, value))
        }
        let (p, q) = (&self.previous, &self.latest);
        for (label, old, new, delta) in [
            (
                "Executions passed",
                rate(p.passed, p.planned),
                rate(q.passed, q.planned),
                self.execution_delta_pp,
            ),
            (
                "Tests passing every repetition",
                rate(p.perfect, p.selected),
                rate(q.perfect, q.selected),
                self.perfect_delta_pp,
            ),
        ] {
            println!(
                "{}",
                ui.field(label, &format!("{new} ({delta:+.1} pp)"), Some(&old))
            )
        }
        for (label, a, b) in [
            ("Critical failures", p.critical, q.critical),
            ("Missing evidence", p.missing, q.missing),
        ] {
            println!(
                "{}",
                ui.field(
                    label,
                    &format!("{b} ({:+})", b as i64 - a as i64),
                    Some(&a.to_string())
                )
            )
        }
        if self.source != [Source::Fixture; 2] {
            println!("{}", ui.status(Mark::Warn, super::UNKNOWN_REVISION));
        }
        if !self.full {
            println!(
                "{}",
                ui.status(
                    Mark::Warn,
                    "Comparison limited. Review the original full runs."
                )
            )
        }
        println!(
            "{}",
            ui.field(
                "Comparable tests",
                &rate(self.matched.len(), q.selected),
                None
            )
        );
        println!(
            "{}",
            ui.field(
                "Review needed",
                &rate(q.selected - self.matched.len(), q.selected),
                None
            )
        );
        if !self.added.is_empty() {
            println!(
                "{}",
                ui.detail_field(
                    "New coverage",
                    &format!(
                        "{} additional tests, {} additional executions",
                        self.added.len(),
                        self.additional_executions
                    )
                )
            )
        }
        for (label, rows) in [
            ("Added", &self.added),
            ("Removed", &self.removed),
            ("Changed", &self.changed),
            ("Incomparable", &self.incomparable),
            ("Previously inconsistent", &self.previous_inconsistent),
            ("Inconsistent", &self.latest_inconsistent),
        ] {
            for id in rows {
                println!("{}", ui.identifier_field(label, id))
            }
        }
        for c in &result.cases {
            let Some([old, new]) = self.matched.get(&c.case_id) else {
                if c.regression {
                    println!(
                        "{}",
                        ui.status(Mark::Warn, &format!("Raw gate failed for {}", c.case_id))
                    )
                }
                continue;
            };
            if c.behavior_change.is_none() && !c.regression && c.delta.is_none_or(|d| d == 0.) {
                continue;
            }
            let (mark, label) = if c.regression {
                (Mark::Fail, "Regression")
            } else if new.passed > old.passed
                || new.passed == old.passed && c.delta.is_some_and(|d| d > 0.)
            {
                (Mark::Pass, "Improved")
            } else {
                (Mark::Review, "Changed")
            };
            println!("{}", ui.status(mark, &format!("{label} {}", c.case_id)));
            println!(
                "{}",
                ui.field(
                    "Passed",
                    &rate(new.passed, new.planned),
                    Some(&rate(old.passed, old.planned))
                )
            );
            if let Some(change) = &c.behavior_change {
                if change.starts_with("newly inconsistent") && !ui.ascii {
                    println!("{}", ui.metadata(change))
                }
            }
        }
        if let [Some(a), Some(b)] = &self.target_versions {
            println!(
                "{}",
                ui.identifier_field("Target versions", &format!("{a} to {b}"))
            )
        }
        for kind in ["same", "changed", "unknown"] {
            let names = self
                .conditions
                .iter()
                .filter_map(|(k, v)| (*v == kind).then_some(*k))
                .collect::<Vec<_>>();
            if !names.is_empty() {
                println!("{}", ui.detail_field(kind, &names.join(", ")))
            }
        }
        println!(
            "{}",
            ui.detail_field(
                "Evidence",
                &format!(
                    "{:?} to {:?}. Differences do not establish cause.",
                    self.source[0], self.source[1]
                )
            )
        );
        if self.incompatible() || result.comparable_cases == 0 {
            println!(
                "{}",
                ui.status(Mark::Review, "Exit 2. Repeat the original plan.")
            )
        } else if result.regression {
            println!(
                "{}",
                ui.field(
                    "Raw pass rate change",
                    &format!("{:+.1} pp", 100. * result.pass_rate_delta),
                    None
                )
            );
            println!(
                "{}",
                ui.status(Mark::Fail, "Exit 1. Regression gate failed")
            )
        } else if self.full {
            println!("{}", ui.status(Mark::Pass, "0 regressions above threshold"))
        } else {
            println!("{}", ui.command("agc history"))
        }
    }
}
