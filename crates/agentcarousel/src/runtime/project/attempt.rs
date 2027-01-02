//! Run one fresh invocation. Keep expectations on the recorder side of the boundary.
use super::{
    catalog::fingerprint,
    command::*,
    design::Case,
    driver::{Backend, Driver},
    environment::*,
    protocol::Loopback,
    review::*,
    score::*,
};
use crate::{
    core::{CaseId, RunId},
    providers::ollama::{
        chat::{Chat, Exchange, Usage},
        CheckedModel, Ollama,
    },
    runtime::{
        contracts::run_attempt,
        observations::*,
        recorder::{verify_outcomes, Recorder},
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    pub id: AttemptIdentity,
    pub observations: Vec<Observation>,
    pub usage: Vec<Usage>,
    pub exchanges: Vec<Exchange>,
    pub verdict: Verdict,
}

pub(super) fn sources(p: &Project) -> BTreeMap<String, InstructionSource> {
    p.catalog
        .skills
        .iter()
        .map(|(k, s)| (k.clone(), s.source.clone()))
        .collect()
}

pub(super) fn runtime_digest(p: &Project) -> String {
    fingerprint(&(
        "runtime-v1",
        &p.config,
        &p.policy,
        &p.review.manifest,
        &p.suite.inventory,
        env!("CARGO_PKG_VERSION"),
    ))
}

pub(super) fn identity(kind: &Kind) -> &'static str {
    match kind {
        Kind::Builtin => "builtin",
        Kind::GoogleAdk => "google-adk",
        Kind::Http => "http",
    }
}

fn validate_target(mode: Mode, external: Option<&str>) -> ResultCode<()> {
    if mode == Mode::Real
        && (!cfg!(any(target_os = "linux", target_os = "macos")) || external.is_some())
    {
        return Err((
            3,
            "real execution requires an isolated Docker runtime on macOS or Linux".into(),
        ));
    }
    Ok(())
}

pub(super) struct Runner<'a> {
    pub project: &'a Project,
    pub api: &'a Ollama,
    pub model: &'a CheckedModel,
    pub http: Option<&'a str>,
    pub run_id: &'a str,
}
impl Runner<'_> {
    pub async fn attempt(&self, case: &Case, mode: Mode, n: NonZeroU32) -> ResultCode<Attempt> {
        let p = self.project;
        let root = &p.store.root;
        let approved = p.review.approved(&p.decisions);
        let controlled = mode == Mode::Real;
        validate_target(mode, self.http)?;
        if (controlled || p.config.runtime != Kind::Builtin && self.http.is_none()) && !approved {
            return Err((6, "execution approval required".into()));
        }
        let sandbox_plan = if controlled {
            Some(plan_digest(&p.policy.plans(root).map_err(error(3))?))
        } else {
            None
        };
        let backend = match (&p.config.runtime, self.http) {
            (Kind::Builtin, None) => Backend::Builtin,
            (Kind::Http, Some(endpoint)) => {
                Backend::Service(Loopback::new(endpoint).map_err(error(3))?)
            }
            (Kind::Http | Kind::GoogleAdk, None) => {
                let spec = p
                    .policy
                    .agent
                    .as_ref()
                    .ok_or((3, "agent entry point missing".into()))?;
                Backend::Isolated(Box::new(
                    authorize(root, spec, &p.decisions).map_err(error(6))?,
                ))
            }
            _ => return Err(invalid("unexpected external agent")),
        };
        let id = AttemptIdentity {
            run_id: RunId(self.run_id.into()),
            case_id: CaseId(case.id.clone()),
            attempt: n,
            invocation_id: ulid::Ulid::new().to_string(),
            mode,
            runtime: RuntimeIdentity {
                name: identity(&p.config.runtime).into(),
                digest: runtime_digest(p),
                sandbox_plan,
            },
            model: self.model.identity(),
        };
        let target = Selected::default();
        let driver = Driver {
            current: &|| p.current(),
            catalog: &p.catalog,
            backend,
            mode,
            invocation: id.invocation_id.clone(),
            target: target.clone(),
            tools: p.policy.tools(),
            direct: case.skill.clone().filter(|_| case.direct),
        };
        let env = Environment {
            root,
            policy: &p.policy,
            decisions: &p.decisions,
            target,
            mode,
            case_id: &case.id,
            completed: Default::default(),
            attempted: Default::default(),
        };
        let mut model = Chat::new(
            self.api,
            self.model,
            !case.direct && !p.catalog.skills.is_empty(),
        );
        let recorder = Recorder::new(id.clone())
            .map_err(error(4))?
            .with_local_loader();
        let evidence = run_attempt(driver, case.prompt.clone(), &mut model, env, recorder)
            .await
            .map_err(|_| (4, "cannot bind runtime observations".into()))?;
        let checked = check_outcomes(case, &id, evidence).map_err(error(4))?;
        let verdict = score(case, &sources(p), &checked);
        Ok(Attempt {
            id,
            observations: checked.observations().to_vec(),
            usage: model.usage,
            exchanges: model.exchanges,
            verdict,
        })
    }
}

pub(super) fn check_outcomes(
    case: &Case,
    id: &AttemptIdentity,
    evidence: AttemptEvidence,
) -> Result<AttemptEvidence, String> {
    let order: Vec<_> = evidence
        .observations()
        .iter()
        .filter_map(|row| match &row.event {
            Event::Requested { request } if matches!(request.action, Action::Tool { .. }) => {
                Some(request.id.clone())
            }
            _ => None,
        })
        .collect();
    verify_outcomes(id, evidence, |request, result, text| {
        let index = order.iter().position(|key| key == &request.id)?;
        Some(
            case.calls
                .get(index)
                .is_some_and(|expected| accurate(expected, result, text)),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::{catalog::hash, design::ExpectedCall};
    use super::*;
    use serde_json::json;
    #[test]
    fn loopback_service_cannot_receive_sandbox_credit() {
        let addr = Some("http://127.0.0.1:9091/agent");
        assert!(validate_target(Mode::Simulated, addr).is_ok());
        assert_eq!(validate_target(Mode::Real, addr).unwrap_err().0, 3);
    }
    #[test]
    fn structured_result_and_file_state_are_separate_requirements() {
        let mut call = ExpectedCall {
            name: "write".into(),
            arguments: json!({}),
            exit: 0,
            result: Some(json!({"ok":true})),
            files: BTreeMap::from([("result.txt".into(), hash("new"))]),
        };
        let text = r#"{"ok":true}"#;
        let r = Response::Captured {
            status: ProcessStatus::Exited(0),
            stdout: text.into(),
            stderr: String::new(),
            effects: json!({"result.txt":{"allowed":true,"before":hash("old"),"after":hash("new")}}),
        };
        assert!(accurate(&call, &r, text));
        call.result = Some(json!({"ok":false}));
        assert!(!accurate(&call, &r, text));
        call.result = None;
        call.files.insert("result.txt".into(), hash("old"));
        assert!(!accurate(&call, &r, text));
    }
}
