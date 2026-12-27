//! Run only the approved parts of a project. Preserve incomplete evaluations.
use super::{
    attempt::{Attempt, Runner},
    catalog::fingerprint,
    command::*,
    review::*,
};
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
    pub expectations: Option<String>,
    pub execution: Option<String>,
    pub external: bool,
}
impl Grants {
    fn current(a: &Args, p: &Project) -> Option<Self> {
        let d = &p.decisions;
        let r = &p.review;
        if d.requests.as_ref() != Some(&r.requests) {
            return None;
        }
        Some(Self {
            requests: r.requests.clone(),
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

pub(super) async fn evaluate(a: &Args, p: &Project) -> Answer {
    let Some(grants) = Grants::current(a, p) else {
        let progress = pending(
            p,
            &[],
            p.decisions.expectations.as_ref() == Some(&p.review.expectations),
            false,
        )?;
        return Ok((
            6,
            json!({"exit":6,"status":"review_required","review":progress}),
        ));
    };
    let gates: Vec<_> = modes(&a.mode)
        .into_iter()
        .map(|mode| grants.gate(mode, &p.config.runtime, p.review.execution.is_some()))
        .collect();
    let review = pending(p, &gates, grants.expectations.is_some(), true)?;
    let run_id = ulid::Ulid::new().to_string();
    let mut attempts = Vec::<Attempt>::new();
    if gates.iter().any(|g| g.code == 0) {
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
        for gate in gates.iter().filter(|g| g.code == 0) {
            for case in &p.suite.cases {
                for n in 1..=a.runs {
                    attempts.push(
                        runner
                            .attempt(case, gate.mode, NonZeroU32::new(n).unwrap())
                            .await?,
                    );
                }
            }
        }
    }
    let provisional = grants.expectations.is_none() || gates.iter().any(|g| g.code == 6);
    let codes = attempts
        .iter()
        .map(|t| t.verdict.code)
        .chain(gates.iter().map(|g| g.code))
        .collect::<Vec<_>>();
    let exit = [1, 4, 3, 6]
        .into_iter()
        .find(|x| codes.contains(x))
        .unwrap_or(if provisional { 6 } else { 0 });
    let payload = json!({"run":run_id,"exit":exit,"review":review,"provisional":provisional,"attempts":attempts});
    let path = p.store.state.join("history").join(format!("{run_id}.json"));
    write(&path, &payload).map_err(error(4))?;
    Ok((
        exit,
        json!({"exit":exit,"provisional":provisional,"run":run_id,"review":review,"digest":fingerprint(&payload),"attempts":attempts.len()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_review_cannot_start_any_project_code() {
        let mut grants = Grants {
            requests: "reviewed".into(),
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
