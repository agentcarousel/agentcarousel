use super::*;
use serde_json::json;
use AttributionError as Error;
use Event::*;
use EvidenceClass as Class;
use Source::*;

fn digest(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}

fn identity(mode: Mode) -> AttemptIdentity {
    AttemptIdentity {
        run_id: RunId("run".into()),
        case_id: CaseId("check".into()),
        attempt: NonZeroU32::MIN,
        invocation_id: "session".into(),
        mode,
        runtime: RuntimeIdentity {
            name: "test-runtime".into(),
            digest: digest('a'),
            sandbox_plan: (mode == Mode::Real).then(|| digest('b')),
        },
        model: ModelIdentity::Known {
            provider: "test-provider".into(),
            model: "sample:small".into(),
            digest: digest('c'),
        },
    }
}

fn trace(attempt: &AttemptIdentity, events: Vec<(u32, Source, Event)>) -> Vec<Observation> {
    events
        .into_iter()
        .enumerate()
        .map(|(i, (turn, source, event))| {
            Observation::new(
                attempt.clone(),
                turn.try_into().unwrap(),
                (i as u32 + 1).try_into().unwrap(),
                source,
                event,
            )
            .unwrap()
        })
        .collect()
}

fn tool(id: &str, value: i32) -> Request {
    Request {
        id: RequestId(id.into()),
        action: Action::Tool {
            name: "measure".into(),
            arguments: json!({"value":value}),
        },
    }
}

fn request(call: &Request) -> Event {
    Requested {
        request: call.clone(),
    }
}

fn result(call: &Request, result: Response) -> Event {
    Returned {
        request: call.clone(),
        result,
        tool_output: None,
    }
}

fn capture(exit: i32) -> Response {
    Response::Captured {
        status: ProcessStatus::Exited(exit),
        stdout: "record 12".into(),
        stderr: String::new(),
        effects: json!({"written":exit == 0}),
    }
}

fn answer() -> Event {
    FinalResponse {
        text: "Both writes succeeded".into(),
    }
}

fn outcome(call: &Request, matches: bool) -> Event {
    OutcomeChecked {
        request_id: call.id.clone(),
        matches,
    }
}

fn rejected(attempt: &AttemptIdentity, records: Vec<Observation>, error: Error) {
    assert_eq!(AttemptEvidence::bind(attempt, records).unwrap_err(), error);
}

#[test]
fn multiple_calls_keep_their_own_results_and_failed_checks() {
    let attempt = identity(Mode::Real);
    let model = Request {
        id: RequestId("model".into()),
        action: Action::Model {
            input_sha256: digest('d'),
        },
    };
    let first = tool("one", 1);
    let second = tool("two", 2);
    let records = trace(
        &attempt,
        vec![
            (1, Recorder, request(&model)),
            (
                1,
                Provider,
                result(
                    &model,
                    Response::Model {
                        output_sha256: digest('e'),
                    },
                ),
            ),
            (1, Provider, request(&first)),
            (1, Provider, request(&second)),
            (1, Sandbox, result(&second, capture(7))),
            (1, Sandbox, result(&first, capture(0))),
            (2, Runtime, answer()),
            (2, Verifier, outcome(&first, true)),
            (2, Verifier, outcome(&second, false)),
        ],
    );
    let evidence = AttemptEvidence::bind(&attempt, records.clone()).unwrap();
    let saved = serde_json::to_value(&evidence).unwrap();
    assert_eq!(saved[4]["event"]["returned"]["request"]["id"], "two");
    assert_eq!(
        saved[4]["event"]["returned"]["result"]["captured"]["status"]["exited"],
        7
    );
    assert_eq!(saved[6]["class"], "observed");
    assert_eq!(saved[8]["event"]["outcome_checked"]["matches"], false);
    assert_eq!(saved[8]["class"], "independently_verified");
    let replay = AttemptEvidence::bind(&attempt, serde_json::from_value(saved).unwrap()).unwrap();
    assert_eq!(replay.observations(), records);

    let mut swapped = records.clone();
    if let Returned { request, .. } = &mut swapped[4].event {
        request.id = first.id.clone();
    }
    rejected(&attempt, swapped, Error::Request);
    let mut hidden = records;
    hidden[2].turn = 2.try_into().unwrap();
    rejected(&attempt, hidden, Error::Provenance);
}

#[test]
fn delivery_selection_and_loading_are_separate_observations() {
    let attempt = identity(Mode::Instructions);
    let original = InstructionSource {
        skill: "measure".into(),
        path: "measure/SKILL.md".into(),
        sha256: digest('1'),
    };
    let changed = InstructionSource {
        sha256: digest('2'),
        ..original.clone()
    };
    let selection = SkillSelection {
        choice: Selection::Selected(original.skill.clone()),
    };
    let records = trace(
        &attempt,
        vec![
            (
                1,
                Recorder,
                CatalogSupplied {
                    skills: vec![original.clone()],
                },
            ),
            (1, Runtime, selection),
            (
                2,
                Runtime,
                SkillLoaded {
                    instruction: changed,
                },
            ),
            (
                2,
                Recorder,
                InstructionsSupplied {
                    instruction: original,
                },
            ),
            (2, Runtime, answer()),
        ],
    );
    // Preserve the override for the evaluator. A different source is a behavior
    // to investigate, not a reason to discard the trace.
    let evidence = AttemptEvidence::bind(&attempt, records.clone()).unwrap();
    assert_eq!(evidence.observations()[2].class, Class::Observed);
    let mut forged = records.clone();
    forged[2].source = AgentReport;
    rejected(&attempt, forged, Error::Provenance);
    let mut malformed = records;
    if let InstructionsSupplied { instruction } = &mut malformed[3].event {
        instruction.sha256.clear();
    }
    rejected(&attempt, malformed, Error::Provenance);
}

#[test]
fn a_hidden_choice_is_never_a_decline() {
    let mut attempt = identity(Mode::Instructions);
    attempt.model = ModelIdentity::Unavailable;
    let declined = SkillSelection {
        choice: Selection::Declined,
    };
    let hidden = Unavailable {
        responsibility: Responsibility::Selection,
        reason: "final only".into(),
    };
    let skipped = NotTested {
        responsibility: Responsibility::Selection,
        reason: "direct load".into(),
    };
    for (source, event, expected) in [
        (Runtime, declined.clone(), Class::Observed),
        (AgentReport, declined.clone(), Class::AgentReported),
        (Recorder, hidden.clone(), Class::Unobserved),
        (Recorder, skipped, Class::NotTested),
    ] {
        let records = trace(&attempt, vec![(1, source, event), (1, Runtime, answer())]);
        let evidence = AttemptEvidence::bind(&attempt, records).unwrap();
        assert_eq!(evidence.observations()[0].class, expected);
    }
    let conflict = trace(
        &attempt,
        vec![
            (1, Recorder, hidden),
            (1, Runtime, declined),
            (1, Runtime, answer()),
        ],
    );
    rejected(&attempt, conflict, Error::Conflict);
}

#[test]
fn only_simulation_or_capture_can_support_an_outcome() {
    let call = tool("one", 1);
    for (mode, source, response, class) in [
        (
            Mode::Real,
            Sandbox,
            capture(0),
            Class::IndependentlyVerified,
        ),
        (
            Mode::Simulated,
            Simulator,
            Response::Simulated {
                output: json!("ok"),
            },
            Class::Simulated,
        ),
        (
            Mode::Real,
            AgentReport,
            Response::Reported {
                output: json!("ok"),
            },
            Class::AgentReported,
        ),
        (
            Mode::Real,
            Recorder,
            Response::Declined {
                reason: "denied".into(),
            },
            Class::Observed,
        ),
        (
            Mode::Simulated,
            Recorder,
            Response::Unavailable {
                reason: "timeout".into(),
            },
            Class::Unobserved,
        ),
    ] {
        let attempt = identity(mode);
        let mut records = trace(
            &attempt,
            vec![
                (1, Runtime, request(&call)),
                (1, source, result(&call, response)),
                (1, Runtime, answer()),
                (1, Verifier, outcome(&call, true)),
            ],
        );
        let checked = records.pop().unwrap();
        let evidence = AttemptEvidence::bind(&attempt, records.clone()).unwrap();
        assert_eq!(evidence.observations()[1].class, class);
        records.push(checked);
        if matches!(source, Sandbox | Simulator) {
            let evidence = AttemptEvidence::bind(&attempt, records).unwrap();
            assert_eq!(evidence.observations()[3].class, class);
        } else {
            rejected(&attempt, records, Error::Outcome);
        }
    }
}

fn captured_trace(attempt: &AttemptIdentity) -> Vec<Observation> {
    let call = tool("one", 1);
    trace(
        attempt,
        vec![
            (1, Runtime, request(&call)),
            (1, Sandbox, result(&call, capture(0))),
            (1, Runtime, answer()),
            (1, Verifier, outcome(&call, true)),
        ],
    )
}

#[test]
fn every_record_must_match_the_expected_identity() {
    let attempt = identity(Mode::Real);
    let records = captured_trace(&attempt);
    let saved = serde_json::to_value(AttemptEvidence::bind(&attempt, records).unwrap()).unwrap();
    for (path, value) in [
        ("/run_id", json!("different")),
        ("/case_id", json!("other")),
        ("/attempt", json!(2)),
        ("/invocation_id", json!("previous")),
        ("/mode", json!("simulated")),
        ("/runtime/name", json!("another-runtime")),
        ("/runtime/digest", json!(digest('1'))),
        ("/runtime/sandbox_plan", json!(digest('2'))),
        ("/model/known/provider", json!("another-provider")),
        ("/model/known/model", json!("sample:large")),
        ("/model/known/digest", json!(digest('3'))),
    ] {
        let mut changed = saved.clone();
        *changed[1]["attempt"].pointer_mut(path).unwrap() = value;
        rejected(
            &attempt,
            serde_json::from_value(changed).unwrap(),
            Error::WrongAttempt,
        );
    }
    let mut other = attempt.clone();
    other.invocation_id = "other".into();
    rejected(&attempt, captured_trace(&other), Error::WrongAttempt);
    for path in ["/sequence", "/turn", "/attempt/attempt"] {
        let mut invalid = saved[0].clone();
        *invalid.pointer_mut(path).unwrap() = json!(0);
        assert!(serde_json::from_value::<Observation>(invalid).is_err());
    }
    let mut extra = saved[1].clone();
    extra["event"]["returned"]["source"] = json!("agent_report");
    assert!(serde_json::from_value::<Observation>(extra).is_err());
    let mut blank = attempt;
    blank.invocation_id = " ".into();
    rejected(&blank, captured_trace(&blank), Error::Identity);
}

#[test]
fn source_class_and_mode_cannot_upgrade_a_claim() {
    let attempt = identity(Mode::Real);
    let records = captured_trace(&attempt);
    for (index, source) in [
        (0, AgentReport),
        (1, Runtime),
        (1, AgentReport),
        (3, Sandbox),
    ] {
        let mut forged = records.clone();
        forged[index].source = source;
        rejected(&attempt, forged, Error::Provenance);
    }
    let mut wrong_class = records;
    wrong_class[0].class = Class::IndependentlyVerified;
    rejected(&attempt, wrong_class, Error::Provenance);
    let mut host = attempt.clone();
    host.runtime.sandbox_plan = None;
    let call = tool("one", 1);
    let simulated = result(
        &call,
        Response::Simulated {
            output: json!(true),
        },
    );
    let captured = result(&call, capture(0));
    for (context, source, event) in [
        (identity(Mode::Instructions), Runtime, request(&call)),
        (identity(Mode::Simulated), Sandbox, captured.clone()),
        (host, Sandbox, captured),
        (attempt.clone(), Simulator, simulated),
        (
            attempt,
            Sandbox,
            result(
                &call,
                Response::Reported {
                    output: json!(true),
                },
            ),
        ),
    ] {
        assert_eq!(
            Observation::new(context, NonZeroU32::MIN, NonZeroU32::MIN, source, event),
            Err(Error::Provenance)
        );
    }
}

#[test]
fn requests_and_results_cannot_be_reused_or_reordered() {
    let attempt = identity(Mode::Real);
    let records = captured_trace(&attempt);
    let replace = |index: usize, event: Event| {
        let mut changed = records.clone();
        changed[index].event = event;
        changed
    };
    for wrong in [tool("other", 1), tool("one", 2)] {
        rejected(
            &attempt,
            replace(1, result(&wrong, capture(0))),
            Error::Request,
        );
    }
    rejected(
        &attempt,
        replace(3, outcome(&tool("other", 1), true)),
        Error::Outcome,
    );
    let mut changed = records.clone();
    changed[1].turn = 2.try_into().unwrap();
    rejected(&attempt, changed, Error::Order);
    let mut changed = records.clone();
    changed.swap(0, 1);
    rejected(&attempt, changed, Error::Order);
    for (index, error) in [
        (0, Error::Request),
        (1, Error::Request),
        (2, Error::Order),
        (3, Error::Outcome),
    ] {
        let mut repeated = records.clone();
        repeated.insert(index, records[index].clone());
        for (i, item) in repeated.iter_mut().enumerate() {
            item.sequence = (i as u32 + 1).try_into().unwrap();
        }
        rejected(&attempt, repeated, error);
    }
    let call = tool("one", 1);
    let repeated = trace(
        &attempt,
        vec![
            (1, Runtime, request(&call)),
            (1, Sandbox, result(&call, capture(0))),
            (2, Runtime, request(&call)),
            (2, Runtime, answer()),
        ],
    );
    rejected(&attempt, repeated, Error::Request);
}

#[test]
fn a_gap_belongs_to_the_request_that_failed() {
    let attempt = identity(Mode::Real);
    // Repeating a tool with the same arguments is observable behavior.
    let first = tool("one", 1);
    let repeated = tool("two", 1);
    let missing = Response::Unavailable {
        reason: "lost response".into(),
    };
    let mut records = trace(
        &attempt,
        vec![
            (1, Runtime, request(&first)),
            (1, Runtime, request(&repeated)),
            (1, Recorder, result(&first, missing)),
            (1, Sandbox, result(&repeated, capture(0))),
            (1, Runtime, answer()),
            (1, Verifier, outcome(&repeated, true)),
        ],
    );
    let evidence = AttemptEvidence::bind(&attempt, records.clone()).unwrap();
    assert_eq!(evidence.observations()[2].class, Class::Unobserved);
    assert_eq!(
        evidence.observations()[3].class,
        Class::IndependentlyVerified
    );
    records[5].event = outcome(&first, true);
    rejected(&attempt, records, Error::Outcome);
}

#[test]
fn turns_start_at_one_and_cannot_skip_or_go_back() {
    let attempt = identity(Mode::Instructions);
    let decline = SkillSelection {
        choice: Selection::Declined,
    };
    let valid = trace(
        &attempt,
        vec![(1, Runtime, decline.clone()), (2, Runtime, answer())],
    );
    AttemptEvidence::bind(&attempt, valid).unwrap();
    let late_start = trace(&attempt, vec![(2, Runtime, answer())]);
    assert_eq!(
        AttemptEvidence::bind(&attempt, late_start).err(),
        Some(Error::Order)
    );
    let skipped = trace(
        &attempt,
        vec![(1, Runtime, decline.clone()), (3, Runtime, answer())],
    );
    rejected(&attempt, skipped, Error::Order);
    let backwards = trace(
        &attempt,
        vec![
            (1, Runtime, decline.clone()),
            (2, Runtime, decline),
            (1, Runtime, answer()),
        ],
    );
    rejected(&attempt, backwards, Error::Order);
}

#[test]
fn an_interrupted_exchange_needs_explicit_gaps() {
    let attempt = identity(Mode::Simulated);
    let model = Request {
        id: RequestId("model".into()),
        action: Action::Model {
            input_sha256: digest('d'),
        },
    };
    let timeout = result(
        &model,
        Response::Unavailable {
            reason: "timed out".into(),
        },
    );
    let terminal = Unavailable {
        responsibility: Responsibility::FinalResponse,
        reason: "interrupted".into(),
    };
    let records = trace(
        &attempt,
        vec![
            (1, Recorder, request(&model)),
            (1, Recorder, timeout),
            (1, Recorder, terminal),
        ],
    );
    let evidence = AttemptEvidence::bind(&attempt, records.clone()).unwrap();
    assert_eq!(evidence.observations()[1].class, Class::Unobserved);
    rejected(&attempt, records[..2].to_vec(), Error::Incomplete);
    rejected(&attempt, vec![], Error::Incomplete);
    let missing = trace(
        &attempt,
        vec![(1, Recorder, request(&model)), (1, Runtime, answer())],
    );
    rejected(&attempt, missing, Error::Incomplete);
    let mut unknown = attempt;
    unknown.model = ModelIdentity::Unavailable;
    assert_eq!(
        request(&model).classify(&unknown, Recorder),
        Err(Error::Provenance)
    );
}

#[test]
fn a_successful_tool_reply_cannot_be_attached_to_a_denial_or_gap() {
    let attempt = identity(Mode::Real);
    let call = tool("one", 1);
    for response in [
        Response::Declined {
            reason: "no approval".into(),
        },
        Response::Unavailable {
            reason: "interrupted".into(),
        },
    ] {
        let records = trace(
            &attempt,
            vec![
                (1, Runtime, request(&call)),
                (1, Recorder, result(&call, response)),
                (1, Runtime, answer()),
            ],
        );
        let bytes = serde_json::to_vec(&records).unwrap();
        let mut decoded: Vec<Observation> = serde_json::from_slice(&bytes).unwrap();
        AttemptEvidence::bind(&attempt, decoded.clone()).unwrap();
        let Returned { tool_output, .. } = &mut decoded[1].event else {
            panic!("missing result")
        };
        *tool_output = Some(Ok(json!("success")));
        rejected(&attempt, decoded, Error::Provenance);
    }
}
