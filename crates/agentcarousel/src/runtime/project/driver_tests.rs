use super::*;
use crate::core::{CaseId, RunId};
use crate::runtime::{execution::Capture, observations::*, recorder::Recorder};

struct Model {
    choice: Option<String>,
    called: bool,
}
impl ModelProvider for Model {
    type Metadata = Option<Selection>;
    async fn exchange(
        &mut self,
        r: &ModelRequest<'_>,
    ) -> Result<(AssistantTurn, Self::Metadata), String> {
        let no_calls = |text: String| {
            (
                AssistantTurn {
                    text,
                    requests: vec![],
                },
                None,
            )
        };
        if let Some(choice) = self.choice.take() {
            assert!(matches!(&r.messages[0],ChatMessage::System(s) if !s.contains("private body")));
            assert!(r.tools.is_empty());
            let selection = if choice.is_empty() {
                Selection::Declined
            } else {
                Selection::Selected(choice.clone())
            };
            let skill = if choice.is_empty() {
                Value::Null
            } else {
                json!(choice)
            };
            return Ok((
                AssistantTurn {
                    text: json!({"skill":skill}).to_string(),
                    requests: vec![],
                },
                Some(selection),
            ));
        }
        if r.tools.is_empty() {
            return Ok(no_calls("clarify".into()));
        }
        assert!(matches!(&r.messages[0],ChatMessage::System(s) if s.contains("private body")));
        if !self.called {
            self.called = true;
            return Ok((
                AssistantTurn {
                    text: String::new(),
                    requests: vec![ToolRequest {
                        id: "a".into(),
                        name: "run_ping".into(),
                        arguments: json!({}),
                    }],
                },
                None,
            ));
        }
        assert!(
            matches!(r.messages.last(),Some(ChatMessage::Tool{output:Ok(v),..}) if v=="actual")
        );
        Ok(no_calls("actual".into()))
    }
}
struct Sim;
impl ExecutionEnvironment for Sim {
    type Capture = Capture;
    async fn invoke(
        &mut self,
        r: &ToolRequest,
        _: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        assert_eq!(r.name, "run_ping");
        Ok((Ok(json!("actual")), Capture::simulated(json!("actual"))))
    }
}
#[tokio::test]
async fn selection_precedes_loading_and_actual_result_reaches_model() {
    use std::fs;
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("scripts")).unwrap();
    fs::write(d.path().join("scripts/ping.py"), "raise RuntimeError()").unwrap();
    fs::write(
        d.path().join("SKILL.md"),
        "---\nname: hello\ndescription: test\n---\nprivate body",
    )
    .unwrap();
    let c = super::super::catalog::inventory(d.path()).unwrap();
    for choice in [Some("hello"), None, Some(""), Some("wrong")] {
        let id = AttemptIdentity {
            run_id: RunId("run".into()),
            case_id: CaseId("test".into()),
            attempt: std::num::NonZeroU32::MIN,
            invocation_id: "test".into(),
            mode: Mode::Simulated,
            runtime: RuntimeIdentity {
                name: "builtin".into(),
                digest: super::super::catalog::fingerprint(&c),
                sandbox_plan: None,
            },
            model: ModelIdentity::Known {
                provider: "stub".into(),
                model: "offline".into(),
                digest: super::super::catalog::hash("model"),
            },
        };
        let driver = Driver {
            current: &|| true,
            catalog: &c,
            backend: Backend::Builtin,
            mode: id.mode,
            invocation: "test".into(),
            target: Default::default(),
            tools: vec![ToolDefinition {
                name: "run_ping".into(),
                description: "ping".into(),
                parameters: json!({"type":"object"}),
            }],
            direct: if choice.is_none() {
                Some("hello".into())
            } else {
                None
            },
        };
        let e = run_attempt(
            driver,
            "test".into(),
            Model {
                choice: choice.map(str::to_owned),
                called: false,
            },
            Sim,
            Recorder::new(id).unwrap(),
        )
        .await
        .unwrap();
        let o = e.observations();
        let expected = matches!(choice, None | Some("hello"));
        assert_eq!(
            o.iter()
                .any(|r| matches!(&r.event, Event::SkillLoaded { .. })),
            expected
        );
        assert_eq!(
            o.iter().any(|r| matches!(
                &r.event,
                Event::Returned {
                    result: Response::Simulated { .. },
                    ..
                }
            )),
            expected
        );
        assert_eq!(
            o.iter()
                .any(|r| matches!(&r.event, Event::SkillSelection { .. })),
            choice.is_some()
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn exercise_bridge(
    runtime: &str,
    entry: crate::runtime::permissions::EntryPoint,
    image: &str,
) {
    use crate::runtime::permissions::*;
    struct Review;
    impl ExecutionReviewer for Review {
        fn review_execution(&mut self, _: &ExecutionPlan) -> UserDecision {
            UserDecision::Approve
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/runtime")
        .join(runtime)
        .canonicalize()
        .unwrap();
    let path = match &entry {
        EntryPoint::GoogleAdk { path, .. } | EntryPoint::LocalHttp { path, .. } => path.clone(),
        _ => unreachable!(),
    };
    let scope = ExecutionScope {
        target: "example".into(),
        tool: "run_ping".into(),
        arguments: json!({}),
    };
    let spec = ExecutionSpec {
        scope: scope.clone(),
        entry,
        argv: vec![],
        files: vec![FileRule {
            path,
            access: FileAccess::Read,
        }],
        image: std::env::var(image).unwrap(),
        limits: ExecutionLimits {
            cpu_millis_per_second: 1500,
            memory_bytes: 1073741824,
            processes: 64,
            storage_bytes: 16777216,
            output_bytes: 16384,
            timeout_ms: 45000,
        },
    };
    let plan = ExecutionPlan::capture(&root, spec.clone()).unwrap();
    let mut trust = ExecutionTrust::default();
    trust.review(&plan, &mut Review).unwrap();
    let mut b = Bridge::start(trust.authorize(&root, spec.clone(), &scope).unwrap())
        .await
        .unwrap();
    let mut c = Channel::new("fresh");
    let mut body = Body::Open {
        prompt: "test".into(),
        instructions: "private body".into(),
        tools: json!([]),
    };
    for step in 0..5 {
        let frame = timeout(Duration::from_secs(40), b.exchange(&c.send(body).unwrap()))
            .await
            .unwrap()
            .unwrap();
        body = match (step, c.receive(frame).unwrap()) {
            (0, Body::Ready { .. }) => Body::Continue,
            (1, Body::Model { system, .. }) if system.contains("private body") => Body::Reply {
                text: String::new(),
                calls: json!([{"name":"run_ping","id":"call/1","arguments":{}}]),
            },
            (
                2,
                Body::Tool {
                    id,
                    name,
                    arguments,
                },
            ) if name == "run_ping" && arguments == json!({}) => Body::Result {
                id,
                output: json!({"stdout":"measured"}),
            },
            (3, Body::Model { .. }) => Body::Reply {
                text: "measured".into(),
                calls: json!([]),
            },
            (4, Body::Final { text }) if text == "measured" => Body::Continue,
            x => panic!("bad frame {x:?}"),
        };
    }
    b.finish().await.unwrap();
    let (_, r) = super::super::docker::dispatch(trust.authorize(&root, spec, &scope).unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&r,Response::Captured{status:ProcessStatus::Exited(0),stdout,..} if serde_json::from_str::<Value>(stdout).unwrap()["time"].is_string()),
        "{r:?}"
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
#[ignore = "needs a local digest-pinned Python 3.12 image"]
async fn local_http_bridge_and_real_tool() {
    exercise_bridge(
        "http",
        crate::runtime::permissions::EntryPoint::LocalHttp {
            path: "server.py".into(),
            port: 9091,
            route: "/agent".into(),
        },
        "AGC_DOCKER_TEST_IMAGE",
    )
    .await;
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
#[ignore = "needs a local digest-pinned Google ADK 2.17.0 image"]
async fn google_adk_bridge_and_real_tool() {
    exercise_bridge(
        "google-adk",
        crate::runtime::permissions::EntryPoint::GoogleAdk {
            path: "agent.py".into(),
            symbol: "root_agent".into(),
        },
        "AGC_ADK_TEST_IMAGE",
    )
    .await;
}

#[test]
fn common_recording_rejects_hidden_actions_and_misattribution() {
    use crate::runtime::contracts::ObservationRecorder;
    let digest = super::super::catalog::hash("test");
    let mut summaries = vec![];
    for name in ["builtin", "google-adk", "http"] {
        let id = AttemptIdentity {
            run_id: RunId("r".into()),
            case_id: CaseId("c".into()),
            attempt: std::num::NonZeroU32::MIN,
            invocation_id: format!("i-{name}"),
            mode: Mode::Simulated,
            runtime: RuntimeIdentity {
                name: name.into(),
                digest: digest.clone(),
                sandbox_plan: None,
            },
            model: ModelIdentity::Known {
                provider: "offline".into(),
                model: "example:1".into(),
                digest: digest.clone(),
            },
        };
        let mut r = Recorder::new(id.clone()).unwrap().with_local_loader();
        let src = InstructionSource {
            skill: "hello".into(),
            path: "SKILL.md".into(),
            sha256: digest.clone(),
        };
        r.reported(Event::SkillLoaded {
            instruction: src.clone(),
        })
        .unwrap();
        r.reported(Event::InstructionsSupplied { instruction: src })
            .unwrap();
        let call = ToolRequest {
            id: "t".into(),
            name: "run_ping".into(),
            arguments: json!({}),
        };
        let req = ModelRequest {
            messages: &[ChatMessage::User("go".into())],
            tools: &[],
        };
        r.consulting(&req).unwrap();
        let reply = AssistantTurn {
            text: String::new(),
            requests: vec![call],
        };
        r.exchanged(&req, &reply, None).unwrap();
        let request = &reply.requests[0];
        r.requested(request).unwrap();
        r.resolved(
            request,
            &Ok(json!("measured")),
            Capture::simulated(json!("measured")),
        )
        .unwrap();
        let rows = r.finish(Ok("invented".into())).unwrap();
        let checked = crate::runtime::recorder::verify_outcomes(&id, rows, |_, _, text| {
            Some(text == "measured")
        })
        .unwrap();
        let records = checked.observations();
        assert!(matches!(
            records.last().unwrap().event,
            Event::OutcomeChecked { matches: false, .. }
        ));
        summaries.push(
            records
                .iter()
                .map(|r| (r.event.clone(), r.class))
                .collect::<Vec<_>>(),
        );
        let mut other = id.clone();
        other.invocation_id = "another".into();
        assert!(AttemptEvidence::bind(&other, records.to_vec()).is_err());
        let mut hidden = Recorder::new(id).unwrap();
        assert!(hidden
            .reported(Event::OutcomeChecked {
                request_id: RequestId("hidden".into()),
                matches: true
            })
            .is_err());
        assert_eq!(
            hidden
                .finish(Ok("success".into()))
                .unwrap()
                .observations()
                .len(),
            1
        );
    }
    assert!(summaries.windows(2).all(|s| s[0] == s[1]));
}
