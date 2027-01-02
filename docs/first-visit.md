# Set up a project

Start in your skill or agent directory. To try AGC without setup, run `agc run --offline --example`.

## Skill

Save this as `SKILL.md` in an empty directory.

```markdown
---
name: greeter
description: Greet the user.
---
When asked to say hello, respond with exactly "Hello!".
```

Preview the files, then create them.

```sh
agc init --dry-run
agc init --yes
```

For a [scripted skill](../crates/agentcarousel/tests/fixtures/runtime/hello-world/SKILL.md), setup counts scripts without executing them. [Check exit status, stdout and reply](authoring.md#compare-a-report-to-its-source) separately.

## Standalone agent

An agent needs no skill file. For a LangGraph app exposing `graph` in `agent.py`, run these from the app directory.

```sh
agc scan
agc init --framework langgraph --entry agent:graph --dry-run
agc init --framework langgraph --entry agent:graph --yes
agc trust --target local --show
```

Review the files before `--yes` and the integration before granting trust. Install the SDK dependencies in a Python 3.12 `.venv`. To inspect [the example agent](../examples/agents/parcel-desk) without executing it, run `agc validate examples/agents/parcel-desk` from the repository root.

## Choose your tests

[Write a suite](authoring.md) or let AGC propose tests. For generated tests, choose a project model with `agc config --local` first.

1. Run `agc discover --include-tests --preview --json`. Inspect sources, existing tests and destination privately. To approve, replace `--preview` with `--approve-sha256 DIGEST`.
2. Run `agc discover --resume ID --preview` with the returned ID. Check coverage and approve the design with its own digest.
3. Run `agc review`. Check conditions, arguments and order. Accept, edit or reject proposals. A test that requires a tool cannot cover a prohibition on that tool.
4. [Review the run](run-planning.md) separately.

## Check discovery coverage

The [inventory](../crates/agentcarousel/src/cli/inventory.rs) includes applicable authored, registered, fixture and pending tests, or the directory suite. Restore missing files and check the selected agent and test count before approval.

| Field | Rule |
| --- | --- |
| `request.pages` or directory `pages` | Ordered origin, digest, revision and definition. Up to 256 tests, 262144 bytes each, eight per page and 524288 encoded bytes per page. |
| `coverage` | One matching revision and nonblank explanation per test in order, up to 512 UTF-8 bytes. Empty coverage fails a nonempty page. Restart after inputs change or receipts go missing. |
| Directory additions | Inspect `agc review --preview`. Supply its digest to `--approve-expectations` or `--reject-additions`. |

[Reader checks](../crates/agentcarousel/tests/first_visit.rs) verify coverage. Acknowledgment alone cannot prove comprehension.
