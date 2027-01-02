# Check run history and model calls

Use `agc history` and `agc show RUN_ID` for results. The optional [SQLite index](data-model.md) measures individual requests. A run with four tests, three repetitions and one mode has twelve trials. A retry adds an attempt to a trial. A trial can make several calls.

## Reserve a run ID

Let AGC assign IDs. Name a baseline with `agc compare tag RUN_ID --name stable`. For a direct fixture run, you can supply an unused, nonblank ID without control characters. In the [isolated greeting example](../README.md#find-the-failure-and-check-the-fix), try this twice.

```sh
agc carousel suite.yaml --offline --mock-dir before --repeat 5 --run-id demo-first
```

The first run saves a failure and exits 1. The second exits 4 before dispatch. Inspect the original with `agc show demo-first`.

SQLite reserves IDs after approval. Previews and refusals reserve none. An interruption, dangling tag or existing grid can consume an ID. In `spin_reservations_v1`, `run_id` is unique, `owner` identifies the writer and `archive_sha256` is null until bound. A separate measurement database participates only with grid permission and available storage. Never join independent stores on run ID alone.

## Collect local measurements

Review collection, disclosure and retention separately for history, archives and the [call index](../crates/agentcarousel/src/reporters/inference.sql). Run approval alone grants no collection permission. Keep sensitive inputs in a private project. Label synthetic workloads **before** execution. Synthetic and unknown workloads stay outside operational metrics.

### Declare the permitted fields

A trusted launcher sets `AGENTCAROUSEL_CALL_GRANT` only for the approved command. Without a grant the writer stays off. Never take grants from project files.

| JSON field | Required value |
| --- | --- |
| `purpose` | `local-diagnostics` |
| `destination` | Absolute path matching `AGENTCAROUSEL_METRICS_DB` or the effective history path when unset. |
| `expires_unix` | Integer Unix second when collection stops. Handle deletion separately. |
| `fields` | Array containing `timing` for call ID, stage, workload, source, CLI version, UTC start, outcome and available timings in ns. |
| Optional `alias` | `model_sha256` hashes the exact UTF-8 request name to 64 lowercase hex digits. `name` is `model-` plus 16 lowercase hex digits. Save only exact matches. |

Add only approved groups. `tokens` covers input and output, `settings` covers temperature, seed and limits, `digest` records a pin, `job` links a job and `grid` links the plan, tests, trials and attempts. [Identity](#check-a-model-revision) requires `digest`. Job timing needs a separate `AGENTCAROUSEL_JOB_GRANT`. Withheld and unavailable measurements stay null.

This shape is deliberately expired. An expired grant, an unknown group such as `all` or a destination mismatch disables writes.

```json
{"purpose":"local-diagnostics","destination":"/example/private/measurements.db","expires_unix":1,"fields":["timing","grid"]}
```

Use Unix directories with mode 0700 and regular databases and sidecars with mode 0600, no links and trusted parents. Optional capture requires Unix ownership checks. With `AGENTCAROUSEL_PRIVATE_ROOT`, set `AGENTCAROUSEL_HISTORY_DB` to `history.db` directly inside it. Keep measurement files there too. Conflicting history settings fail. Project archives stay in the project.

## Inspect a spin

Use a separately authorized, read-only snapshot. SQL bypasses CLI exclusions. Bind `:spin` to the full run ID. Compare planned trials with calls, including errors. If no rows exist, the request count remains unknown.

```sql
SELECT spin_id, rotation, position, mode, attempts_with_calls,
       indexed_calls, calls_with_input_tokens, calls_with_output_tokens
FROM carousel_trials_v1
WHERE spin_id = :spin
ORDER BY rotation, position, mode;
```

Count only observed tokens. Report a sum only when every indexed call supplied its count.

```sql
SELECT run_id, stage, source, requested_model, model_digest, outcome,
       count(*) AS indexed_calls, count(output_tokens) AS measured,
       CASE WHEN count(output_tokens) = count(*) THEN sum(output_tokens) END AS output_tokens
FROM inference_calls_v1
WHERE run_id = :spin AND workload = 'synthetic'
GROUP BY run_id, stage, source, requested_model, model_digest, outcome;
```

In `inference_calls_v1`, a response can still fail evaluation. `reserved` records matching reservation metadata, `unverified` lacks a match and `mock` marks a test double. Only the latter uses `AGENTCAROUSEL_INFERENCE_SOURCE=mock`. Calls inside external agents can be invisible. Check `history_origins_v1` for workload and execution type.

On a write warning, check permissions, free space and schema. Preserve the run and report missing measurements. Never repeat inference to fill gaps.

## Validate a measurement snapshot

The [writer](../crates/agentcarousel/src/reporters/inference/admission.rs) checks the [schema](../crates/agentcarousel/src/reporters/schema.rs), foreign keys, ordered test hashes and every position, repetition and mode against the approved plan. Two tests × two modes × two repetitions require eight distinct coordinates. Eight rows with a repeated coordinate fail.

- Require SQLite `user_version` 0, call index and history origins v1, optional identity v1 and optional job timing v2. Partial or unknown layouts fail. Isolate incompatible files and preserve originals.
- Use uppercase ULID call IDs, 32 lowercase hex digits for job IDs and 64 for plan and test hashes. Plans have 1–4096 trials. Positions, repetitions and attempts start at one. Trial fields and attempt are present together or all null.
- Record UTC RFC 3339 starts and nonnegative integer durations in nanoseconds. Require finite nonnegative temperature, integer seeds, positive token limits and nonnegative token counts. Missing values stay null. A job can lack an exit code.

## Read token totals in saved runs

Inspect `summary.usage_v1` by role and direction. Here input coverage is 2/2 [100%] and output coverage is 0/2 [0%].

```json
{
  "generator": {"expected":2,"input":{"observed":2,"total":7},"output":{"observed":0}},
  "judge": {"expected":0,"input":{"observed":0},"output":{"observed":0}}
}
```

`expected` counts executed repetitions or uncached evaluations. Counts and totals are unsigned 64-bit integers. A missing request measurement or overflow leaves that total absent. Claiming zero output above is invalid. For repeated cases, `metrics.usage_v1` holds sums. Scalar case means round down to 3 input tokens here. Cost estimates require complete usage and prices for each applicable role.

## Check a history window

`agc metrics --skill demo --limit 2` reads newest first until two matches or the end. Metrics and compliance validate each candidate before filtering. Require nonblank text IDs matching the JSON, RFC 3339 `started_at` and UTF-8 TEXT `run_json`. A conflicting ID or BLOB exits 4 with `history_error` and no partial report. On success, `data.analysis_window_runs` counts selected runs.

## Check a model revision

With permission for `timing`, `digest`, `identity` and `job`, join `inference_identity_v1` by `call_id` in one database. Keep name hashes private.

| Field | Evidence |
| --- | --- |
| `model_digest` | Intended pin in the call record, even on failure. |
| `requested_sha256`, `returned_sha256` | Hashes of exact UTF-8 names, if available. |
| `postflight` | Native Ollama catalog check after the response. Values are `matched`, `failed` or `unchecked`. |
| `checked_digest` | `sha256:` plus 64 lowercase hex digits only for a successful reserved call with a job ID, matching names and matching catalog checks before and after. |

Identical names can refer to different revisions. Catalog snapshots alone cannot establish which revision served a run.

## Recover history after authorized loss

Archive integrity alone cannot authorize recovery. Stop readers and writers, inventory copies and apply current exclusions. Preserve the original. On Unix, keep independent decisions in `~/.agc-history-policy/current.json` (directory 0700, file 0600, no links). Publish atomically outside backups. Set `AGENTCAROUSEL_REQUIRE_HISTORY_POLICY=1` on every managed command. Missing or invalid required decisions block access.

A version 1 decision needs all three arrays. This expired example denies the job and its linked run. The recovery entry applies to a separate run.

```json
{
  "version": 1,
  "excluded": [{"target":{"kind":"job","id":"job-a"},"reason":"revoked"}],
  "links": [{"source":{"kind":"job","id":"job-a"},"derived":{"kind":"run","id":"spin-a"}}],
  "recovery": [{
    "run_id":"spin-b","database":"/example/private/history.db",
    "archive_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "expires_unix":1,"workload":"synthetic"
  }]
}
```

- Use exact IDs for `run`, `job`, `call` and `cache`, lowercase SHA-256 for `evidence` or `export` and the stored fingerprint for `baseline`. Reasons are `deleted`, `revoked`, `expired` and `relabeled`. Exclusions follow links across copies and override recovery.
- Allow one entry per ID. Verify the absolute database path, archive digest and workload (`synthetic` or `unknown`). An expiry of 42 permits recovery at second 41 and blocks it at 42.
- In an isolated copy, use `agc compare tag ID --name recovered` with current permission. Check the row, label, `history_recoveries_v1` receipt and tag together. Only archived fields can return. Recheck decisions on each read and invalidate affected caches and exports separately.
