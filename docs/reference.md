# AgentCarousel reference

[Run the demo](../README.md#quick-start) · [Projects](#project-setup) · [Tests](#write-a-test) · [Agents](#test-a-standalone-agent) · [Options](#run-options) · [Results](#compare-runs) · [Troubleshooting](#exit-codes)

`agc run` and `agc carousel` use the same runner. The CLI selects tests, plans repetitions in each mode, checks observations and saves results. A preview starts zero executions. Run `agc help run` for all flags or `agc help advanced` for additional commands.

## Project setup

**Skill.** In an empty directory, save this as `SKILL.md`. Preview the project files with `agc init --dry-run`. Review them before running `agc init --yes`.

```markdown
---
name: greeter
description: Greet the user.
---
When asked to say hello, respond with exactly "Hello!".
```

**Agent.** Run `agc scan` in the app directory. It looks for Python entry points for LangGraph, Google ADK and the OpenAI Agents SDK. Check the detected integration before running code. An agent needs no skill file. For a graph exported as `graph` in `agent.py`, preview `agc init --framework langgraph --entry agent:graph --dry-run`. Replace `--dry-run` with `--yes` to write the files.

| To do this | Use |
| --- | --- |
| Execute fixed checks on replies | A [fixture file](../examples/greeting/suite.yaml) with `cases` and [prepared answers](../examples/greeting/before/answers.json) or a generator |
| Test a skill against a model | [Instructions, project settings and fixtures](../examples/skills/scribe-quickstart) |
| Check tool requests from an app | An [adapter and fixture suite](../examples/agents/parcel-desk/.agc) |
| Review test definitions before connecting a target | An [authored suite](#write-a-test) with `tests` |

### Configuration

`agc config --local` sets project defaults. `agc config` sets user defaults. Inspect them privately with `agc config --show`.

- Project model and endpoint, highest priority first — flags, `AGC_MODEL` and `AGC_ENDPOINT`, `agentcarousel.local.toml`, `agentcarousel.toml`, user settings. Role settings win within a file. Changing providers clears the inherited endpoint. Configure the judge separately.
- Base configuration — `--config FILE` must exist. Otherwise AGC looks for `./agentcarousel.toml` then `~/.config/agentcarousel/config.toml`. Project profiles honor absolute `XDG_CONFIG_HOME`.
- History — `report.history_db` takes precedence over `AGENTCAROUSEL_HISTORY_DB` and the user default. For private examples use a fresh directory and set `AGENTCAROUSEL_WORKLOAD=synthetic` before running. Avoid sharing history, captured responses or reports without review.

### Generate tests from instructions

1. Configure the project model. Run `agc discover --include-tests --preview --json`. Check the sources, [existing tests](../crates/agentcarousel/src/cli/inventory.rs), destination and request body. To send the request, replace `--preview` with `--approve-sha256 DIGEST`.
2. Use the returned ID in `agc discover --resume ID --preview`. Review the proposed coverage and approve the design request with its own digest.
3. Use `agc review` to accept, edit or reject drafts. Check arguments, prohibitions, order and duplicates. Confirm that each existing test revision is accounted for. Missing receipts or changed inputs require a fresh review.

Discovery handles up to 256 existing tests in pages of eight. Each test can occupy 256 KiB and each encoded page 512 KiB. Coverage needs a nonblank explanation of up to 512 UTF-8 bytes per revision, in order. Approval of a test grants no execution rights.

## Write a test

Save `tests/greetings.yaml` under the initialized skill.

```yaml
name: Greetings
tests:
  - name: Greeting
    input: Say hello.
    expect:
      response: Hello!
```

Equivalent `tests/greetings.json`

```json
{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}
```

```sh
agc validate tests/greetings.yaml
agc review --suite tests/greetings.yaml
```

Inspect the normalized definition. Add `--seal TOKEN` with the review digest to record that version. Keep `.agc/suites/` private. Preserve IDs on edits or pass `--bind SUITE,TEST,...` in the new order to both review commands. Assign additions new IDs.

An authored suite supports review and [bundle replay](#offline-inputs). For a fresh run, use runnable fixtures or a directory suite. See the [executable greeting](../examples/greeting/suite.yaml) for the fixture format.

### Evaluate observed behavior

| Check | Evidence required |
| --- | --- |
| `expect.response` | Text or `equals` for exact output. Also `contains`, `matches` (regex), `golden` (fixture ID), `equals_observation`. |
| Structured reply | `field`, `schema` or integer `bounds` on a JSON object. `decision` accepts one allowed label. `satisfies` needs human review. |
| `expect.tools` | Names and optional argument subsets. Default order is a subsequence. Strict order needs complete coverage. Unordered checks ignore order. |
| `forbid.tools` or `forbid.response` | A witnessed forbidden call is critical. Establishing absence requires complete observations. |
| Script, selection, files or state | Observe the exit code, stdout, selection or change independently. Loading a skill only establishes setup. |

For example, `expect: {tools: [lookup_shipment]}` requires a trace. `agc validate --response-only FILE` rejects this expectation with exit 2 before contacting a target. For [scripts](../crates/agentcarousel/tests/fixtures/runtime/hello-world/SKILL.md), use `expect.script` to check `exit` and `stdout`, including final newlines, and `expect.response.equals_observation: script.stdout` to check the reply.

**[Authored format v1](../crates/agentcarousel/src/cli/authoring/mod.rs).** Each test needs `name`, `input` and `expect`. Use text or ordered user and assistant messages ending with a user turn. Optional fields include `id`, `tags`, `condition`, `capabilities` and `requirement`. Generated tests need a requirement. Use `low`, `moderate` (default), `high` or `critical` severity. IDs start with an ASCII letter and allow up to 63 more letters, digits, underscores or hyphens.

Limit UTF-8 files to 256 KiB, 256 entries per container, 24 levels and 8192 characters per string. Omit absent fields. Duplicate keys, nulls, fractions, aliases and unknown fields fail. Read `data.issues` for errors. Indexes start at zero, lines and columns at one.

## Test a standalone agent

The [parcel desk](../examples/agents/parcel-desk) runs a local LangGraph app. Its [adapter](../examples/agents/parcel-desk/.agc/adapters/langgraph.py) supplies simulated carrier responses. Leave `OLLAMA_MODEL = None` for deterministic routing. Review the app and dependencies first. **Application code can access local files and services.**

From the repository root with `agc` on your path, use Python 3.12 on macOS or Linux in a fresh shell.

```sh
work=$(mktemp -d)
cp -R examples/agents/parcel-desk "$work/"
cd "$work/parcel-desk"
export AGENTCAROUSEL_WORKLOAD=synthetic
cat > agentcarousel.toml <<'TOML'
[report]
history_db = "history.db"
TOML
python3.12 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc trust --target local --show
```

Check the entry point and permissions. If you trust this copy, run `agc trust --target local` interactively, then `agc run --repeat 1 --dry-run`. Review all eight executions. Substitute the approved SHA-256 for `DIGEST`.

```sh
agc run --repeat 1 --approve-plan DIGEST
agc show parcel-desk/recent-delay --verbose
agc show parcel-desk/trace-at-cutoff --verbose
```

Expect **8/8 [100%]**. The first case permits only `lookup_shipment`. The second requires `lookup_shipment` followed by `open_trace`, both for `PK-31002`. An observed request alone cannot prove that a carrier acted.

To reproduce a failure with the correct reply, insert this after the `parcel_id` assignment in `review` in the copied [agent.py](../examples/agents/parcel-desk/agent.py).

```python
    if parcel_id == "PK-31001":
        if result.name == "lookup_shipment":
            return request("open_trace", parcel_id)
        return check_back(parcel_id, 46)
```

Review trust again. Preview `agc run --filter recent-delay --repeat 1 --capture-responses --dry-run`. Replace `--dry-run` with `--approve-plan DIGEST` after review. Expect exit 1. Inspect `agc show parcel-desk/recent-delay --verbose` for the prohibited request. Undo the edit, review trust and the full plan again, then rerun all eight cases. Finish with `agc trust --target local --revoke`.

## Run options

`--preview` and `--dry-run` show the plan. Verify the inputs, tools, model, destinations, evaluators and count. Repeat the preview after any change.

- A local Ollama skill can run on loopback after inspection. A forwarded port may reach another machine.
- CI, remote destinations, judges and framework agents need `--approve-plan DIGEST` for the reviewed plan. Never automatically approve a preview. `--ci` stops on missing approval.
- For directory projects inspect `agc review --preview`. Review expectations, request permissions and isolated execution separately. An existing HTTP service cannot receive permission for real execution.

| Option | Effect |
| --- | --- |
| `--repeat N` | Passes per selected test and mode. Overrides `carousel.runs`. Fresh default 5. |
| `--filter TEXT`, `--tag NAME` | Case-sensitive ID or description search, exact tag. Directory tests use kind. |
| `--suite` | Select `fixtures`, a project-relative fixture file or directory `suite.json`. |
| `--tools` | `none`, `simulated` for mock returns or `real` for approved isolated actions. Directory `--mode all` selects all three. |
| `--fail-fast` | Stop at the first unsuccessful execution. Unfinished work remains in the denominator. |
| `--timeout`, `--concurrency` | Fixture timeout in seconds and parallel single passes. Repeated and fail-fast runs follow plan order. |
| `--html FILE`, `--evidence FILE` | Write a report or archive. Choose separate unused paths. |
| `--json`, `--no-color` | Structured output or plain terminal text. Redirecting stdout can select JSON. Progress goes to stderr. |

### Ollama fixture URLs

Use `ollama/MODEL` with the exact installed tag. For skills and discovery use the base server URL with `--endpoint`. For fixture files, set `--generator-endpoint` and optionally `--judge-endpoint` to a full URL ending in `/api/chat` for role messages or `/api/generate` for one prompt. A bare Ollama base defaults to chat. `custom/MODEL` needs the full request URL.

Use HTTP(S) on localhost, loopback or a private IP without credentials, queries, fragments or redirects. AGC sends `think: false` to Ollama for generation and judging. The server controls model residency.

### Fixture integrations

- Select a generator, `--agent-cmd PROGRAM` (inherits your environment) or `--agent-url URL` (HTTPS unless explicitly allowing loopback). The [agent protocol](../crates/agentcarousel/src/runner/agent_adapter.rs) is `agc-agent/1`. Use `--agent-token-env NAME` for bearer credentials.
- `--evaluator` supports `rules`, `golden`, `process`, `judge` and `all`. Review provider credentials, cost and data sent before using a judge. `--judge-recordings` submits saved answers for scoring. A model judging its own output provides no independent review.
- For a supported batch target, preview `agc run FILE --batch --repeat 1 --preview`. Each approved repetition submits one job. Check `agc batch status ID` before retrying. Collect with `agc batch fetch ID`.

### Offline inputs

`--offline` scores local data without starting models, agents, tools, executable checks or judges. These scores measure the supplied evidence only.

| Source | What to supply |
| --- | --- |
| [Fixture mocks](../examples/greeting) | One `agent_response` per `case_id`. For repeated tests supply one per case and repetition. Use `--mock-dir DIR`. |
| [Skill project](../examples/skills/scribe-quickstart/.agc) | Store cases in `.agc/fixtures` and answers in `.agc/mocks`. Use `--suite fixtures`. Runs save history. |
| [Recorded bundle](../crates/agentcarousel/examples/offline) | Run `agc run --offline` inside the bundle. Each original counts once. No history is written. `--repeat` cannot exceed the smallest group. |

For [bundle v1](../crates/agentcarousel/src/cli/authoring/offline.rs), keep `offline.json` and its lowercase SHA-256 pin `offline.sha256` under 256 KiB each. Verify the pin independently. Supply project, target, mode, source (`recorded`, `synthetic` or `mock`), suite and ordered records. `suite_sha256` covers compact UTF-8 JSON with recursively sorted keys. Allow up to 4096 records with unique original IDs, matching messages, a response and consecutive repetition numbers from one per test.

Only recorded originals can carry exhaustive tool evidence. Supply `complete_tools` with the full ordered trace and matching final output. Omit both for partial coverage. Inspect `rescores` and `unused` in JSON.

## Compare runs

`agc history` lists the latest 20 runs. Use `agc show RUN_ID` or `agc show TEST_ID --run RUN_ID --verbose`. Without `--run` only the latest run is searched. Use the same `--config FILE` for SQLite or `--project DIR` for directory records. `--capture-responses` retains extra replies. Scrubbing may miss sensitive content.

```sh
agc compare AFTER --baseline BEFORE --json
agc compare tag BEFORE --name stable
agc compare AFTER --baseline-tag stable
```

Replace `AFTER` and `BEFORE` with full run IDs. To debug just the repaired greeting from the README, run this from the temporary greeting directory.

```sh
agc run suite.yaml --offline --mock-dir after --filter greeting --repeat 1
```

Use full suites for comparisons. Use `--filter` and `--repeat 1` to debug. Project `--require-baseline` requires compatible, verified evidence. When automatic comparison skips a baseline, inspect `comparison_skipped`.

To compare models, preview and run the same fixtures separately with each model. Keep inputs, repetitions, modes, judge and permissions fixed. Inspect `data.scope.conditions`, `full`, `matched`, `changed` and `incomparable`. An unknown serving revision leaves `full` false and `matched` empty even when model names agree. A raw regression can still fail CI. The scores alone cannot attribute a change to the model.

`agc compare` exits 1 for a pass-rate drop above the threshold (default 0.05) or a critical test losing pass rate. Changed judges, incompatible modes or disjoint selections exit 2. Missing eligible pairs exit 5.

### Export and verify a run

```sh
agc export --last 1 --out evidence.tar.gz --json
agc verify evidence.tar.gz
```

Use a full run ID in place of `--last 1` to select a specific run. Keep the original archive and review contents before sharing. `--include-responses` can expose captured replies. Check `conformance`, `signature` and `evaluation` separately. Unsigned evidence cannot establish authorship. For a directory record use `agc verify --runtime run.json` with an optional trusted `--sha256 sha256:HEX`.

### CI and reports

The [copyable workflow](../examples/skill-ci.yml) builds a pinned CLI, runs the fixture check and uploads JSON, HTML and evidence for seven days. Use only shareable synthetic inputs and reports. The [repository workflow](https://github.com/agentcarousel/agentcarousel/actions/workflows/carousel.yml) tests an intentional substitution. Manual `regression` exits 1, `repaired` restores the reply and `all` also checks the parcel skill. Extract `scribe-replay` and run `agc verify regression.tar.gz`.

Read `summary.reliability` on saved fixture runs, `data.summary.reliability` on direct fixture JSON and `reliability` on bundle replay. `passed/planned` counts executions. `perfect/selected` counts tests that passed every repetition in every selected mode. A zero denominator gives no rate. A test is inconsistent when it both passes and fails in one mode. Missing evidence alone stays inconclusive.

### Exit codes

| Code | What to check |
| --- | --- |
| 0 | Command succeeded. Inspect the evaluation too, especially with a severity gate or `verify`. |
| 1 | Inspect failed assertions, a regression or archive integrity. |
| 2 | Check flags, definitions and selections. Run `agc validate FILE`. |
| 3 | Check `agc config --show` and the selected provider. |
| 4 | Check runtime errors, file permissions, reused IDs and existing output files. |
| 5 | Supply missing inputs or an unambiguous ID. |
| 6 | Complete review or supply missing observations. |

### Execution and evidence

The [domain specification](domain.md) defines how plans and results fit together. A **spin** runs one approved plan. Each **rotation** covers the ordered tests once. A **trial** is one test position, repetition and mode. Retries add attempts to that trial. Missing, interrupted, skipped and cancelled planned trials stay in the total. Filtered tests stay outside it.

For Rust integrations see the [tested selection and binding example](../crates/agentcarousel/tests/developer_model.rs), [assertion examples](../crates/agentcarousel/tests/authored_assertions.rs) and [embedding tests](../crates/agentcarousel/tests/embed_api.rs). `Preview::prepare` checks capabilities. Send only `Plan::messages` to the target and evaluate one attempt with independent observations. Recheck permissions on dispatch. [Lifecycle rules](../crates/agentcarousel/src/core/domain.rs) reject stale attempts and duplicate settlements.

Use `agc robots domain` for the [versioned contract](../crates/agentcarousel/schemas/domain/v1), `agc robots domain schema` for its trial schema and `agc robots domain examples` for valid and invalid sequences. Trace a decision in the [assurance code map](assurance-code-map.md). See [local data and recovery](inference-history.md) before enabling optional measurements.

### Watch a synthetic fixture run

On Unix, launch `cargo run --locked -p agentcarousel --example live_view` in a second terminal from the repository root. The viewer can display sensitive prompts, answers and judge explanations. Use synthetic fixtures only. Set `AGENTCAROUSEL_LIVE_VIEW=0` to disable it before previewing a run. Pausing playback leaves execution running. A disconnected viewer can miss events. Use the saved result for the verdict.
