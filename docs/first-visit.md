# Set up a project

Run `agc run --offline --example` to try a recorded response without setup.

## Skill

Save this as `SKILL.md` in a new directory.

```markdown
---
name: greeter
description: Greet the user.
---
When asked to say hello, respond with exactly "Hello!".
```

```sh
agc init --dry-run
agc init --yes
```

For a [scripted greeting](../crates/agentcarousel/tests/fixtures/runtime/hello-world/SKILL.md), setup counts scripts without running them. [Check exit status, stdout and response](authoring.md#compare-a-report-to-its-source) separately.

## Standalone agent

No skill file is needed. For a LangGraph app exposing `graph` in `agent.py`, run these from the app directory.

```sh
agc scan
agc init --framework langgraph --entry agent:graph --dry-run
agc init --framework langgraph --entry agent:graph --yes
```

Check the preview before using `--yes`. For execution, install the listed SDK dependencies in a Python 3.12 `.venv`. Inspect `agc trust --target local --show` and review the code before granting access.

To check the bundled agent’s fixtures without running it, use `agc validate examples/agents/parcel-desk` from the repository root.

## Choose your tests

[Write tests](authoring.md) and skip discovery, or configure a model with `agc config`. For existing tests, preview the reader request privately.

```sh
agc discover --include-tests --preview --json
```

1. Inspect sources, destination and pages. To approve, replace `--preview` with `--approve-sha256 DIGEST` using the reader hash.
2. Run `agc discover --resume ID --preview` with the returned ID. Check coverage and approve design separately with its own digest.
3. Run `agc review`. Check duplicates and conflicts. Accept, edit or reject additions. [Review execution](run-planning.md) separately.

## Discovery reference

[Inventory](../crates/agentcarousel/src/cli/inventory.rs) includes authored, registered and applicable fixture tests plus pending proposals, or the directory suite. Restore missing files before reading.

For a skill or the local agent, discovery reviews the same fixture tree that a full carousel runs. A portable suite keeps its tests when you rename the project. When you select another configured agent, discovery includes fixtures named for that agent. Check the count before you approve the private test pages.

| Field | Rule |
| --- | --- |
| `request.pages` or directory `pages` | Ordered origin, source digest, revision and definition. Maximum 256 tests, 262144 bytes each, eight per page and 524288 encoded bytes per page. |
| `coverage` | One matching revision and nonblank behavior explanation (≤512 UTF-8 bytes) per test, in order. An empty array fails for a nonempty page. Restart reading after changed inputs or lost receipts. |
| Directory additions | Inspect `agc review --preview`. Supply its digest to `--approve-expectations` or `--reject-additions`. |

[Reader tests](../crates/agentcarousel/tests/first_visit.rs) check coverage. Acknowledgments cannot prove comprehension.

A suggested match for `forbidden:open_trace` must forbid that tool. A test that requires the call cannot cover the prohibition. Check the conditions, arguments and order for each remaining suggestion. Resuming an older register applies this check while preserving the saved reading.
