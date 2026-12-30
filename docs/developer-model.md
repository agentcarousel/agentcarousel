# Developer reference

A **Project** holds configuration and history. Its **Target** is a skill, agent or system. A **Suite** orders **Tests**. A **Run** executes the selection. Each **Result** describes one test execution and its evidence.

## Carouseling in Proving Grounds

Carouseling repeats the same tests under comparable conditions. Proving Grounds is the evaluation workspace.

| Developer term | Evaluation term |
| --- | --- |
| Ordered test versions | Track |
| One run of an approved plan | Spin |
| One repetition across the track | Rotation |
| One test execution per position, repetition and mode | Trial |
| Another attempt on that trial | Retry, with no new sample |
| Chosen comparison run with frozen conditions | Baseline |

## Rust interfaces

[Developer views](../crates/agentcarousel/src/cli/developer.rs) check the selection before execution. They grant no permissions.

| Type | Input and validation |
| --- | --- |
| Project | `current` binds a stable ID to the existing root and configuration digest. Reload after changes. |
| Revision | Separate typed IDs and revision keys, positive display version, original and normalized SHA-256 hashes. Reject blank or padded keys. Resolve one `name@version`. |
| Target | Skill with pinned host and instructions, or agent with trusted integration digest. Mixed bindings fail. Systems and explicit stdio lack bindings here. |
| Channel and Availability | Response, tools, judge, selection, script, files or state. Missing means unknown. Every assertion needs support. |
| Suite and Test | Nonempty ordered tests with distinct IDs and revisions. `Test::new` validates and freezes Definition. |
| Definition | Name, messages ending in a user turn, inert fixtures, setup and assertions. Rust `Reply` and `Tool` map to `expect.response` and `expect.tools`. Setup alone fails. |
| Assignment and Source | `Project::select` checks labels and members. Links pin target and test revisions, relative path, raw digest and one-based line. Review stale links again. |
| Approval and Run | `Approval::bind` consumes approval for one mode and positive repeat count. Drift requires fresh review. |
| TestResult | `Run::result` checks one-based position and repetition, mode, status and evidence class. Historical views leave unknown trial and origin absent. |

Try the [Rust example](../crates/agentcarousel/tests/developer_model.rs) with cached dependencies. It accepts a greeting and rejects a tool requirement on a response-only adapter.

```sh
cargo test --frozen -p agentcarousel --test developer_model -- --nocapture
```

[Authoring](authoring.md) · [Planning](run-planning.md) · [Replay](offline.md) · [Results](results.md) · [Terminal](terminal-output.md) · [Assurance code map](assurance-code-map.md)
