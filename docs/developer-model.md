# Review a target and its tests

A project selects a target and an ordered suite. Review that selection before
creating a run. A result describes one test in one repetition and mode.

## Carouseling in Proving Grounds

Proving Grounds is the evaluation workspace. Carouseling repeats a fixed
selection so you can compare the same work across runs. These names describe
the same units in the CLI and the workspace.

| Developer term | Evaluation term |
| --- | --- |
| Ordered selection of test versions | Track |
| One run of the approved plan | Spin |
| One repetition across the track | Rotation |
| One test execution at a position, repetition and mode | Trial |
| Another worker attempt on that trial | Retry, with no new sample |
| Chosen comparison run with frozen conditions | Baseline |

A project can reuse a suite across target revisions. Check the assignment,
observability and grants again. A result belongs to the original run.
Keep later reviews separate.

## Follow a test through Rust

| Stage | Producer and consumer |
| --- | --- |
| Author | [read](../crates/agentcarousel/src/cli/authoring/mod.rs) validates YAML or JSON into Preview or Issue. [Review](../crates/agentcarousel/src/cli/authoring/review.rs) seals versions. [Assertions](authoring.md#rust-evaluator) prepare a check for available evidence. |
| Run | [Planning](run-planning.md) resolves runnable fixtures or directory tests into a Plan. Dispatch records each Trial. [Offline replay](offline.md) checks a pinned Bundle without dispatch. |
| Inspect | [Grid](../crates/agentcarousel/src/core/reliability.rs) settles executions into a Report. [Saved](../crates/agentcarousel/src/cli/browse.rs) exposes checked history. [Progress](../crates/agentcarousel/src/cli/workflow.rs) counts work while it runs. |
| Compare | [Scope](../crates/agentcarousel/src/cli/compare/scope.rs) matches compatible results. [Results](results.md) describes JSON fields, archive export and verification. |

## Try the local views

Use [the Rust example](../crates/agentcarousel/tests/developer_model.rs)
with cached dependencies. It initializes two separate projects through the CLI,
reviews their local views and never calls a model or executes an adapter.

```sh
cargo test --frozen -p agentcarousel --test developer_model -- --nocapture
```

The following synthetic examples show a review and a rejection. The example supplies one user message, one exact reply and no fixtures.
Loading the skill prepares the test. Only the reply answers the assertion.

```text
  Target                greeting@2
  Suite                 greetings@1
Test · Greet by name
  Input                 Say hello to Neema.
  Expect                Reply exactly “Hello, Neema!”
  Setup                 Load the skill
```

Replace the reply check with a required tool on a reply-only adapter.
Selection stops before review.

```text
Cannot evaluate “Recent delivery delay”

This test requires observable tool calls.
The selected adapter exposes replies only.

  Required capability   tools
  Affected assertion    expect.tools.lookup_shipment

Choose a target that records tool calls.
```

## Rust interfaces

[cli::developer](../crates/agentcarousel/src/cli/developer.rs) provides local
views for callers. The Rust variants `Reply` and `Tool` refer to
`expect.response` and `expect.tools` in [authored files](authoring.md).
A capability error identifies the missing channel and affected check.
Only the host supplies the scoped inventory, normalized bytes, observations,
reviewed source links and user decision. No field below grants execution.

| Value | Required input and meaning | Rejection and recovery |
| --- | --- | --- |
| Project | Call current at the existing CLI project root with a stable ProjectId. Keeps the workspace and config digest. | Fix the configuration or reload the project after a change. |
| Revision | Separate TargetId, SuiteId or TestId and corresponding revision key. Version is a positive display number. SHA-256 hashes cover original and normalized bytes separately. Test hashes use local typed JSON. | Reject blank or padded keys. Resolve a unique name@version. Keep stable identity through renames and review changed bytes again. |
| Target | Skill with a pinned host and exact SKILL.md content, agent with a trusted framework integration digest, or a separate system composition. | Mixed bindings fail decoding. Systems and explicit stdio have no binding here. Review agent trust separately. |
| Channel and Availability | Reply, tools, judge, selection, script, files and state can be supported, unavailable or unknown. Missing means unknown. | Require support for every assertion. Choose a binding that observes the behavior. |
| Suite and Test | Supply a nonempty ordered list with distinct test IDs and revisions. Test::new checks Definition and freezes it. | Reject repeated members, empty input and setup alone. Correct and version the definition again. |
| Definition | Name, ordered messages ending in a user turn, named inert fixture bytes (empty map allowed), setup (unbound, load skill or agent session) and one or more assertions (exact reply, required or forbidden tool). | Match setup to the binding. Keep source coordinates and permissions outside the definition. |
| Source and Assignment | Project::select checks both labels and all members. Each link pins target and test revisions, a relative UTF-8 file, raw SHA-256 and a one-based line. Supply an empty list when no links apply. | Correct invalid paths, stale hashes and missing lines. Review moved links again. The host owns completeness and relevance. |
| Approval and Run | Review one mode (instructions, simulated or real) and a positive total repetition count. Approval::bind consumes one approval and rechecks current inputs to create a spin. | Decline or drift stops binding. Resolve and review again. Local execution still requires the existing [permission checks](../crates/agentcarousel/src/runtime/permissions.rs). |
| TestResult | Run::result projects the run ID, test revision, one-based position and repetition, mode, CaseStatus and recorder EvidenceClass. A retry belongs to the same trial. | Reject out-of-plan coordinates. The view does no scoring or retry settlement. Preserve observed, independently verified, simulated, agent-reported, unobserved and untested evidence separately. |

Use historical with a stored core::Run. The view preserves case_id and status
in stored order and leaves trial and origin absent. Keep the original record
for traces and evidence verification. See [command migration](command-migration.md) for current invocations.
