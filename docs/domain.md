# AgentCarousel domain model 1.0.0

AgentCarousel tests whether a target does what it should under stated conditions. Define the behavior, run the same checks repeatedly and keep enough evidence for someone else to examine the result. A perfect record describes the observations within that scope. It cannot guarantee the next outcome.

| Layer | Question | Owning contract |
| --- | --- | --- |
| Definition | What behavior do we require, and from which target? | [Suite format](authoring.md), [definitions](../crates/agentcarousel/schemas/domain/v1/contract.json) and [checked Rust types](developer-model.md) |
| Execution | What may run, in what order, and what counts once? | [Planning](run-planning.md), [trial lifecycle](../crates/agentcarousel/src/core/domain.rs) and [conformance schema](../crates/agentcarousel/schemas/domain/v1/trial.schema.json) |
| Evidence | What was observed, how was it evaluated and how can someone check it? | [Original records](results.md), [archive schemas](../crates/agentcarousel/schemas/assurance/) and [Rust verification](../crates/agentcarousel/src/cli/verify.rs) |

Read the installed rules offline with `agc robots domain`. Use `agc robots domain schema` for the trial input shape and `agc robots domain examples` for synthetic sequences and required results. These commands need no project, model or account.

## 1. Definition

A project groups configuration, assignments, history and chosen baselines. Keep stable identity separate from the version, display name and content digest. A change to execution inputs requires a new review. A rename alone cannot establish continuity.

| Concept | Meaning | Invariant |
| --- | --- | --- |
| Skill | Instructions and optional resources supplied to a host | The host is part of the execution binding. Direct loading establishes setup only. |
| Agent | An independently runnable program or service reached through an adapter | A standalone agent needs no skill. The adapter declares what it can observe. |
| Target | The exact subject revision and its host, adapter or composition | Resolve one binding. Refuse ambiguous or unsupported combinations. |
| Requirement | A versioned obligation with a source or explicit author decision | Keep the mapping to a source revision, digest and location separate from the reusable test. Recheck moved sources. |
| Test | A scenario with inputs, setup, applicable conditions and observable assertions | At least one behavioral check is required. Changing an assertion changes the test version. |
| Suite | A versioned, ordered collection of test revisions | Pin members and order independently of the target. A new target can reuse the same suite. |
| Carousel | A reusable definition of scope, selection, repetitions and comparison policy | Resolve a fixed track of test versions before each run. An evidence collection has a separate identity. |
| Evaluation | Applying the pinned criteria to observations from a trial | Record each decision, reason, origin and limitation. A correct reply cannot excuse a prohibited action. |

For example, a requirement might say “Look up the shipment before opening a trace.” A simulated order is setup. The observable calls and their order determine whether the agent met the requirement. “I looked it up” can establish what the agent said. It cannot establish a call.

Use [authored YAML or JSON](authoring.md) interchangeably. A greeting with `expect.response: Hello!` is valid. A direct load with no assertion fails. Before assisted design, review all applicable tests, preserve their original versions and record duplicates or conflicts. Zero new tests is a valid decision. Review proposals separately from permission to execute them.

The contract's `authoring` section pins the supported setup combinations, required fields, severities and a synthetic suite. For example, a standalone agent accepts `agent-session` and rejects `direct-load`. Run `agc robots domain | jq '.authoring.example'` to inspect the suite. Only its input message may reach the target. Its requirement and expected answer stay with the evaluator.

## 2. Execution

Resolve the exact target, track, evaluators, inputs, runtime, destinations, modes, limits and required permissions into a plan. A digest identifies the plan. The owner of each operation checks current authority at dispatch and retry. Preview starts no work. A changed digest invalidates explicit approval. [Local Ollama and CI](run-planning.md) have different approval requirements.

One approved run is a **spin** with its own ID. A **rotation** covers the track once. A **trial** has one key per run, one-based position, one-based repetition and mode. An **attempt** is a worker invocation for that key. A retry changes the attempt only. The caller must check the key against the actual plan.

| Current state | Event | Next state |
| --- | --- | --- |
| Planned or retryable | Dispatch the next attempt under current authority | Running |
| Planned or retryable | Refuse the next dispatch | Review required, with no additional attempt |
| Running | Retry an infrastructure failure | Retryable if budget remains, otherwise interrupted |
| Running | Accept the current result once | Settled, including a failed evaluation |
| Running | Cancel work | Cancelled |

The [machine-readable table](../crates/agentcarousel/schemas/domain/v1/contract.json) defines all allowed transitions. Every other transition fails without changing the trial. A late result from attempt 1 cannot settle attempt 2. Settled, cancelled, interrupted and review-required states are terminal for this lifecycle. Recheck authority in a new run to resume refused work.

`TrialKey` uses positive coordinates. `Lifecycle::new` requires a nonblank run ID and a positive limit including the first attempt. `advance(event, attempt)` returns the new state or a transition error. A dispatch or refusal names the next ordinal. Every other event names the current one. This local scheduler contract grants no access. Distributed workers must also validate lease identity, expiry, cancellation and current grants.

For example, one retry followed by a settlement produces two attempts and one result. A second settlement must be rejected.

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

The schema validates the shape of a single synthetic sequence. Replay the events to validate behavior. Example `rejectedAt` values count from 1. These inputs cannot start a run, submit a verdict or replace an evidence file.

## 3. Evidence

A result links the original observation to the criterion, outcome, reason and limitations. Keep measured, simulated, self-reported and unavailable information distinct. A simulated return cannot prove a real-world effect. Missing evidence earns no pass. Absence of a prohibited action requires complete observation of the relevant boundary.

1. Keep the exact plan and original records. Record later reviews separately. Preserve failures and failed attempts within the authorized retention scope. Measurement permissions are [separate from execution](inference-history.md).
2. Check an exported archive with `agc verify FILE`. For a directory runtime record use `agc verify --runtime run.json --sha256 DIGEST` with the independently retained digest. Treat a mismatch as unusable. Integrity alone proves neither authorship nor a behavioral pass.
3. Inspect the [actual outcome](results.md) and its coverage. Only matched trials earn credit. Planned trials include missing, pending, skipped after planning, cancelled and interrupted work. Keep excluded tests separate. Replay each distinct recording at most once and keep fresh, recorded and fixture populations separate.
4. Compare compatible trials against a fixed original baseline. Disclose changed factors, unmatched coverage and regressions. A focused debugging pass cannot establish improvement across the full suite.

In a synthetic example with two tests repeated three times in one mode, one failure and five passes give **executions passed 5/6 [83.3%]** and **tests passing every repetition 1/2 [50%]**. Retrying one infrastructure failure makes seven attempts. Both denominators stay fixed. A test is inconsistent only if it both passes and fails in comparable repetitions of the same mode.

## Change the contract

The domain version, portable suite version, archive versions and CLI release version advance independently. The Rust evaluator decides behavior and the matching verifier checks original evidence. A service owns its access policy, scheduling, storage and retention. A UI or SDK translates pinned records and preserves unknowns. It cannot invent approvals, revise verdicts or substitute its own denominator.

For a semantic change, update this specification, the versioned machine contract, Rust types, positive and negative examples and [assurance map](assurance-code-map.md) together. Record affected consumers, compatibility, adoption and rollback. Give incompatible meanings a new version. Reject unsupported versions. Keep original records unchanged. A consumer can claim compatibility only after running the same examples and its native boundary tests against the pinned version.

Run the following from the repository root. The first command checks the contract, including rejected transitions. The second checks authoring, real command dispatch with synthetic adapters, reporting and altered evidence.

```sh
cargo test --locked --test domain
cargo test --locked --test developer_model --test authored_suites --test authored_assertions --test run_plan --test reliability --test assurance_evidence
```
