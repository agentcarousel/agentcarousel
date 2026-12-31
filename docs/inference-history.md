# Query a spin's inference measurements

A **carousel** is a reusable test setup. Its **track** orders the selected tests. A **spin** is one run of the approved plan. Each **rotation** goes around the track once in every selected mode. A **trial** is one test at one position in one rotation and one mode.

See the [local SQLite data model](data-model.md) for tables, keys and relationships.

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

A repeated tag operation must agree with the verified archive and the stored result after the export's disclosure rules. Conflicts leave the prior tag in place. Keep conflicting stores isolated. Preserve the original and its reservation, including during rollback. Older writers can ignore reservations and exclusions. Keep incompatible readers and writers offline. Directory runtime records have their own generated IDs and acquire SQLite ownership only on their first linked measurement.

## Recover history after authorized loss

A verified archive proves that its contents agree with its manifest. You still need current permission to use it. When a SQLite row is missing, both project comparisons and `agc compare tag` require an explicit recovery decision. A missing decision blocks recovery. A tag can restore only the projection saved in the archive. It cannot recreate withheld replies or missing measurements.

Use a trusted local account for one history scope. Keep its decisions outside all project, history and backup directories. Denials apply across every store under that account, including a restored copy with a different filename. Identical run IDs in unrelated stores are conservatively treated as the same identity.

1. Stop readers and writers. Establish the current inventory of affected jobs, calls, runs, approvals, archives, cached results and exports. When the inventory or authority is uncertain, keep those stores offline.
2. Set `AGENTCAROUSEL_REQUIRE_HISTORY_POLICY=1` in the trusted launcher for **every** managed command, including rollback and rebuild. Use a stable home directory. Keep the independent, current decisions in `~/.agc-history-policy/current.json`. Use a private Unix directory (0700) and a regular file (0600) without links. The custodian publishes the whole file by atomic replacement and preserves earlier decisions separately. Never restore this file from the data snapshot.
3. Apply all current exclusions and their links before bringing a copy into an isolated private directory. Check the original bytes against an independently approved digest. Confirm the run, workload, destination and deadline. Preserve the source archive.
4. With the authorized absolute database path configured, use `agc compare tag ID --name recovered` from the isolated project. Inspect the exact ID and workload. The recovered row, label, receipt and tag commit together. Keep the original snapshot isolated until coverage, exclusions and downstream copies have been checked.
5. Recheck the current policy for each read. Invalidate affected downloads, static HTML, caches and exports under the applicable retention rules. Rebuild only from permitted inputs. If an older reader cannot enforce these decisions, keep it offline.

The synthetic example below excludes a withdrawn job and its descendants. A separate recovery entry shows the required fields for a different run. The example deadline has already passed, so it cannot authorize recovery.

```json
{
  "version": 1,
  "excluded": [
    {"target": {"kind": "job", "id": "job-a"}, "reason": "revoked"}
  ],
  "links": [
    {"source": {"kind": "job", "id": "job-a"}, "derived": {"kind": "call", "id": "call-a"}},
    {"source": {"kind": "call", "id": "call-a"}, "derived": {"kind": "run", "id": "spin-a"}},
    {"source": {"kind": "run", "id": "spin-a"}, "derived": {"kind": "cache", "id": "summary-a"}}
  ],
  "recovery": [
    {
      "run_id": "spin-b",
      "database": "/example/private/history.db",
      "archive_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "expires_unix": 1,
      "workload": "synthetic"
    }
  ]
}
```

| Field | Meaning |
|---|---|
| version | Integer 1. All three arrays are required, even when empty. Unknown fields or malformed records block access. |
| target, source, derived | Object with a typed `kind` and a nonblank string `id`. Use exact opaque IDs for `run`, `job`, `call` and `cache`, lowercase SHA-256 hex of the file for `evidence` or `export`, and the stored fingerprint for `baseline`. |
| reason | `deleted`, `revoked`, `expired` or `relabeled`. All withhold the original and listed descendants. Preserve corrections as separate reviewed records. |
| links | Directed dependencies from source to derived record. Include split databases and external copies. Exclusion propagates transitively, including through cycles. The CLI also checks linked calls and jobs in the same SQLite database, run IDs inside evidence packs and source IDs on new runtime baselines. |
| recovery | At most one entry per exact run ID. Use the absolute private database path, 64 lowercase hex characters for the archive digest, an exclusive Unix second deadline and the independently confirmed label `synthetic` or `unknown`. An expired entry excludes the run. An active entry cannot override a denial. |
| history_recoveries_v1 | Required TEXT fields `run_id`, `archive_sha256` and `workload`. This local receipt binds the restored row to the original archive and label. A read must still match the external decision. |

For a synthetic positive example, a matching grant expiring at Unix second 42 is valid at second 41. At second 42 the run and its linked summary are unavailable. A blocked history window returns an error without a partial denominator. No permission is inferred from a missing label.

Without the directory or required-policy setting, existing ordinary local history remains readable. Recovery still requires a decision. An existing directory with missing or invalid decisions fails closed. Managed recovery requires Unix ownership checks. The operator controls the account, clock, decision file and inventory. The CLI cannot detect rollback of that independent authority, enforce permissions on arbitrary SQL clients, recall already distributed files or physically purge records. Do not use an unmanaged account for protected copies.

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

See [model revision checks](#check-a-model-revision) before adding the optional `identity` field.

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

## Validate a measurement snapshot

A matching row count can hide the wrong trial. For a synthetic example, two tests in two modes over two rotations require eight distinct coordinates. Replacing rotation 2 with rotation 3 still gives eight rows. The CLI rejects the measurement transaction and warns that measurements are unavailable. The original evaluation remains separate.

The internal [admission check](../crates/agentcarousel/src/reporters/inference/admission.rs) compares the ordered test hashes and every combination of position, rotation and mode against a separately approved plan. Missing, repeated, extra or substituted coordinates fail. Multiple requests may belong to one trial. An empty call count does not invalidate a planned trial.

| Contract | Accepted values |
|---|---|
| Component versions | SQLite `user_version` 0, call index v1, history origins v1, optional call identity v1 and optional job timing v2. The accepted call writer is CLI 0.20.0. Review compatibility before adding another writer. |
| Schema | Exact SQLite definitions from the [frozen layouts](../crates/agentcarousel/src/reporters/schema.rs), including indexes and views. A component may be absent. A partial layout, an extra column, a stale view or an unknown version blocks admission. Even equivalent SQL spelled differently may require review. |
| Identity | Nonblank run ID without control characters, canonical uppercase ULID call ID, optional 32 lowercase hex job ID, lowercase 64-hex plan and test digests. Model pins use `sha256:` followed by 64 lowercase hex digits. |
| Grid | INTEGER planned size 1 through 4096. Filtered count is a nonnegative integer. Positions and rotations start at 1. Attempt is a positive 32-bit unsigned integer. All trial coordinates and attempt are null together for unlinked calls. |
| Time | UTC RFC 3339 start in the writer's canonical form, for example `2026-01-01T00:00:00+00:00`. Durations are nullable nonnegative signed 64-bit INTEGER nanoseconds. |
| Settings and usage | Finite nonnegative temperature, signed 64-bit integer seed, positive integer context and generation limits in tokens. Observed input and output counts are nonnegative signed 64-bit integers. Null means unavailable or withheld. |
| Linked job | A present v2 receipt has a synthetic or unknown workload, nonnegative integer Unix start and command duration in ns and a nullable signed 32-bit exit code. A missing receipt leaves job completion unknown. |

An observed zero is valid. Text such as `unavailable`, fractional attempts and numbers outside the storage range must never become zero through SQL aggregation. SQLite can convert numeric text before storage. The validator checks stored types and cannot reconstruct the original spelling. The typed provider adapter leaves malformed or out-of-range fields null.

Writers enable and verify foreign keys before opening a transaction. They use explicit column lists and initialize only absent components. The call writer checks its new call and the entire linked grid before commit. The history writer checks its own origins component separately so an incompatible optional call index does not block saving a result.

For an authorized offline import, open a consistent read-only snapshot after applying [current exclusions](#recover-history-after-authorized-loss). Use `validate_measurements(db, Some(&grid), None)` for each independently approved spin. Use `None` in the plan position only for unlinked calls. The last argument selects a single call when present. Check scope and inventory separately, including unexpected spin IDs, split job stores and unlinked calls. The function validates one scope at a time. It grants no read permission and performs no migration.

Keep unsupported sources isolated. Stop older writers before cutover. Build in a separate disposable destination, verify every component and authorized coordinate, then publish only the complete generation. If interrupted, discard the incomplete destination and reopen the permitted original read-only. Never repair a partial component by rerunning creation statements against the original. External SQLite clients can bypass these application checks.

## Inspect a spin

For independently authorized, isolated measurements only, use a read-only SQLite client after a call. Direct SQL bypasses CLI exclusions and must be restricted to a reviewed, permitted snapshot. Bind `:spin` to the full run ID from `agc history`. The view counts indexed calls for each planned trial, including zero for a trial with no rows. An empty count cannot establish whether a request ran.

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

## Read token totals in saved runs

Use `summary.usage_v1` to check each direction separately. In this synthetic example a generator reports three input tokens on the first repetition and four on the second. Neither response gives an output count. Local rules handle both evaluations.

```json
{
  "generator": {
    "expected": 2,
    "input": { "observed": 2, "total": 7 },
    "output": { "observed": 0 }
  },
  "judge": {
    "expected": 0,
    "input": { "observed": 0 },
    "output": { "observed": 0 }
  }
}
```

The terminal shows the known count and warns when it cannot add the two directions.

```text
Tokens
  Generator · input 7 · output unavailable
  ⚠ Total unavailable · incomplete token counts
```

| Field | Type and meaning |
| --- | --- |
| `expected` | Unsigned 64-bit count of executed repetitions for generator coverage or uncached judge evaluations for judge coverage. Skips add neither. A failed evaluation can leave a gap. These counts cannot establish the number of HTTP requests. |
| `input.observed`, `output.observed` | Unsigned 64-bit counts of records with a measurement in that direction. Input coverage here is 2/2 [100%] and output coverage is 0/2 [0%]. |
| `input.total`, `output.total` | Optional unsigned 64-bit sums in tokens. Zero requires an actual measurement. Missing usage on any required request, including a retry, or an overflowing sum leaves that total unavailable. |
| `summary.tokens_in`, `summary.tokens_out`, `summary.judge_tokens_in`, `summary.judge_tokens_out` | Optional copies of the corresponding run totals. For repeated evaluations, `metrics.usage_v1` holds case sums and coverage. Scalar token fields in case metrics hold integer means rounded down over the corresponding records. The example has a case input mean of 3 and a run input sum of 7. |
| `summary.mean_tokens_per_judged_case` | Historical field name for complete generator input plus output divided by executed cases, rounded down. |
| `gen_cost_usd`, `judge_cost_usd`, `total_cost_usd` | Optional floating-point estimates in US dollars. Each role needs both directions and a model price. A combined estimate requires every applicable role. |

A summary with one observed output for two expected records and a claimed output total of zero is invalid. The typed reader rejects that combination. A saved summary without `usage_v1` may contain partial sums or zeros supplied by older writers. The reader withholds those summary counts, means and costs in memory and leaves the original file unchanged. Separate permissions govern the [inference index](#query-a-spins-inference-measurements).

## Check a history window

`agc metrics`, `agc compliance report` and `agc compliance gaps` read saved runs newest first. For a skill filter, the reader checks each candidate before comparing its skill. It stops after `--limit` matching runs or the end of history. A small window cannot establish that older records are readable.

| Field | Required representation |
| --- | --- |
| `runs.id` | Nonblank SQLite TEXT without control characters. Must exactly match the JSON run ID. |
| `runs.started_at` | RFC 3339 timestamp stored as TEXT. The query orders by stored text, then row ID, both descending. |
| `runs.run_json` | UTF-8 SQLite TEXT that decodes as a Run. A BLOB containing the same bytes fails validation. |
| `skill_or_agent` | Optional string in the run. An absent skill cannot match a named skill. |
| `data.analysis_window_runs` | Count of selected runs in successful metrics JSON. Zero means the window is empty. A read error omits the entire data object. |

For a synthetic example, suppose the three newest runs belong to `demo`, `other` and `demo`, in that order. With the demo fixtures installed, `agc metrics --skill demo --limit 2` includes both demo runs. If the middle record has a conflicting ID, the command exits 4 and stops at the first error.

```text
⚠ History incomplete · at least 1 unreadable run. Invalid or conflicting run ID.
```

JSON output reports `ok: false` and `error.code: "history_error"`. No partial report is produced. Preserve the original database and check an authorized copy. A readable empty window can still have no coverage for the configured model. Use `--all-models` on compliance commands to inspect coverage across models.

## Check a model revision

A model name can point to different revisions over time. Keep the pin requested by the caller separate from the name returned by the server and the catalog check after the request.

With explicit permission for `["timing","digest","identity","job"]`, the writer can add one row per call to `inference_identity_v1`. Join on `call_id` within the same authorized database. Name hashes can identify a model by guessing its name. Treat them as private. A grant with `identity` and no `digest` is invalid. Older grants collect no new fields. Older databases can lack the entire table. An older writer with a frozen schema can reject the new table. On rollback, preserve the database and disable optional writes.

| Field | Meaning |
| --- | --- |
| `inference_calls_v1.model_digest` | Optional text. The intended pin or reservation, even if verification failed. |
| `requested_sha256`, `returned_sha256` | Optional text. SHA-256 over each exact UTF-8 model name, in 64 lowercase hex digits. Missing names stay null. |
| `postflight` | Text. Native Ollama checked the catalog again after the response and found the expected pin (`matched`), could not confirm it (`failed`), or did not complete the check (`unchecked`). |
| `checked_digest` | Optional text. The intended `sha256:` plus 64 lowercase hex digits, corroborated by native checks before and after a successful response with matching names, reserved source and a job ID. |

For example, two calls to `example:7` can have identical name hashes and different checked digests. Keep them separate. If the second catalog check fails, keep the failure, usage and intended pin. Reject a non-null checked digest on a failed call, a mock, a name mismatch or a missing job link.

A job ID alone cannot establish a completed job. Even matching catalog snapshots cannot rule out a change between checks. Never attribute a run to a serving revision from this table. Current workloads are synthetic or unknown. Both remain excluded from operational analysis.
