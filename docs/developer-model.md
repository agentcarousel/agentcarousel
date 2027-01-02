# Developer reference

[Scribe quickstart](quick-start.md) · [Agent actions](agent-testing.md) · [Project setup](first-visit.md) · [CLI reference](cli.md) · [CI](ci.md)

A **Project** holds configuration and history. Its **Target** is a skill, agent or system. A **Suite** orders **Tests**. A **Run** executes the selection. Each **Result** describes one test execution and its evidence.

The [domain model](domain.md) defines the rules for definitions, execution and evidence. Read the pinned contract with `agc robots domain`. See the [local SQLite data model](data-model.md) for tables, keys and relationships.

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
| Target and Binding | Pin a skill host and instructions or an agent’s trusted integration digest. Mixed bindings fail. System composition and explicit stdio have no executor here. |
| Channel and Availability | Response, tools, judge, selection, script, files or state. Missing means unknown. Every assertion needs support. |
| Suite and Test | Nonempty ordered tests with distinct IDs and revisions. `Test::new` validates and freezes Definition. |
| Definition | Name, messages ending in a user turn, inert fixtures, Setup (unbound, load skill or agent session) and at least one Assertion. Rust `Reply`, `Tool` and `ForbidTool` map to `expect.response`, `expect.tools` and `forbid.tools`. |
| Assignment and Source | `Project::select` checks labels and members. Links pin target and test revisions, relative path, raw digest and one-based line. Review stale links again. |
| Approval and Run | `Approval::bind` consumes approval for one mode and positive repeat count. Drift requires fresh review. |
| TestResult and ResultTest | `Run::result` checks one-based position and repetition, mode, status and evidence class. Reject an aggregate status for one trial, missing evidence for a pass, and a tool pass supported only by a claim or simulation. A historical case ID alone cannot identify a revision. Unknown trial and origin stay absent. |
| Error | Correct invalid definitions or ambiguous references. Choose a supported binding, restore trust or review moved sources and changed plans. For a missing capability, check the named channel and assertion before retrying. |

Try the [Rust example](../crates/agentcarousel/tests/developer_model.rs) with cached dependencies. It accepts a greeting and rejects a tool requirement on a response-only adapter.

```sh
cargo test --frozen -p agentcarousel --test developer_model -- --nocapture
```

[Authoring](authoring.md) · [Planning](run-planning.md) · [Replay](offline.md) · [Results](results.md) · [Terminal](terminal-output.md) · [Assurance code map](assurance-code-map.md)
