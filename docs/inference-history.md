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

After approval, SQLite reserves the ID before fixture evaluation. Preview and refused plans do not reserve IDs. An existing run, a dangling tag target, an interrupted reservation or an earlier grid prevents reuse. The configured history and separate measurement files each serialize admission. A stop between commits can consume an ID without starting work. Offline runs never create a separate measurement file. Independent stores without a shared file have separate namespaces. Never combine them on run ID alone.

| spin_reservations_v1 field | Meaning |
|---|---|
| run_id TEXT | Required exact key in this database. One reservation per spin ID. |
| owner TEXT | Required opaque execution identifier. Only matching writes can attach measurements to that reservation. This value provides no collection permission. |
| archive_sha256 TEXT | Lowercase SHA-256 of the project archive bytes when bound in history. Null until bound or when no such archive applies. |

A repeated tag operation must agree with the verified archive and the stored result after the export's disclosure rules. Conflicts leave the prior tag in place. Keep conflicting stores isolated. Preserve the original and its reservation, including during rollback. Older writers can ignore reservations, so use read-only access with older versions. Directory runtime records have their own generated IDs and acquire SQLite ownership only on their first linked measurement.

## Collect local measurements

The CLI writes the [SQLite index](../crates/agentcarousel/src/reporters/inference.sql) on actual requests through native Ollama chat, local discovery and the custom generator and judge adapters. It defaults to the local history database. A directory runtime uses the default history location or `AGENTCAROUSEL_HISTORY_DB`. Set `AGENTCAROUSEL_METRICS_DB` to a separate private file for measurements. The CLI creates no model call for preview, cached answers or offline replay.

For synthetic tests, start in a disposable project with an isolated history. In a POSIX shell use the following settings before an approved run.

```sh
private=$(mktemp -d)
export AGENTCAROUSEL_HISTORY_DB="$private/history.db"
export AGENTCAROUSEL_METRICS_DB="$private/measurements.db"
export AGENTCAROUSEL_WORKLOAD=synthetic
```

Check project history overrides before running. Keep these files private. Original history can contain sensitive content. Measurement columns exclude prompts, responses, endpoint URLs, tool arguments and credentials. Keep model names free of sensitive text. Set `AGENTCAROUSEL_INFERENCE_SOURCE=mock` for a test double. An unsupported workload label such as `operational` stays unknown. No environment setting can establish verified production data.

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
| inference_calls_v1 | One local request, keyed by call_id. Job ID is optional. The run and trial keys and attempt are absent together outside a trial. Stages are inventory, reader, designer, generator, runtime and judge. Use the original run for verdicts. |
| Source and workload | Reserved means the endpoint and model matched declared reservation metadata. Unverified means no matching reservation. Mock marks a declared test double. Workload is synthetic or unknown. Both are excluded from operational analysis. |
| Model and settings | Requested model, optional pinned or reserved digest, temperature, seed, context and generation limits as supplied. Omitted settings remain null. The model serving a separate agent can remain unknown. |
| Time and usage | started_utc is UTC. elapsed_ns measures the client's monotonic request interval. Ollama reports total_ns, load_ns, prompt_ns and decode_ns independently. Input and output are token counts. Other custom responses can expose prompt and completion counts through usage. Missing, negative or out-of-range counts stay null. An explicit zero is valid. |
| Outcome | response describes a returned envelope. The evaluator may still reject the answer. Other values are truncated, incomplete, invalid, model_mismatch, failed and cancelled. A forced process termination can leave a gap. |
| [history_origins_v1](../crates/agentcarousel/src/reporters/origins.sql) | History view installed on run save. Distinguishes fixture, offline, recorded, fresh and unknown execution from workload origin. Old unlabeled inputs remain unknown. This version grants no row operational eligibility. |

A conflicting plan for a known spin is rejected. A failed measurement write warns on stderr. Check private storage, file permissions, free space and schema. Preserve the original result and report the gap. Never substitute zero or rerun a model to reconstruct a missing observation. The index does not cover direct hosted adapters, hidden calls inside external agents or historical backfill.
