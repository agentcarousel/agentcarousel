# Query a spin's inference measurements

A **carousel** is a reusable test setup. Its **track** orders the selected tests. A **spin** is one run of the approved plan. Each **rotation** goes around the track once in every selected mode. A **trial** is one test at one position in one rotation and one mode.

For example, a spin with four tests, three rotations and one mode plans twelve trials. A retry adds an attempt to the same trial. A trial can involve several model calls. A discovery request can occur outside a spin.

## Reserve a run ID

Let the CLI choose a fresh ID for each spin. Use a tag such as `stable` to give a result a reusable name. With a direct fixture run you can choose an unused ID with `--run-id`. An ID must contain visible text and no control characters. Keep it free of secrets. Batch submission cannot choose the eventual fetch ID.

For a synthetic example, start in the [isolated greeting directory](results.md#find-the-failure-and-check-the-fix) with its private history and no metrics override. Run this command twice.

```sh
agc carousel suite.yaml --offline --mock-dir before --repeat 5 --run-id demo-first
```

The first command saves the failing evaluation and exits 1. The second exits 4 before dispatch. Inspect the original with `agc report show demo-first`. Omit the override for a new execution.

After approval, SQLite reserves the ID before fixture evaluation. Preview and refused plans do not reserve IDs. An existing run, a dangling tag target, an interrupted reservation or an earlier grid prevents reuse. History always reserves the ID. A separate measurement database participates only with an active grid grant and accessible storage. A known conflict rejects reuse. A storage failure can leave only the history reservation and a gap in measurements. A stop between commits can consume an ID without starting work. Offline runs never create a separate measurement file. Independent stores without a shared file have separate namespaces. Never combine them on run ID alone.

| spin_reservations_v1 field | Meaning |
|---|---|
| run_id TEXT | Required exact key in this database. One reservation per spin ID. |
| owner TEXT | Required opaque execution identifier. Only matching writes can attach measurements to that reservation. This value provides no collection permission. |
| archive_sha256 TEXT | Lowercase SHA-256 of the project archive bytes when bound in history. Null until bound or when no such archive applies. |

A repeated tag operation must agree with the verified archive and the stored result after the export's disclosure rules. Conflicts leave the prior tag in place. Keep conflicting stores isolated. Preserve the original and its reservation, including during rollback. Older writers can ignore reservations, so use read-only access with older versions. Directory runtime records have their own generated IDs and acquire SQLite ownership only on their first linked measurement.

## Collect local measurements

The CLI saves optional call measurements only with explicit permission. Run approval, a database path and a synthetic label give no collection permission. The [SQLite index](../crates/agentcarousel/src/reporters/inference.sql) covers native Ollama chat, local discovery and custom generator and judge requests. Preview, cached answers and offline replay produce no model call.

Check permission for the original result, project archives, disclosure and retention separately. Original evidence can include model names, usage and sensitive content. This setting governs the optional index only. Use an isolated project and account for development. If the original evidence would exceed permission, stop before executing.

### Declare the permitted fields

Use a trusted local launcher to set `AGENTCAROUSEL_CALL_GRANT` for the approved command only. The environment carries the operator's declaration. It cannot authenticate the operator or protect against another process with the same account. Do not accept a declaration from project input.

| JSON field | Type and allowed value |
| --- | --- |
| purpose | Required string `local-diagnostics`. |
| destination | Absolute path string matching `AGENTCAROUSEL_METRICS_DB`, or the effective SQLite history path when the override is absent. |
| expires_unix | Integer Unix seconds. Collection stops at this time. It does not schedule deletion. |
| fields | Array of strings. Required `timing` includes opaque call ID, stage, workload, source, CLI version, UTC start, outcome and available nanosecond timings. Omit the grant if any of these fields are prohibited. |
| alias | Optional object with `model_sha256` (64 lowercase hex characters over exact request model UTF-8 bytes) and `name` (reviewed `model-` followed by 16 lowercase hex characters). Only an exact match saves the alias. |

Add only permitted groups to the array. Use `tokens` for both usage counts, `settings` for temperature, seed and context and generation limits, `digest` for a canonical model pin or reservation digest, `job` for an opaque job link and `grid` for the run ID, plan, test hashes, positions, modes, repetitions and attempts. Approve identifiers before linking. Withheld and unavailable measurements both appear as SQL null. Keep permission records separately. A job writer needs its own permission.

For a synthetic example, assume permission for five minutes of local timing and grid collection in a disposable Unix directory. Run this setup in a fresh subshell for the approved command. Exit the subshell afterwards.

```sh
private=$(mktemp -d)
export AGENTCAROUSEL_PRIVATE_ROOT="$private"
export AGENTCAROUSEL_HISTORY_DB="$private/history.db"
export AGENTCAROUSEL_METRICS_DB="$private/measurements.db"
export AGENTCAROUSEL_WORKLOAD=synthetic
export AGENTCAROUSEL_INFERENCE_SOURCE=mock
export AGENTCAROUSEL_CALL_GRANT=$(printf '{"purpose":"local-diagnostics","destination":"%s","expires_unix":%s,"fields":["timing","grid"]}' "$AGENTCAROUSEL_METRICS_DB" "$(( $(date +%s) + 300 ))")
```

With these settings a test double can report seven output tokens and a duration of 42 ns. The index keeps 42 ns and leaves output tokens null. Use `mock` only for test doubles. Unknown workloads remain excluded from operational reports.

A missing grant disables capture. An expired grant, an unknown field group such as `all`, a different destination or a linked database disables measurement writes. A supplied invalid grant or failed write produces a plain warning without the destination. Normal requests and evaluation continue. Use an owner-only directory (0700) and regular private database and SQLite sidecar files (0600) with no additional hard links. Keep ancestors trusted and stable. On platforms without Unix ownership checks optional capture stays disabled.

Project history settings normally take precedence over environment and home defaults. In private mode the CLI requires the history environment path to be `history.db` directly under the private root and refuses conflicting project settings. Keep measurement files directly under that root. This guard covers SQLite history. Project-local runtime files still require a disposable project. Older binaries can ignore these restrictions. Disable writes when rolling back and isolate earlier rows until reviewed. Expiry grants no read, export, reuse or retention authority.

## Inspect a spin

Use a read-only SQLite client on the measurement database after a call. Bind `:spin` to the full run ID from `agc history`. The view counts indexed calls for each planned trial, including zero for a trial with no rows. An empty count cannot establish whether a request ran.

```sql
SELECT spin_id, rotation, position, mode, attempts_with_calls,
       indexed_calls, calls_with_input_tokens, calls_with_output_tokens
FROM carousel_trials_v1
WHERE spin_id = :spin
ORDER BY rotation, position, mode;
```

Check synthetic measurements separately. Count observed fields alongside the number of calls. Sum only fully observed groups when reporting a total.

```sql
SELECT run_id, stage, source, requested_model, model_digest, outcome,
       count(*) AS indexed_calls, count(output_tokens) AS measured,
       CASE WHEN count(output_tokens) = count(*) THEN sum(output_tokens) END AS output_tokens
FROM inference_calls_v1
WHERE run_id = :spin AND workload = 'synthetic'
GROUP BY run_id, stage, source, requested_model, model_digest, outcome;
```

## Interpret the rows

| Record | Meaning and limits |
| --- | --- |
| inference_plans_v1 | One plan per spin with a SHA-256 fingerprint of the serialized execution plan, repetitions, planned trials and filtered count. The fingerprint supports conflict detection within a spin. Approval uses its own digest. |
| inference_tests_v1 | One row per selected track position. Hashes of local test IDs are lookup aids. They cannot establish revision identity across projects. |
| inference_trials_v1 | One row per spin, position, repetition and mode, including planned work skipped after an early stop. Positions, rotations and attempts start at one. Modes are instructions, simulated and real. |
| inference_calls_v1 | One local request, keyed by call_id. Job ID is optional. The run and trial keys and attempt are absent together outside a trial or without grid permission. Stages are inventory, reader, designer, generator, runtime and judge. Use the original run for verdicts. |
| Source and workload | Reserved means the endpoint and model matched declared reservation metadata. Unverified means no matching reservation. Mock marks a declared test double. Workload is synthetic or unknown. Both are excluded from operational analysis. |
| Model and settings | Reviewed alias in requested_model, optional pinned or reserved digest, temperature, seed, context and generation limits as supplied. Omitted settings remain null. The model serving a separate agent can remain unknown. |
| Time and usage | started_utc is UTC. elapsed_ns measures the client's monotonic request interval. Ollama reports total_ns, load_ns, prompt_ns and decode_ns independently. Input and output are token counts. Other custom responses can expose prompt and completion counts through usage. Missing, negative or out-of-range counts stay null. An explicit zero is valid. |
| Outcome | response describes a returned envelope. The evaluator may still reject the answer. Other values are truncated, incomplete, invalid, model_mismatch, failed and cancelled. A forced process termination can leave a gap. |
| [history_origins_v1](../crates/agentcarousel/src/reporters/origins.sql) | History view installed on run save. Distinguishes fixture, offline, recorded, fresh and unknown execution from workload origin. Old unlabeled inputs remain unknown. This version grants no row operational eligibility. |

A conflicting plan for a known spin is rejected. A failed measurement write warns on stderr. Check private storage, file permissions, free space and schema. Preserve the original result and report the gap. Never substitute zero or rerun a model to reconstruct a missing observation. The index does not cover direct hosted adapters, hidden calls inside external agents or historical backfill.
