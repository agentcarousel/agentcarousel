# Follow one agent attempt

AGC records what the agent asked for, what the execution environment did and what the agent told the user. The evaluator can then check the reply against the recorded result.

Create a fresh `Recorder` with the expected `AttemptIdentity`. Pass it to `run_attempt` with the runtime, input, provider and execution environment. The runtime receives only its input and a session. Leave reviewed answers, approval state and outcome checks outside the agent.

These are internal interfaces under `crates/agentcarousel/src/runtime/`. Existing adapters, project files, fixtures, CLI commands and saved evidence keep their existing contracts. The offline tests use stand-ins. No production backend is enabled by these interfaces.

## Where to connect each integration

| Owner | Interface and file | Responsibility |
|---|---|---|
| Ollama provider | `ModelProvider::exchange` in `contracts.rs` | Translate full history, tool definitions and correlated results. Return an assistant turn with unique call IDs and optional observed selection. Bind the actual model and digest before the attempt. |
| Standalone skills | `AgentRuntime::run` and `Session` in `contracts.rs` | Supply catalog and instruction fingerprints, report loading and choice separately, consult the model and submit each call. Record a hidden choice as unavailable. |
| Google ADK and Local HTTP | `Session::report` and `submit` in `contracts.rs`, `Capture::reported` in `execution.rs` | Translate protocol events into reports. Keep application claims separate from independent observations. Preserve legacy protocol handling. |
| Discovery and review | `ExecutionSpec`, `ExecutionPlan` and `ExecutionReviewer` in `permissions.rs` | Propose mappings and inspect exact inputs. Only the trusted host may obtain user approval. |
| Execution and Docker | `ExecutionEnvironment` in `contracts.rs`, `Controlled` in `execution.rs` | Supply a disabled or simulated environment, or authorize the current scope and consume only the approved snapshot in a restricted Docker backend. Never execute on the host. Keep backend captures separate from tool output. |
| Evaluation and reporting | `Recorder` and `verify_outcomes` in `recorder.rs`, `AttemptEvidence::bind` in `observations.rs` | Bind ordered events to an independently supplied identity. Compare the captured or simulated result with the reviewed expectation. Preserve source, class, gaps and failed checks when saving and reading records. |

The shared interface owner maintains `mod.rs`, `contracts.rs` and the combined checks in `tests.rs`. Keep integration code in separate modules. Suggested filenames for new work are `ollama.rs` for the provider, `skills.rs` for standalone skills, `protocol.rs` for the shared protocol, `adk.rs` and `http.rs` for the two adapters, `discovery.rs` for static inspection and `docker.rs` for isolated dispatch. Register each module in `mod.rs` when implemented. Keep the existing v1 transports in `../runner/`.

## Follow a call through the session

1. Use `report` for a runtime's account of catalog delivery, loading, instructions or choice. These are agent reports. A provider can supply an observed selection in exchange metadata. If the application hides the decision, report `Unavailable`. An explicit `Declined` requires evidence of a decision.
2. Call `consult` with the full history and tool definitions. Each exchange opens a turn. The recorder fingerprints the input before the provider runs and records its returned calls before dispatch. Reserve the `model/` prefix for model exchanges. Give every tool call a unique ID across the attempt.
3. Use `submit` for a proposed call or an adapter's own distinct call. Changing arguments under an existing ID stops the attempt. A denial returns an error in the tool message. Include that message in the next exchange. An unanswered call retains its original ID and an unavailable result.
4. Inspect the terminal event in `AttemptEvidence`. A successful return from `run_attempt` means a record exists. The record can still describe a failed attempt. Give `verify_outcomes` the expected identity and a reviewed check that returns `Some(true)`, `Some(false)` or `None` when no check applies. A missing check earns no credit. Simulation can support only a simulated check.

See the [assurance map](assurance-code-map.md#how-do-runtime-observations-fit-together) and the offline examples in `tests.rs`. Run `cargo test --locked -p agentcarousel --all-features --lib runtime::` and `cargo test --locked -p agentcarousel --all-features --test compatibility_018 --test execution_permissions --test agent_adapter`.
