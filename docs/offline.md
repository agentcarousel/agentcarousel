# Check saved responses offline

Offline replay starts no model, agent, script, tool or external judge. Run from the repository root unless indicated.

| Command | Input |
| --- | --- |
| `agc run --offline --example` | One bundled response. Adding `--repeat 5` exits 2. |
| `agc run --offline` | Run inside the [example bundle](../crates/agentcarousel/examples/offline) or your own bundle directory. |
| `agc run examples/skills/scribe-quickstart --offline` | Project fixtures with local mocks. Saves history. |

Bundles write no history. Each original counts once. Replaying cannot measure current behavior. Use `--preview` for counts, `--filter TEXT` for ID or name and `--tag NAME` for exact tags. For unequal groups set `--repeat N` up to the shortest group. Maximum 4096 responses.

For fixture mocks use `case_id` alone for one pass. For multiple passes supply one exact `agent_response` per case and repetition. See [both forms](../examples/greeting/after/answers.json).

## Local replay version 1

The [reader](../crates/agentcarousel/src/cli/authoring/offline.rs) accepts two regular files up to 256 KiB each. Use UTF-8 JSON, unique keys, integer numbers and no extra fields. Keep the checksum independently.

| Input | Meaning |
| --- | --- |
| `offline.sha256` | Lowercase SHA-256 hex of the exact `offline.json` bytes. Compare with the trusted original before accepting a new pin. |
| Bundle in `offline.json` | `version` 1, nonblank display `project` up to 128 bytes, one immutable `target` ID, one `mode` ID, one `source`, a [suite](authoring.md), `suite_sha256` and ordered `records`. Supply a stable ID per test and a name up to 512 bytes. Use safe display names. |
| Suite digest | Lowercase SHA-256 hex over the compact UTF-8 JSON of the supplied suite with recursively sorted keys, as emitted by Rust serde_json. Includes defaults, inputs and checks. |
| SourceKind | `recorded` for saved executions, `synthetic` for invented answers or `mock` for supplied mock text. Keep sources separate. |
| Record | Unique `original` execution ID, `test` ID, contiguous `repetition` starting at 1 per test, exact input `messages` in role/content order and `response` string. Equal text across independent IDs is valid. IDs start with an ASCII letter and allow letters, digits, underscores and hyphens up to 64 bytes. |
| Optional `trace` | Only recorded originals can supply exhaustive tool coverage. Set `complete_tools` true with a trace. Omit both if unknown or partial. Coverage defaults to false. Supply unredacted ExecutionTrace with matching `final_output` and zero-based consecutive `steps`. Each step needs `index`, `source` observed, `kind` and nonnegative `latency_ms`. Optional token counts use `tokens_in` and `tokens_out`. Each `tool_call` has a tool ID and object `args`. End with one `llm_call` with `result` equal to `{"adapter":"agc-agent/1"}`. No calls before that marker means observed empty only under exhaustive coverage. |

Use deterministic response and tool checks. Missing action evidence stays inconclusive.

## Results

Read `passed`, `total`, `unused` and `rescores` in JSON. Each rescore identifies the original, test, repetition, outcome and tool origin. Exit 1 indicates failures, 6 missing observations or empty selection. Correct invalid input on 2, restore trusted bytes on 4 and supply missing sources on 5.

[Replay checks](../crates/agentcarousel/tests/offline.rs)
