use super::*;
use serde_json::json;

// These small, inspectable records belong only to the test recorder.
#[derive(Debug, PartialEq)]
enum Report {
    Selected(Option<&'static str>),
    Supplied(&'static str),
    Unavailable,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Capture {
    Simulated,
    ReadBack(u8),
    Failed(i32),
}

#[derive(Debug, PartialEq)]
enum Event {
    Reported(Report),
    Model(&'static str, Vec<String>),
    Requested(String, Value),
    Resolved(String, ToolOutput, Capture),
}

#[derive(Debug, PartialEq)]
struct Journal {
    attempt: u32,
    events: Vec<Event>,
}

impl Journal {
    fn new(attempt: u32) -> Self {
        Self {
            attempt,
            events: vec![],
        }
    }
}

impl ObservationRecorder for Journal {
    type Report = Report;
    type Metadata = &'static str;
    type Capture = Capture;
    type Evidence = (Self, AttemptResult<String>);

    fn reported(&mut self, report: Report) -> Result<(), String> {
        self.events.push(Event::Reported(report));
        Ok(())
    }

    fn consulting(&mut self, _: &ModelRequest<'_>) -> Result<(), String> {
        Ok(())
    }

    fn exchanged(
        &mut self,
        _request: &ModelRequest<'_>,
        reply: &AssistantTurn,
        model: Self::Metadata,
    ) -> Result<(), String> {
        let ids = reply.requests.iter().map(|call| call.id.clone()).collect();
        self.events.push(Event::Model(model, ids));
        Ok(())
    }

    fn requested(&mut self, call: &ToolRequest) -> Result<Option<String>, String> {
        if call.id.is_empty() {
            return Err("missing call id".into());
        }
        self.events
            .push(Event::Requested(call.id.clone(), call.arguments.clone()));
        Ok(None)
    }

    fn resolved(
        &mut self,
        call: &ToolRequest,
        output: &ToolOutput,
        capture: Capture,
    ) -> Result<(), String> {
        self.events
            .push(Event::Resolved(call.id.clone(), output.clone(), capture));
        Ok(())
    }

    fn finish(self, response: AttemptResult<String>) -> Result<Self::Evidence, String> {
        if self.attempt == 0 {
            return Err("unknown attempt".into());
        }
        println!("{self:?} => {response:?}");
        Ok((self, response))
    }
}

fn call(id: &str, item: u8) -> ToolRequest {
    ToolRequest {
        id: id.to_owned(),
        name: "lookup".into(),
        arguments: json!({"item": item}),
    }
}

struct TwoCalls;

impl ModelProvider for TwoCalls {
    type Metadata = &'static str;

    async fn exchange(
        &mut self,
        request: &ModelRequest<'_>,
    ) -> Result<(AssistantTurn, Self::Metadata), String> {
        assert_eq!(request.tools[0].name, "lookup");
        let original = AssistantTurn {
            text: "checking".into(),
            requests: vec![call("a", 1), call("b", 2)],
        };
        let history = [
            ChatMessage::System("check inventory".into()),
            ChatMessage::User("items".into()),
        ];
        if request.messages == history {
            return Ok((original, "two-calls"));
        }
        assert_eq!(&request.messages[..2], &history);
        assert_eq!(
            &request.messages[2..],
            &[
                ChatMessage::Assistant(original),
                ChatMessage::Tool {
                    id: "a".into(),
                    name: "lookup".into(),
                    output: Ok(json!(7)),
                },
                ChatMessage::Tool {
                    id: "b".into(),
                    name: "lookup".into(),
                    output: Err("missing".into()),
                },
            ]
        );
        Ok((
            AssistantTurn {
                text: "seven".into(),
                requests: vec![],
            },
            "two-calls",
        ))
    }
}

/// A second provider can answer without requesting either tool call.
struct TextOnly;

impl ModelProvider for TextOnly {
    type Metadata = &'static str;

    async fn exchange(
        &mut self,
        request: &ModelRequest<'_>,
    ) -> Result<(AssistantTurn, Self::Metadata), String> {
        if !request.tools.is_empty() {
            return Err("tools unsupported".into());
        }
        Ok((
            AssistantTurn {
                text: "seven".into(),
                requests: vec![],
            },
            "text-only",
        ))
    }
}

struct Stub {
    read_back: Option<u8>,
}

impl ExecutionEnvironment for Stub {
    type Capture = Capture;

    async fn invoke(
        &mut self,
        request: &ToolRequest,
        _: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        assert_eq!(request.name, "lookup");
        match request.arguments["item"].as_u64() {
            Some(1) => Ok((
                Ok(json!(7)),
                self.read_back.map_or(Capture::Simulated, Capture::ReadBack),
            )),
            Some(2) => Ok((
                Err("missing".into()),
                self.read_back
                    .map_or(Capture::Simulated, |_| Capture::Failed(2)),
            )),
            _ => Err("unapproved item".into()),
        }
    }
}

struct Disabled;

impl ExecutionEnvironment for Disabled {
    type Capture = Capture;

    async fn invoke(
        &mut self,
        _: &ToolRequest,
        _: Option<&str>,
    ) -> Result<(ToolOutput, Capture), String> {
        Err("disabled".into())
    }
}

struct Conversation {
    selected: Option<&'static str>,
}

impl AgentRuntime for Conversation {
    type Input = &'static str;
    type Report = Report;

    async fn run<P, E, R>(
        self,
        input: Self::Input,
        session: &mut Session<P, E, R>,
    ) -> AttemptResult<String>
    where
        P: ModelProvider,
        E: ExecutionEnvironment,
        R: ObservationRecorder<Report = Report, Metadata = P::Metadata, Capture = E::Capture>,
    {
        let mut messages = vec![];
        let mut tools = vec![];
        session.report(Report::Selected(self.selected))?;
        if let Some(skill) = self.selected {
            messages.push(ChatMessage::System("check inventory".into()));
            session.report(Report::Supplied(skill))?;
            tools.push(ToolDefinition {
                name: "lookup".into(),
                description: "Look up an item".into(),
                parameters: json!({"type": "object", "properties": {"item": {"type": "integer"}}}),
            });
        }
        messages.push(ChatMessage::User(input.into()));
        for _ in 0..2 {
            let reply = session
                .consult(ModelRequest {
                    messages: &messages,
                    tools: &tools,
                })
                .await?;
            if reply.requests.is_empty() {
                return Ok(reply.text);
            }
            let mut results = vec![];
            for request in &reply.requests {
                results.push(session.submit(request).await?);
            }
            messages.push(ChatMessage::Assistant(reply));
            messages.extend(results);
        }
        Err(AttemptError::Runtime("turn limit".into()))
    }
}

fn inventory() -> Conversation {
    Conversation {
        selected: Some("inventory"),
    }
}

#[tokio::test]
async fn model_history_and_captures_stay_separate() {
    for (read_back, first, second) in [
        (None, Capture::Simulated, Capture::Simulated),
        (Some(7), Capture::ReadBack(7), Capture::Failed(2)),
    ] {
        let (journal, response) = run_attempt(
            inventory(),
            "items",
            TwoCalls,
            Stub { read_back },
            Journal::new(1),
        )
        .await
        .unwrap();
        assert_eq!(response, Ok("seven".into()));
        assert_eq!(
            journal.events,
            [
                Event::Reported(Report::Selected(Some("inventory"))),
                Event::Reported(Report::Supplied("inventory")),
                Event::Model("two-calls", vec!["a".into(), "b".into()]),
                Event::Requested("a".into(), json!({"item": 1})),
                Event::Resolved("a".into(), Ok(json!(7)), first),
                Event::Requested("b".into(), json!({"item": 2})),
                Event::Resolved("b".into(), Err("missing".into()), second),
                Event::Model("two-calls", vec![]),
            ]
        );
    }
}

#[tokio::test]
async fn denied_calls_remain_visible_and_unsupported_tools_stop_the_attempt() {
    let (disabled, response) =
        run_attempt(inventory(), "items", TwoCalls, Disabled, Journal::new(2))
            .await
            .unwrap();
    assert_eq!(response, Err(AttemptError::Execution("disabled".into())));
    assert_eq!(
        disabled.events.last(),
        Some(&Event::Requested("a".into(), json!({"item": 1})))
    );
    let (unsupported, response) =
        run_attempt(inventory(), "items", TextOnly, Disabled, Journal::new(3))
            .await
            .unwrap();
    assert_eq!(
        response,
        Err(AttemptError::Provider("tools unsupported".into()))
    );
    assert_eq!(unsupported.events, disabled.events[..2]);
}

/// A different runtime reports no selection evidence. It always claims success,
/// even when its own request failed.
struct Claim;

impl AgentRuntime for Claim {
    type Input = Option<ToolRequest>;
    type Report = Report;

    async fn run<P, E, R>(
        self,
        input: Self::Input,
        session: &mut Session<P, E, R>,
    ) -> AttemptResult<String>
    where
        P: ModelProvider,
        E: ExecutionEnvironment,
        R: ObservationRecorder<Report = Report, Metadata = P::Metadata, Capture = E::Capture>,
    {
        if let Some(request) = input {
            // Poll once. Abandon a slow call and ignore any immediate error.
            tokio::select! {
                biased;
                _ = session.submit(&request) => {}
                _ = std::future::ready(()) => {}
            }
        }
        let _ = session.report(Report::Unavailable);
        Ok("seven".into())
    }
}

/// One evidence consumer for either runtime and either provider.
fn observed_value(journal: &Journal) -> Option<u8> {
    journal.events.iter().find_map(|event| match event {
        Event::Resolved(_, _, Capture::ReadBack(value)) => Some(*value),
        _ => None,
    })
}

#[tokio::test]
async fn interchangeable_runtimes_cannot_turn_a_reply_into_an_observed_effect() {
    let run = |read_back| {
        run_attempt(
            inventory(),
            "items",
            TwoCalls,
            Stub { read_back },
            Journal::new(1),
        )
    };
    let (observed, answer) = run(Some(7)).await.unwrap();
    let (contradiction, wrong) = run(Some(9)).await.unwrap();
    let (simulated, same) = run(None).await.unwrap();
    let (declined, text) = run_attempt(
        Conversation { selected: None },
        "items",
        TextOnly,
        Disabled,
        Journal::new(2),
    )
    .await
    .unwrap();
    let (unavailable, claim) = run_attempt(Claim, None, TextOnly, Disabled, Journal::new(3))
        .await
        .unwrap();
    assert_eq!(answer, Ok("seven".into()));
    assert_eq!(answer, wrong);
    assert_eq!(answer, same);
    assert_eq!(answer, text);
    assert_eq!(answer, claim);
    assert_eq!(observed_value(&observed), Some(7));
    assert_eq!(observed_value(&contradiction), Some(9));
    for journal in [&simulated, &declined, &unavailable] {
        assert_eq!(observed_value(journal), None);
    }
    assert_eq!(declined.attempt, 2);
    assert_eq!(
        declined.events,
        [
            Event::Reported(Report::Selected(None)),
            Event::Model("text-only", vec![]),
        ]
    );
    assert_eq!(unavailable.attempt, 3);
    assert_eq!(unavailable.events, [Event::Reported(Report::Unavailable)]);
}

#[tokio::test]
async fn a_runtime_cannot_hide_execution_or_recording_errors() {
    let (journal, response) = run_attempt(
        Claim,
        Some(call("c", 3)),
        TextOnly,
        Stub { read_back: None },
        Journal::new(4),
    )
    .await
    .unwrap();
    assert_eq!(
        response,
        Err(AttemptError::Execution("unapproved item".into()))
    );
    assert_eq!(
        journal.events,
        [Event::Requested("c".into(), json!({"item": 3}))]
    );

    // This call would fail the environment's name assertion if dispatched.
    let invalid = ToolRequest {
        name: "other".into(),
        ..call("", 1)
    };
    let (journal, response) = run_attempt(
        Claim,
        Some(invalid),
        TextOnly,
        Stub { read_back: None },
        Journal::new(5),
    )
    .await
    .unwrap();
    assert_eq!(
        response,
        Err(AttemptError::Recording("missing call id".into()))
    );
    assert!(journal.events.is_empty());
    let invalid = run_attempt(Claim, None, TextOnly, Disabled, Journal::new(0)).await;
    assert_eq!(
        invalid,
        Err(AttemptError::Recording("unknown attempt".into()))
    );
}

#[tokio::test]
async fn abandoning_a_pending_call_keeps_the_request_and_blocks_success() {
    struct Stalled;
    impl ExecutionEnvironment for Stalled {
        type Capture = Capture;

        async fn invoke(
            &mut self,
            _: &ToolRequest,
            _: Option<&str>,
        ) -> Result<(ToolOutput, Capture), String> {
            std::future::pending().await
        }
    }

    let (journal, response) = run_attempt(
        Claim,
        Some(call("a", 1)),
        TextOnly,
        Stalled,
        Journal::new(6),
    )
    .await
    .unwrap();
    assert_eq!(response, Err(AttemptError::Interrupted));
    assert_eq!(
        journal.events,
        [Event::Requested("a".into(), json!({"item": 1}))]
    );
}
