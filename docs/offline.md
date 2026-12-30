# Check saved responses offline

Run the built-in synthetic example from any directory. The first command
checks one saved answer. The second exits 2 because it needs five distinct
answers. Neither command loads a project, starts a target or writes history.

```sh
agc run --offline --example
agc carousel --offline --example --repeat 5
```

For local data, start with the two files in the
[example directory](../crates/agentcarousel/examples/offline). Run
`agc run --offline` there. Use only reviewed originals from a trusted recorder.
Keep the checksum under independent control. Comparing it detects changed
bytes. Anyone able to replace both files can invent observations or IDs.
Replay cannot confirm authorship, current behavior or a new reliability sample.

## Local replay version 1

[The Rust reader](../crates/agentcarousel/src/cli/authoring/offline.rs)
accepts two regular files in the working directory, each at most 262,144
bytes. Use UTF-8 JSON with unique keys, integers for numbers and no extra
fields. Supply all fields below except the optional trace and coverage flag.

| Input | Meaning |
| --- | --- |
| `offline.sha256` | Lowercase SHA-256 hex of the exact `offline.json` bytes. Compare with the trusted original before accepting a new pin. |
| Bundle in `offline.json` | `version` 1, nonblank display `project` up to 128 bytes, one immutable `target` ID, one `mode` ID, one `source`, a [suite](authoring.md), `suite_sha256` and ordered `records`. Supply a stable ID per test and a name up to 512 bytes. Use safe display names. |
| Suite digest | Lowercase SHA-256 hex over the compact UTF-8 JSON of the supplied suite with recursively sorted keys, as emitted by Rust serde_json. Includes defaults, inputs and checks. |
| SourceKind | `recorded` for saved executions, `synthetic` for invented answers or `mock` for supplied mock text. Keep sources separate. |
| Record | Unique `original` execution ID, `test` ID, contiguous `repetition` starting at 1 per test, exact input `messages` in role/content order and `response` string. Equal text across independent IDs is valid. IDs start with an ASCII letter and allow letters, digits, underscores and hyphens up to 64 bytes. |
| Optional `trace` | Only recorded originals can supply exhaustive tool coverage. Set `complete_tools` true with a trace. Omit both if unknown or partial. Coverage defaults to false. Supply unredacted ExecutionTrace with matching `final_output` and zero-based consecutive `steps`. Each step needs `index`, `source` observed, `kind` and nonnegative `latency_ms`. Optional token counts use `tokens_in` and `tokens_out`. Each `tool_call` has a tool ID and object `args`. End with one `llm_call` with `result` equal to `{"adapter":"agc-agent/1"}`. No calls before that marker means observed empty only under exhaustive coverage. |

Use unconditional deterministic response and tool checks. Semantic, script,
file, state and selection requirements need another evaluation path. Never
supply partial traces as complete. An unavailable call stays inconclusive.

## Options and results

Both names accept `--offline`, `--preview` to check counts without scoring,
optional `--example` for the embedded pair,
`--filter` for a case-sensitive substring of ID or name, exact `--tag`,
`--tools none`, `--ci`, `--json` and `--no-color`. Selection defaults to all.
Tools stay disabled. CI never prompts. Use each selected original once by
default. For unequal groups set `--repeat N` to take the first N per test,
from 1 through the shortest group. At most 4,096 responses can be scored.

JSON is automatic on redirection. Report repeats the project, target, mode,
source and suite digest with `replay` true. Read `passed` against `total`,
`unused` for filtered or surplus records and `repeat` per test. Fresh executions,
model calls, agent executions and tool executions are zero. Each row in
`rescores` identifies the original, test, name, repetition, outcome (passed,
failed or inconclusive), tool origin (recorded or unavailable) and whether
required calls were missing. Original assessments stay untouched.

For a completed replay, exit 0 means all passed. Inspect failures on 1, restore missing observations
or widen an empty selection on 6. Failures take priority. For rejected input,
read `exit` and `error.code`, `message` and `next`. Parser errors use `invalid_args` with recovery suggestions. Correct options, format or
counts on 2, restore trusted bytes on 4 and supply missing sources on 5.
See the [Rust controls](../crates/agentcarousel/tests/offline.rs).
