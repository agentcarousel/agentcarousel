//! Validate the actual request against a separate, reviewed mapping. The
//! execution environment never receives the list of expected calls.
use super::{catalog::fingerprint, docker, review::*};
use crate::runtime::{
    contracts::*,
    execution::{Capture, Controlled},
    observations::Mode,
    permissions::*,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, OnceLock},
};

pub(super) type Selected = Arc<OnceLock<Option<String>>>;

pub(super) struct Environment<'a> {
    pub root: &'a Path,
    pub policy: &'a Policy,
    pub decisions: &'a Decisions,
    pub target: Selected,
    pub mode: Mode,
    pub case_id: &'a str,
    pub completed: HashMap<String, u16>,
    pub attempted: HashMap<String, u16>,
}

pub(super) fn plan_digest(plans: &[ExecutionPlan]) -> String {
    fingerprint(&plans.iter().map(ExecutionPlan::digest).collect::<Vec<_>>())
}

fn deny(reason: &str) -> (ToolOutput, Capture) {
    (Err(reason.into()), Capture::declined(reason.into()))
}
impl ExecutionEnvironment for Environment<'_> {
    type Capture = Capture;
    async fn invoke(
        &mut self,
        request: &ToolRequest,
        expected_plan: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        let Some(Some(target)) = self.target.get() else {
            return Ok(deny("no selected target"));
        };
        let mut candidates = self.policy.tools.iter().filter(|r| {
            let s = &r.spec.scope;
            &s.target == target && s.tool == request.name && s.arguments == request.arguments
        });
        let Some(rule) = candidates.next() else {
            return Ok(deny("unapproved tool or arguments"));
        };
        if candidates.next().is_some()
            || rule
                .prerequisites
                .iter()
                .any(|n| !self.completed.contains_key(n))
        {
            return Ok(deny("ambiguous mapping or unmet prerequisite"));
        }
        let count = self.attempted.entry(request.name.clone()).or_default();
        if *count >= rule.max_calls {
            return Ok(deny("call limit exceeded"));
        }
        *count += 1;
        let pair = match self.mode {
            Mode::Instructions => deny("instructions only"),
            Mode::Simulated => {
                let v = rule
                    .mocks
                    .get(self.case_id)
                    .unwrap_or(&rule.simulated)
                    .clone();
                if !v.is_object()
                    || v.get("exit").and_then(Value::as_i64).is_none()
                    || v.get("stdout").and_then(Value::as_str).is_none()
                {
                    return Err("invalid simulation".into());
                }
                (Ok(v.clone()), Capture::simulated(v))
            }
            Mode::Real => {
                let plans = self.policy.plans(self.root)?;
                let current = plans
                    .iter()
                    .map(|p| p.local_binding().to_owned())
                    .collect::<Vec<_>>();
                if self.decisions.bindings != current
                    || self.decisions.execution.as_ref()
                        != Some(&fingerprint(&("permission-v1", self.policy, &current)))
                    || expected_plan != Some(plan_digest(&plans).as_str())
                {
                    return Ok(deny("changed execution permissions"));
                }
                let plan = ExecutionPlan::capture(self.root, rule.spec.clone())
                    .map_err(|e| e.to_string())?;
                let mut trust = ExecutionTrust::default();
                trust
                    .review(&plan, &mut self.decisions.clone())
                    .map_err(|e| e.to_string())?;
                let mut controlled = Controlled {
                    root: self.root,
                    target,
                    current: &rule.spec,
                    trust: &mut trust,
                    dispatch: docker::dispatch,
                };
                controlled.invoke(request, Some(plan.digest())).await?
            }
        };
        if pair.0.as_ref().is_ok_and(|v| v["exit"] == 0) {
            *self.completed.entry(request.name.clone()).or_default() += 1;
        }
        Ok(pair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::project::catalog::inventory;
    use serde_json::json;

    #[tokio::test]
    async fn simulation_checks_arguments_target_order_and_repeat_limit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/runtime/hello-world");
        let catalog = inventory(&root).unwrap();
        let mut policy = Policy::propose(&catalog, &Kind::Builtin, "unavailable").unwrap();
        let mut second = policy.tools[0].clone();
        second.spec.scope.tool = "next".into();
        second.prerequisites.push("run_ping".into());
        policy.tools.push(second);
        let mut env = Environment {
            root: &root,
            policy: &policy,
            decisions: &Decisions::default(),
            target: Selected::default(),
            mode: Mode::Simulated,
            case_id: "c",
            completed: HashMap::new(),
            attempted: HashMap::new(),
        };
        let mut req = ToolRequest {
            id: "1".into(),
            name: "run_ping".into(),
            arguments: json!({}),
        };
        assert!(env.invoke(&req, None).await.unwrap().0.is_err());
        env.target.set(Some("hello-world".into())).unwrap();
        req.name = "next".into();
        assert!(env.invoke(&req, None).await.unwrap().0.is_err());
        req.name = "run_ping".into();
        req.arguments = json!({"extra":true});
        assert!(env.invoke(&req, None).await.unwrap().0.is_err());
        req.arguments = json!({});
        assert!(env.invoke(&req, None).await.unwrap().0.is_ok());
        assert!(env.invoke(&req, None).await.unwrap().0.is_err());
        req.name = "next".into();
        assert!(env.invoke(&req, None).await.unwrap().0.is_ok());
    }
}
