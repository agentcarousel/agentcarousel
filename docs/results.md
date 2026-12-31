# Read a run

**Executions passed** counts passes out of all planned executions. **Tests passing every repetition** counts selected tests that passed every time in every mode. Missing work stays in both totals. Retries add no samples.

[Query inference measurements](inference-history.md) for a spin, rotation or individual trial.

## Find the failure and check the fix

From the repository root, copy the [greeting fixtures](../examples/greeting) into a temporary directory with its own history.

```sh
work=$(mktemp -d)
cp -R examples/greeting "$work/"
cd "$work/greeting"
printf '[report]\nhistory_db = "history.db"\n' > agentcarousel.toml
agc validate suite.yaml
agc carousel suite.yaml --offline --mock-dir before --repeat 5 --capture-responses --evidence before.tar.gz
```

Expect exit 1. Inspect the failed run and save its ID.

```sh
agc history --limit 1
agc show greeter/greeting --verbose
agc verify before.tar.gz
```

Repetition 3 returned `Hi!` instead of `Hello!`. The archive verifies because it accurately records the failure.

| Synthetic result | Before | After |
| --- | --- | --- |
| Executions passed | 4/5 [80%] | 5/5 [100%] |
| Tests passing every repetition | 0/1 [0%] | 1/1 [100%] |

The `after` mocks correct the greeting. Debug once, then repeat the full suite.

```sh
agc run suite.yaml --offline --mock-dir after --filter greeting --repeat 1
agc run suite.yaml --offline --mock-dir after --repeat 5 --evidence after.tar.gz
agc history
agc verify after.tar.gz
```

## Compare a repair

Check both raw rates first. In comparison JSON, `scope.conditions.model_name` compares declared generator names. The same tag can point to different revisions. For fresh or recorded observations, `scope.conditions.model` stays `unknown` because saved runs lack complete [serving evidence](inference-history.md#check-a-model-revision). The CLI keeps the raw regression gate and counts, leaves `matched` empty and sets `full` to false. Fixture comparisons use `not_applicable` and can still match tests. Recompute older comparisons before relying on them. Original verdicts stay unchanged.

Replace AFTER and BEFORE with the two full run IDs. Skip the debug run.

```sh
agc compare AFTER --baseline BEFORE --json
```

Check `data.scope.full` and individual regressions. Here the suite matches, but the target version is unknown. Replaying synthetic answers only demonstrates scoring.

For recurring comparisons, set `agc compare tag BEFORE --name stable` after reviewing the baseline. Run `agc compare` after a full rerun. It skips filtered and incomplete plans. Project pins require verified archives in the same mode. A missing SQLite row requires [independent recovery permission](inference-history.md#recover-history-after-authorized-loss). New directory baselines retain the source run ID.

The [synthetic agent test](../crates/agentcarousel/tests/agent_adapter.rs) changes actual request order. On repetition 3 the agent opened a trace too early. Checking shipment status first improved executions from 59/60 [98.3%] to 60/60 [100%] and perfect tests from 11/12 [91.7%] to 12/12 [100%]. Tool results were simulated.

## Find a saved result

| Command | Selection |
| --- | --- |
| `agc history` | Latest 20 runs. Use `--limit 1` for the newest. |
| `agc show RUN_ID` | Whole run. Use the full ID if a prefix is ambiguous. |
| `agc show --run RUN_ID TEST_ID` | Exact test in that run. Without `--run`, search only the newest run. |

Use the same `--config FILE` for SQLite history or `--project DIR` for directory records. Missing or ambiguous selections exit 5. Unreadable records exit 4. Standalone [bundle replay](offline.md) writes no history.

## Export and verify a run

```sh
agc export --last 1 --out evidence.tar.gz --json
agc verify evidence.tar.gz
```

Use a full run ID instead of `--last 1` to select one run. Choose a new path. Keep the original archive separately. It includes `run.json` and `report.md`. Pass `--html FILE` during execution for HTML.

- `--capture-responses` saves extra replies locally. Exporting them requires `--include-responses`. Review sensitive content before sharing.
- Archive verification checks identity, files and counts. A changed file exits 1. An unsigned manifest cannot establish authorship.
- For directory runtime JSON use `agc verify --runtime run.json` with an optional trusted `--sha256 sha256:HEX`. Invalid records exit 4.

## Read the Rust and JSON fields

Use `--json`. A successful command can report failed tests. Check the [exit code](command-migration.md#exit-codes) and both counts.

| Type | Fields and rules |
| --- | --- |
| [Report](../crates/agentcarousel/src/core/reliability.rs) | Fixture CLI `data.summary.reliability`, saved fixture `summary.reliability`, directory output and bundle replay `reliability`. Divide `passed/planned` and `perfect/selected`. Zero denominator means no rate. `filtered` is outside the plan. |
| Counts and Source | Count executions separately from selected, perfect, inconsistent and filtered tests. Attempts include retries. Keep fresh, fixture and recorded populations separate. |
| Grid, Execution and Reason | Settle each one-based position, repetition and mode once. Only a match passes. Distinguish mismatches, missing output, unobserved actions, review and execution errors. Pending, interrupted, cancelled and skipped work stays planned. |
| [Conditions](../crates/agentcarousel/src/core/models.rs) | Compare SHA-256 digests for permissions, evaluator, generation and each test’s input, rubric and seeds. A missing test key prevents matching. Changed permissions exit 2. Review the grant and rerun under matching conditions. |
| Test | `inconsistent` requires both pass and fail in one mode. Missing evidence alone is inconclusive. `critical` counts critical failures. |
| [Saved](../crates/agentcarousel/src/cli/browse.rs) | `data` on show, `data.runs` on history. Inspect `id`, `project`, `target`, `suite` and `provisional`. Test-only `detail.attempts` gives assertions, calls and captured replies. Null means unavailable. |
| [Scope](../crates/agentcarousel/src/cli/compare/scope.rs) | `previous` and `latest` keep original counts. `matched` needs complete comparable evidence. Check `conditions`, `added`, `removed`, `changed` and `incomparable`. Deltas ending in `_pp` use percentage points. |
| [ExportReceipt](../crates/agentcarousel/src/cli/export.rs) | `data.run_id` and `data.paths` identify the selected archive. Existing output exits 4. Verification reports `status`, `signature`, `files_verified`, `conformance` and available evaluation data. |

An observed request proves what was requested. A simulated return or agent claim cannot establish a real side effect. Proving absence requires complete coverage.

## Use in CI

`--ci` disables prompts. Directory approval refusal exits 6 with `started: 0`. Inspect `reason` and repeat review. A severity gate can allow lower-rated failures without changing the counts.

Comparison exits 1 for a drop above the threshold (default 0.05) or a critical test losing pass rate. Incompatible modes, changed judges or disjoint selections exit 2. Missing eligible pairs exit 5. A passing gate alone cannot establish full coverage or cause.
