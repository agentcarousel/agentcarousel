# Follow one agent attempt

A request tells you what the agent asked for. A result tells you what the tool returned. The final reply tells you what the agent claimed.

AGC keeps these three events separate. Each attempt gets an ID so one run cannot take credit for another.

## Where to connect each integration

Start in [`src/runtime/`](../crates/agentcarousel/src/runtime/). In `project/`, follow `command.rs` to `pipeline.rs` and `attempt.rs`. For scoring and verification, compare `score.rs` with `evidence.rs`.

| Task | Code |
|---|---|
| Start an attempt | `AgentRuntime::run` and `Session` in `contracts.rs` |
| Ask the model | `ModelProvider::exchange` in `contracts.rs` |
| Read ADK or HTTP messages | `Channel::receive` in `project/protocol.rs` |
| Check approval | `ExecutionSpec`, `ExecutionPlan` and `ExecutionReviewer` in `permissions.rs` |
| Run an approved tool | `ExecutionEnvironment` in `contracts.rs` and `Controlled` in `execution.rs` |
| Check the outcome | `Recorder` and `verify_outcomes` in `recorder.rs` |
| Match events to the attempt | `AttemptEvidence::bind` in `observations.rs` |

## Follow a call through the session

1. Create a `Recorder` for the expected `AttemptIdentity`. Pass it to `run_attempt`. Keep expected answers and approvals outside the agent.
2. Use `report` for the agent’s account of skill selection and loading. Record each separately. Use `Unavailable` for a hidden choice. Use `Declined` only if you observed a decision.
3. Use `consult` for the full conversation and tool definitions. The recorder saves the proposed calls before dispatch. Give each call a unique ID. Reserve `model/` for model exchanges.
4. Use `submit` to request a tool. Changing arguments under the same ID stops the attempt. Return any denial to the model. Keep the original ID if the tool never answers.
5. Only the trusted host can approve a plan. Run its exact files in Docker. Keep simulated results separate from actual output.
6. Check the last event. A record can describe a failed attempt. Give `verify_outcomes` the expected identity and a check. Return `Some(true)` for a match, `Some(false)` for a violation or `None` for no check. Missing checks earn no credit.

[Find the checks in the assurance map](assurance-code-map.md#how-do-runtime-observations-fit-together) or run them offline.

```sh
cargo test --locked -p agentcarousel --all-features --lib runtime::
cargo test --locked -p agentcarousel --all-features --test compatibility_018 --test execution_permissions --test agent_adapter
```
