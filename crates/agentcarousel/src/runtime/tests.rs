//! Offline contracts only. The dispatch stand-in inspects bytes and never runs them.
use super::contracts::*;
use super::execution::Capture;
use super::observations::*;
use super::recorder::{verify_outcomes, Recorder};
use crate::core::{CaseId, RunId};
use serde_json::json;
use std::num::NonZeroU32;

fn identity(mode: Mode) -> AttemptIdentity {
    let digest = format!("sha256:{}", "c".repeat(64));
    AttemptIdentity {
        run_id: RunId("run".into()),
        case_id: CaseId("case".into()),
        attempt: NonZeroU32::MIN,
        invocation_id: "invocation".into(),
        mode,
        runtime: RuntimeIdentity {
            name: "stand-in".into(),
            digest: digest.clone(),
            sandbox_plan: None,
        },
        model: ModelIdentity::Known {
            provider: "offline".into(),
            model: "stub".into(),
            digest,
        },
    }
}

struct Provider;
impl ModelProvider for Provider {
    type Metadata = Option<Selection>;
    async fn exchange(
        &mut self,
        request: &ModelRequest<'_>,
    ) -> Result<(AssistantTurn, Self::Metadata), String> {
        if let [ChatMessage::User(_), ChatMessage::Assistant(_), ChatMessage::Tool { id, name, .. }] =
            request.messages
        {
            assert_eq!(id, "call");
            assert_eq!(name, "run_task");
            return Ok((
                AssistantTurn {
                    text: "success".into(),
                    requests: vec![],
                },
                None,
            ));
        }
        Ok((
            AssistantTurn {
                text: String::new(),
                requests: vec![ToolRequest {
                    id: "call".into(),
                    name: "run_task".into(),
                    arguments: json!({"count": 2}),
                }],
            },
            Some(Selection::Selected("task".into())),
        ))
    }
}

enum Driver {
    Submit,
    Skip,
    Change,
    Forge,
    Cancel,
    Conflict,
    ReservedId,
}
impl AgentRuntime for Driver {
    type Input = ();
    type Report = Event;
    async fn run<P, E, R>(self, _: (), session: &mut Session<P, E, R>) -> AttemptResult<String>
    where
        P: ModelProvider,
        E: ExecutionEnvironment,
        R: ObservationRecorder<Report = Event, Metadata = P::Metadata, Capture = E::Capture>,
    {
        if matches!(self, Self::Forge) {
            let _ = session.report(Event::OutcomeChecked {
                request_id: RequestId("call".into()),
                matches: true,
            });
            return Ok("success".into());
        }
        session.report(Event::InstructionsSupplied {
            instruction: InstructionSource {
                skill: "task".into(),
                path: "SKILL.md".into(),
                sha256: format!("sha256:{}", "d".repeat(64)),
            },
        })?;
        let input = ChatMessage::User("task".into());
        let mut turn = session
            .consult(ModelRequest {
                messages: std::slice::from_ref(&input),
                tools: &[],
            })
            .await?;
        if matches!(self, Self::Submit) {
            let result = session.submit(&turn.requests[0]).await?;
            let reply = session
                .consult(ModelRequest {
                    messages: &[input, ChatMessage::Assistant(turn), result],
                    tools: &[],
                })
                .await?;
            return Ok(reply.text);
        }
        let mut call = turn.requests.pop().unwrap();
        if matches!(self, Self::Change) {
            call.arguments = json!({"count": 3});
        }
        if matches!(self, Self::Conflict) {
            let _ = session.report(Event::SkillSelection {
                choice: Selection::Declined,
            });
        }
        if matches!(self, Self::ReservedId) {
            call.id = "model/2".into();
        }
        if matches!(self, Self::Cancel) {
            tokio::select! { biased;
                _ = session.submit(&call) => panic!("expected a pending call"),
                _ = std::future::ready(()) => {}
            }
        } else if !matches!(self, Self::Skip) {
            let _ = session.submit(&call).await;
        }
        Ok("success".into())
    }
}

enum Stub {
    Once(Capture),
    Stall,
    NeverDispatch,
}
impl ExecutionEnvironment for Stub {
    type Capture = Capture;
    async fn invoke(
        &mut self,
        _: &ToolRequest,
        plan: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        assert!(plan.is_none());
        match std::mem::replace(self, Self::NeverDispatch) {
            Self::Once(capture) => Ok((Ok(json!("success")), capture)),
            Self::Stall => std::future::pending().await,
            Self::NeverDispatch => panic!("unexpected tool dispatch"),
        }
    }
}

async fn exercise(
    id: &AttemptIdentity,
    driver: Driver,
    env: impl ExecutionEnvironment<Capture = Capture>,
) -> AttemptEvidence {
    run_attempt(
        driver,
        (),
        Provider,
        env,
        Recorder::new(id.clone()).unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn claims_and_simulation_never_become_independent_checks() {
    let id = identity(Mode::Simulated);
    let evidence = exercise(
        &id,
        Driver::Submit,
        Stub::Once(Capture::simulated(json!(2))),
    )
    .await;
    let records = evidence.observations();
    assert_eq!(records[0].class, EvidenceClass::AgentReported);
    assert!(records
        .iter()
        .any(|o| o.source == Source::Provider && matches!(o.event, Event::SkillSelection { .. })));
    assert!(verify_outcomes(&identity(Mode::Real), evidence, |_, _, _| panic!()).is_err());
    let evidence = exercise(
        &id,
        Driver::Submit,
        Stub::Once(Capture::simulated(json!(2))),
    )
    .await;
    let checked = verify_outcomes(&id, evidence, |_, _, _| Some(true)).unwrap();
    assert_eq!(
        checked.observations().last().unwrap().class,
        EvidenceClass::Simulated
    );
    let claim = exercise(&id, Driver::Submit, Stub::Once(Capture::reported(json!(2)))).await;
    let claim = verify_outcomes(&id, claim, |_, _, _| panic!()).unwrap();
    assert!(claim.observations().iter().any(|o| matches!(
        o.event,
        Event::Returned {
            result: Response::Reported { .. },
            ..
        }
    ) && o.class == EvidenceClass::AgentReported));
    let forged = exercise(&id, Driver::Forge, Stub::NeverDispatch).await;
    assert!(matches!(
        forged.observations(),
        [Observation {
            event: Event::Unavailable {
                responsibility: Responsibility::FinalResponse,
                ..
            },
            ..
        }]
    ));
}

#[tokio::test]
async fn unanswered_calls_cannot_disappear_or_change_arguments() {
    let id = identity(Mode::Simulated);
    for driver in [Driver::Skip, Driver::Change, Driver::Cancel] {
        let skipped = matches!(driver, Driver::Skip);
        let env = if matches!(driver, Driver::Cancel) {
            Stub::Stall
        } else {
            Stub::NeverDispatch
        };
        let evidence = exercise(&id, driver, env).await;
        assert!(evidence.observations().iter().any(|o| matches!(
            &o.event,
            Event::Returned {
                request,
                result: Response::Unavailable { .. },
                tool_output: None,
            } if request.id.0 == "call"
        )));
        assert_eq!(
            matches!(
                evidence.observations().last().unwrap().event,
                Event::FinalResponse { .. }
            ),
            skipped
        );
    }
}

#[tokio::test]
async fn conflicting_reports_and_reserved_ids_stop_before_dispatch() {
    let id = identity(Mode::Simulated);
    for driver in [Driver::ReservedId, Driver::Conflict] {
        let evidence = exercise(&id, driver, Stub::NeverDispatch).await;
        assert!(matches!(
            &evidence.observations().last().unwrap().event,
            Event::Unavailable {
                responsibility: Responsibility::FinalResponse,
                reason,
            } if reason == "recording failed"
        ));
    }
}

#[tokio::test]
async fn provider_failure_preserves_the_unanswered_model_request() {
    struct Failed;
    impl ModelProvider for Failed {
        type Metadata = Option<Selection>;
        async fn exchange(
            &mut self,
            _: &ModelRequest<'_>,
        ) -> Result<(AssistantTurn, Self::Metadata), String> {
            Err("private provider diagnostic".into())
        }
    }
    let id = identity(Mode::Simulated);
    let evidence = run_attempt(
        Driver::Submit,
        (),
        Failed,
        Stub::NeverDispatch,
        Recorder::new(id.clone()).unwrap(),
    )
    .await
    .unwrap();
    let records = evidence.observations();
    assert!(matches!(&records[1].event, Event::Requested { request }
        if request.id.0 == "model/1" && matches!(request.action, Action::Model { .. })));
    assert!(matches!(&records[2].event, Event::Returned {
        request, result: Response::Unavailable { .. }, tool_output: None
    } if request.id.0 == "model/1"));
    assert!(matches!(&records[3].event, Event::Unavailable {
        responsibility: Responsibility::FinalResponse, reason,
    } if reason == "provider failed"));
    verify_outcomes(&id, evidence, |_, _, _| panic!()).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn only_a_current_matching_grant_reaches_dispatch() {
    use super::{execution::Controlled, permissions::*};
    struct Approve;
    impl ExecutionReviewer for Approve {
        fn review_execution(&mut self, _: &ExecutionPlan) -> UserDecision {
            UserDecision::Approve
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("task.py"), b"inert").unwrap();
    let spec: ExecutionSpec = serde_json::from_value(json!({
        "scope":{"target":"app","tool":"run_task","arguments":{"count":2}},
        "entry":{"kind":"skill_script","path":"task.py"},
        "argv":["--count","2"],"files":[{"path":"task.py","access":"read"}],
        "image":format!("example/runner@sha256:{}", "a".repeat(64)),
        "limits":{"cpu_millis_per_second":500,"memory_bytes":134217728,"processes":32,
            "storage_bytes":8388608,"output_bytes":4096,"timeout_ms":5000}
    }))
    .unwrap();
    let plan = ExecutionPlan::capture(root, spec.clone()).unwrap();
    let mut trust = ExecutionTrust::default();
    let mut id = identity(Mode::Real);
    id.runtime.sandbox_plan = Some(plan.digest().into());
    for stage in [
        "unreviewed",
        "different digest",
        "matching",
        "mismatch",
        "modified",
    ] {
        let authorized = matches!(stage, "matching" | "mismatch");
        let mut expected = id.clone();
        if stage == "different digest" {
            trust.review(&plan, &mut Approve).unwrap();
            expected.runtime.sandbox_plan = Some(format!("sha256:{}", "b".repeat(64)));
        }
        if stage == "modified" {
            std::fs::write(root.join("task.py"), b"changed").unwrap();
        }
        let env = Controlled {
            root,
            target: "app",
            current: &spec,
            trust: &mut trust,
            dispatch: |approved: ApprovedExecution| {
                assert!(authorized);
                assert_eq!(approved.plan().files()["task.py"], b"inert");
                async {
                    Ok((
                        Ok(json!("success")),
                        Response::Captured {
                            status: ProcessStatus::Exited(0),
                            stdout: String::new(),
                            stderr: String::new(),
                            effects: json!({"count": if stage == "matching" { 2 } else { 1 }}),
                        },
                    ))
                }
            },
        };
        let evidence = exercise(&expected, Driver::Submit, env).await;
        if !authorized {
            assert!(evidence.observations().iter().any(|o| matches!(
                o.event,
                Event::Returned {
                    result: Response::Declined { .. },
                    tool_output: Some(Err(_)),
                    ..
                }
            )));
            verify_outcomes(&expected, evidence, |_, _, _| panic!()).unwrap();
            continue;
        }
        let checked = verify_outcomes(&expected, evidence, |request, result, text| {
            assert_eq!(text, "success");
            let Response::Captured { effects, .. } = result else {
                panic!()
            };
            let Action::Tool { arguments, .. } = &request.action else {
                panic!()
            };
            Some(effects == arguments)
        })
        .unwrap();
        let last = checked.observations().last().unwrap();
        assert_eq!(last.class, EvidenceClass::IndependentlyVerified);
        assert_eq!(last.turn.get(), 2);
        assert!(matches!(
            last.event,
            Event::OutcomeChecked { matches, .. } if matches == (stage == "matching")
        ));
    }
}
