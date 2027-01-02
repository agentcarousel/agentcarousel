# Read a run

**Executions passed** counts passes out of all planned executions. **Tests passing every repetition** counts selected tests that passed every time in every mode. Missing work stays in both totals. Retries add no samples.

[Query inference measurements](inference-history.md) for a spin, rotation or individual trial.

## Find the failure and check the fix

From the repository root, copy the [greeting fixtures](../examples/greeting) into a temporary directory with its own history. Use a separate shell for this example.

```sh
work=$(mktemp -d)
cp -R examples/greeting "$work/"
cd "$work/greeting"
export AGENTCAROUSEL_WORKLOAD=synthetic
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

Replace AFTER and BEFORE with the full run IDs. Skip the focused debug run.

```sh
agc compare AFTER --baseline BEFORE --json
```

Check `data.scope.full` before interpreting the rates. The greeting fixtures are comparable, so it’s `true` here. A shared model name alone cannot establish [the serving revision](inference-history.md#check-a-model-revision). When `conditions.model` is `unknown`, `full` is false and `matched` is empty. The raw regression check still runs.

Name a reviewed baseline with `agc compare tag BEFORE --name stable`. Use `agc compare AFTER --baseline-tag stable` to select it exactly. Automatic comparison skips filtered and incomplete plans. Project baselines require verified archives in the same mode. Missing history requires [recovery permission](inference-history.md#recover-history-after-authorized-loss).

## Find a saved result

Use `agc history` for the latest 20 runs. Inspect a run with `agc show RUN_ID` or one test with `agc show TEST_ID --run RUN_ID`. Without `--run`, AGC searches the latest run only. Use the same `--config FILE` for SQLite or `--project DIR` for directory records. Standalone [bundle replay](offline.md) saves no history.

## Export and verify a run

```sh
agc export --last 1 --out evidence.tar.gz --json
agc verify evidence.tar.gz
```

Use a full ID in place of `--last 1` for a specific run and choose an unused path. Keep the original archive with `run.json` and `report.md`. A changed file exits 1. An unsigned manifest cannot establish authorship.

- `--html FILE` writes a report during execution.
- `--capture-responses` saves extra replies locally. Review sensitive content before exporting with `--include-responses`.
- For a directory record, use `agc verify --runtime run.json` with an optional trusted `--sha256 sha256:HEX`. Invalid records exit 4.

## Use in CI

`--ci` disables prompts. Review refusal exits 6 with zero starts. Read the [exit code](cli.md#exit-codes) and results together. A severity gate can allow a lower-rated failure without changing the counts.

`agc compare` exits 1 for a drop above the threshold (default 0.05) or a critical test losing pass rate. Incompatible modes, changed judges and disjoint selections exit 2. Missing eligible pairs exit 5.

## Read the Rust and JSON fields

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
