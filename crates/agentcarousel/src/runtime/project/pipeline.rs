//! Run only the approved parts of a project. Preserve incomplete evaluations.
use super::{
    attempt::{Attempt, Runner},
    command::*,
    review::*,
    run::{Record, Run},
};
use crate::cli::planning::Step;
use crate::runtime::observations::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::num::NonZeroU32;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Gate {
    pub mode: Mode,
    pub blocked: Option<String>,
    pub code: i32,
}
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Grants {
    pub requests: String,
    pub destination: String,
    pub bindings: Vec<String>,
    pub expectations: Option<String>,
    pub execution: Option<String>,
    pub external: bool,
}
impl Grants {
    fn current(a: &Args, p: &Project) -> Option<Self> {
        let d = &p.decisions;
        let r = &p.review;
        if d.requests.as_ref() != Some(&p.request_key())
            || d.expectations.as_ref() != Some(&r.expectations)
            || !p.current()
        {
            return None;
        }
        Some(Self {
            requests: r.requests.clone(),
            destination: super::catalog::fingerprint(&(&a.endpoint, a.agent_endpoint.as_deref())),
            bindings: if r.approved(d) {
                r.bindings.clone()
            } else {
                vec![]
            },
            expectations: d.expectations.clone().filter(|e| *e == r.expectations),
            execution: r.execution.clone().filter(|_| r.approved(d)),
            external: a.agent_endpoint.is_some(),
        })
    }

    pub fn gate(&self, mode: Mode, kind: &Kind, has_plan: bool) -> Gate {
        let controlled = mode == Mode::Real || (*kind != Kind::Builtin && !self.external);
        let (code, why) = if mode == Mode::Real && self.external {
            (3, "a host service cannot run in real mode")
        } else if controlled && !has_plan {
            (
                3,
                "check Docker platform, pinned image, entry point and approved files",
            )
        } else if controlled && self.execution.is_none() {
            (6, "execution permission required")
        } else {
            (0, "")
        };
        Gate {
            mode,
            code,
            blocked: (code != 0).then(|| why.to_string()),
        }
    }
}
pub(super) fn modes(name: &str) -> Vec<Mode> {
    use Mode::*;
    match name {
        "instructions" => vec![Instructions],
        "simulated" => vec![Simulated],
        "real" => vec![Real],
        "all" => vec![Instructions, Simulated, Real],
        _ => vec![],
    }
}
fn pending(p: &Project, gates: &[Gate], reviewed: bool, requests: bool) -> ResultCode<Value> {
    let value = json!({"next":"review --preview","expectations_pending":!reviewed,
        "requests_pending":!requests,"modes":gates,"suite":p.review.expectations});
    write(&p.store.state.join("pending.json"), &value).map_err(error(3))?;
    Ok(value)
}

/// For a selected plan, refuse stale or missing approval before dispatch.
/// Return exit 6, review_required, reason, message, planned execution count,
/// started=0 and next. Include review for suite_changed, approval_missing or
/// plan_changed, modes for permission_required. Review the current selection
/// and retry. See directory_review for matching and changed suites.
pub(super) async fn evaluate(a: &Args, p: &Project) -> Answer {
    let Some(grants) = Grants::current(a, p) else {
        let (reason, message) = match &p.decisions.expectations {
            Some(previous) if previous != &p.review.expectations => {
                ("suite_changed", "The suite changed after approval.")
            }
            None => ("approval_missing", "Review the suite before starting."),
            _ => (
                "plan_changed",
                "Review the current requests and execution plan.",
            ),
        };
        let progress = pending(
            p,
            &[],
            p.decisions.expectations.as_ref() == Some(&p.review.expectations),
            false,
        )?;
        return Ok((
            6,
            json!({"exit":6,"status":"review_required","reason":reason,"message":message,"planned":p.plan.planned,"started":0,"next":"agc review","review":progress}),
        ));
    };
    let mut gates: Vec<_> = p
        .plan
        .source
        .modes
        .iter()
        .copied()
        .map(|mode| {
            grants.gate(
                mode,
                &p.config.runtime,
                p.review.execution.is_some()
                    && (p.config.runtime == Kind::Builtin || p.policy.agent.is_some()),
            )
        })
        .collect();
    if gates.iter().any(|g| g.code != 0) {
        return Ok((
            6,
            json!({"exit":6,"status":"review_required","reason":"permission_required","message":"Review execution permissions.","planned":p.plan.planned,"started":0,"next":"agc review","modes":gates}),
        ));
    }
    for gate in &mut gates {
        if gate.code != 0
            || gate.mode != Mode::Real && (p.config.runtime == Kind::Builtin || grants.external)
        {
            continue;
        }
        let mut images = std::collections::BTreeSet::new();
        if let Some(agent) = &p.policy.agent {
            images.insert(&agent.image);
        }
        if gate.mode == Mode::Real {
            images.extend(p.policy.tools.iter().map(|rule| &rule.spec.image));
        }
        for image in images {
            if let Err((code, message)) = super::docker::prerequisite(image).await {
                gate.code = code;
                gate.blocked = Some(message);
                break;
            }
        }
    }
    if gates.iter().any(|g| g.code != 0) || !p.current() {
        return Ok((
            4,
            json!({"status":"blocked","planned":p.plan.planned,"started":0,"modes":gates}),
        ));
    }
    let review = pending(p, &gates, grants.expectations.is_some(), true)?;
    let run_id = ulid::Ulid::new().to_string();
    let mut attempts = Vec::<Attempt>::new();
    {
        let api = server(a, p.config.timeout_seconds)?;
        let tools = gates
            .iter()
            .any(|g| g.code == 0 && g.mode != Mode::Instructions)
            && !p.policy.tools.is_empty();
        let model = inspect(&api, &p.config, tools).await?;
        let runner = Runner {
            project: p,
            api: &api,
            model: &model,
            http: a.agent_endpoint.as_deref(),
            run_id: &run_id,
        };
        let show_progress = interactive(a) && std::io::IsTerminal::is_terminal(&std::io::stderr());
        if show_progress {
            crate::cli::view::heading("Carousel");
        }
        let (mut done, mut passed, mut failed) = (0, 0, 0);
        let mut error = None;
        let history = p
            .plan
            .execute(
                run_id.clone(),
                1,
                || p.current(),
                async |trial| {
                    let case = &p.suite.cases[trial.position - 1];
                    if show_progress {
                        super::terminal::case_heading(case, trial.mode);
                    }
                    match runner
                        .attempt(case, trial.mode, NonZeroU32::new(trial.repetition).unwrap())
                        .await
                    {
                        Ok(attempt) => {
                            if show_progress {
                                super::terminal::attempt(&attempt, p.plan.repeat);
                                done += 1;
                                passed += usize::from(attempt.verdict.code == 0);
                                failed += usize::from(attempt.verdict.code == 1);
                                if let Some(line) = crate::cli::view::Layout::stderr().progress(
                                    done,
                                    passed,
                                    p.plan.planned,
                                ) {
                                    eprintln!(
                                        "{line}\nFailed {failed}  Remaining {}",
                                        p.plan.planned - done
                                    );
                                }
                            }
                            let failed = attempt.verdict.code != 0;
                            Step::Settle(attempt, failed)
                        }
                        Err(e) => {
                            error = Some(e);
                            Step::Retry
                        }
                    }
                },
            )
            .await;
        if let Some(reason) = history.stopped {
            let code = error.map_or(
                match reason {
                    "review_required" => 6,
                    "fail_fast" => 1,
                    _ => 4,
                },
                |e| e.0,
            );
            let reliability = super::run::reliability(
                &p.suite,
                &gates,
                p.plan.repeat,
                p.plan.total - p.plan.tests.len(),
                history.settled.iter().map(|(_, a)| a),
                Some(reason),
            )
            .map_err(super::command::error(4))?;
            let mut partial = json!(history);
            partial["reliability"] = json!(reliability);
            write(
                &p.store.state.join(format!("history/{}.partial", run_id)),
                &partial,
            )
            .map_err(super::command::error(4))?;
            return Ok((
                code,
                json!({"reliability":reliability,"exit":code,"run_id":run_id,"status":reason,"started":history.started,"planned":history.planned,"completed":history.settled.len(),"next":"agc review"}),
            ));
        }
        attempts.extend(history.settled.into_iter().map(|(_, v)| v));
        // The existing evidence verifier consumes mode/case/repetition order.
        attempts.sort_by_key(|a| {
            (
                gates.iter().position(|g| g.mode == a.id.mode),
                p.suite.cases.iter().position(|c| c.id == a.id.case_id.0),
                a.id.attempt,
            )
        });
    }
    let mut run = Run {
        version: env!("CARGO_PKG_VERSION").into(),
        id: run_id,
        config: p.config.clone(),
        policy: p.policy.clone(),
        manifest: p.review.manifest.clone(),
        catalog: p.catalog.clone(),
        suite: p.suite.clone(),
        grants,
        modes: gates,
        runs: p.plan.repeat,
        filtered: p.plan.total - p.plan.tests.len(),
        require_baseline: a.require_baseline,
        previous: vec![],
        attempts,
    };
    run.compare(p)?;
    let record = Record::new(run).map_err(error(4))?;
    record.check().map_err(error(4))?;
    record.save(p)?;
    if let Some(path) = &a.evidence {
        let bytes =
            serde_json::to_vec(&record).map_err(|_| (4, "cannot encode evidence".to_string()))?;
        write_bytes(path, &bytes).map_err(error(4))?;
    }
    let mut view = super::report::view(&record);
    view["next"] = json!(crate::cli::browse::next(
        &record.run.id,
        Some(&record.summary.reliability),
        Some(&a.dir)
    ));
    view["project"] = json!(a.dir);
    view["target"] = json!(super::catalog::fingerprint(&record.run.manifest));
    view["suite"] = json!(super::catalog::fingerprint(&record.run.suite));
    view["planned"] = json!(p.plan.planned);
    view["started"] = json!(record.run.attempts.len());
    view["review"] = review;
    let html = p
        .store
        .state
        .join("history")
        .join(format!("{}.html", record.run.id));
    super::report::save_html(&html, &view)?;
    if let Some(path) = &a.html {
        super::report::save_html(path, &view)?
    }
    Ok((record.summary.exit, view))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_review_cannot_start_any_project_code() {
        let mut grants = Grants {
            requests: "reviewed".into(),
            destination: String::new(),
            bindings: vec![],
            expectations: None,
            execution: None,
            external: false,
        };
        assert_eq!(grants.gate(Mode::Simulated, &Kind::Builtin, true).code, 0);
        assert_eq!(grants.gate(Mode::Real, &Kind::Builtin, true).code, 6);
        for mode in modes("all") {
            for kind in [Kind::GoogleAdk, Kind::Http] {
                assert_eq!(grants.gate(mode, &kind, true).code, 6);
                assert_eq!(grants.gate(mode, &kind, false).code, 3);
            }
        }
        grants.execution = Some("approved".into());
        grants.external = true;
        assert_eq!(grants.gate(Mode::Real, &Kind::Http, true).code, 3);
    }
}
