# AgentCarousel domain model 1.0.0

Define what a target should do, repeat the same tests and keep evidence for each result. A perfect record describes the runs you observed. It cannot guarantee the next outcome.

Use `agc robots domain` for the [contract](../crates/agentcarousel/schemas/domain/v1/contract.json), `agc robots domain schema` for the [trial schema](../crates/agentcarousel/schemas/domain/v1/trial.schema.json) and `agc robots domain examples` for accepted and rejected sequences. All three work offline.

## Define the behavior

A project groups configuration, assignments, history and baselines. Keep stable IDs separate from names, revisions and content hashes.

| Concept | Rule |
| --- | --- |
| Skill | A host loads instructions and optional resources. Loading establishes setup only. |
| Agent | A program or service runs through an adapter that declares what it can observe. No skill file is required. |
| Target | Bind one exact subject revision to its host, adapter or composition. Reject ambiguous bindings. |
| Requirement | Link an obligation to an author decision or source revision, digest and location. Recheck moved sources. |
| Test | Give a scenario inputs, setup, conditions and at least one observable assertion. Changing an assertion creates a new revision. |
| Suite | Pin the test revisions and order independently of the target. |
| Carousel | Define selection, repetitions and comparison policy. Resolve the ordered tests into a track for each run. |

For “look up the shipment before opening a trace,” inspect the calls and their order. A simulated order sets up the test. The agent’s claim alone cannot prove a lookup.

[Write a suite](reference.md#write-a-test) or [review existing tests](reference.md#project-setup) before assisted design. Preserve original tests and flag duplicates or conflicts. A standalone agent accepts `agent-session` and rejects `direct-load`. Send the input to the target and keep expected answers with the evaluator.

## Run the plan

[Preview](reference.md#run-options) the target, track, inputs, evaluators, destinations, modes, limits and permissions. A preview starts no work. Changing the digest invalidates approval. Recheck permission on every attempt.

One approved run is a **spin**. A **rotation** covers the track once. A **trial** has a run ID, one-based position and repetition, and a mode. A retry changes the attempt only.

| Current state | Event | Next state |
| --- | --- | --- |
| Planned or retryable | Dispatch the next attempt under current authority | Running |
| Planned or retryable | Refuse the next dispatch | Review required, with no additional attempt |
| Running | Retry an infrastructure failure | Retryable if budget remains, otherwise interrupted |
| Running | Accept the current result once | Settled, including a failed evaluation |
| Running | Cancel work | Cancelled |

[Lifecycle](../crates/agentcarousel/src/core/domain.rs) requires a nonblank run ID, positive coordinates and a positive attempt limit. Pass the next attempt number for dispatch or refusal and the current number otherwise. Invalid transitions leave state unchanged. Workers also check the plan, lease, expiry and cancellation.

This sequence yields one result from two attempts. A second settlement or a late result from attempt 1 fails.

```json
{
  "version": "1.0.0",
  "key": {"run": "r1", "position": 1, "repetition": 2, "mode": "instructions"},
  "limit": 2,
  "events": [
    {"event": "dispatch", "attempt": 1},
    {"event": "retry", "attempt": 1},
    {"event": "dispatch", "attempt": 2},
    {"event": "settle", "attempt": 2}
  ]
}
```

The schema checks shape. Replay the events to check behavior. `rejectedAt` counts from one.

## Check the evidence

- Link each result to its observation, criterion, reason and limits. A prohibited call fails even with a correct reply. Proving absence requires complete observation. A simulated tool result cannot prove a real effect.
- Preserve failures and original records within the [authorized scope](inference-history.md). Keep later reviews separate. [Verify archives](reference.md#export-and-verify-a-run) and check the behavioral verdict separately.
- Count each planned trial once, including missing, pending, cancelled, interrupted and skipped work. Separate filtered tests, fixture checks, recorded answers and fresh results. Compare full runs under matching conditions.

For two tests repeated three times, one failure gives **5/6 [83.3%] executions passed** and **1/2 [50%] tests passing every repetition**. A retry adds no sample. Inconsistency requires both pass and fail in comparable repetitions of one mode.

## Change the contract

Version the domain, suite, archive and CLI independently. Update the contract, [Rust types](reference.md#execution-and-evidence), schemas, examples, [assurance map](assurance-code-map.md) and consumer checks together. Document compatibility and rollback. Give incompatible meanings a new version, reject unsupported versions and preserve original evidence.

```sh
cargo test --locked --test domain
cargo test --locked --test developer_model --test authored_suites --test authored_assertions --test run_plan --test reliability --test assurance_evidence
```
