# Read a run

Use **Executions passed** to see how often checks passed. Use **Tests passing
every repetition** to see how many tests passed every time in every selected
mode. Both measures keep the original plan, even if the run stops early.

```sh
agc run --offline --example
agc run --offline --example --repeat 5
```

The first command scores one saved response. The second exits 2 with
`insufficient-records`. One recording cannot supply five observations.
For a runnable failure, follow the [greeting walkthrough](../README.md#find-the-failure-and-check-the-fix).
The [synthetic fixture test](../crates/agentcarousel/tests/reliability.rs)
checks this separate example with a failure on repetition three.

```text
Executions passed                 59/60 [98.3%]
Tests passing every repetition     11/12 [91.7%]
Inconsistent tests                1
Critical failures                 0
Missing evidence                  0
```

## What was observed?

Synthetic inputs are invented for a test. Replay rescores saved responses.
An observed tool request shows what the agent asked for. A simulated return
does not show that a real system changed. Treat agent-reported actions as
claims. Unavailable evidence stays unknown, even if the response is correct.
Proving that no forbidden call occurred needs complete coverage.

## Read the Rust and JSON fields

[Report](../crates/agentcarousel/src/core/reliability.rs) is a derived
view. Read `summary.reliability` in a saved fixture run or directory record,
`data.summary.reliability` in the fixture command envelope, and
`reliability` in directory output, partial reports and authored offline replay.
An older aggregate alone gives no repetition counts. Leave the field absent.
Existing case totals and representative responses describe a different unit.

| Type | Meaning |
| --- | --- |
| Grid | Internal input of ordered names, distinct modes, positive repeat, excluded test count and one source. At most 4,096 slots. Reject an invalid position, mode or repetition, zero attempts on a scored slot, or a second settlement. Restore the original plan and observations. |
| Source | `fresh` for target execution, `recorded` for authored recordings or `fixture` for local mocks and synthetic responses. Count the original observation once on replay. A rescore makes no new model call. |
| Counts | All fields are integer counts starting at zero. Report flattens these fields and repeats them under each key of `modes`. Divide `passed` by `planned` and `perfect` by `selected`. Zero denominators have no rate. `filtered` counts tests outside the selection. |
| Test | One ordered row per position with a display name, planned, passed and failed executions. `inconsistent` requires a pass and a failure in the same mode. Count each such test once overall. |
| Execution | Ordered by one-based position, repetition and declared mode. Read the original reason, method, observation origin, safe expected and actual descriptions, explanation in `message` and optional local trace reference. Null means unavailable. Variant numbers are local to a test. A reference grants no access. |
| Reason | `matched`, `mismatch`, `missing`, `unobserved`, `review-required` and `execution-failed` count toward completed. Only matched earns credit. Pending, interrupted, cancelled and skipped stay planned without a verdict. |

Completed is the sum of passed, failed, inconclusive, review and error.
Missing counts inconclusive executions without required evidence. Critical
counts failed executions marked critical. Attempts count worker attempts
including retries on the same slot. Retries add no samples. Later human
reviews leave the original settlement intact.

For example, a single instruction-mode test with two repetitions and one
retry can have `planned = 2`, `attempts = 3`, `passed = 2` and `perfect = 1`.
Submitting repetition two again fails. See the
[settlement checks](../crates/agentcarousel/src/core/reliability.rs).

## Use in CI

Read the exit and both counts. A successful JSON command envelope describes
command processing. A severity gate can allow lower-rated failures through
without changing either count. Unrated failures still block the gate.
Invalid input exits 2, configuration errors 3 and unavailable recordings 5.
A required baseline must exist. Missing project evidence exits 4 and a
missing directory baseline exits 5. Check comparison separately.

Fixture runtime errors exit 4, observed failures exit 1 and incomplete
or review-only results exit 6. Directory decisions retain their own priority
for confirmed violations. Never treat a nonzero exit as an all-pass result.
A verified archive can contain a failed evaluation. Use `agc verify` for
integrity and inspect the original checks for behavior. Restore the original
record if its summary disagrees with the observations.

## Find a saved result

Run `agc history` to list the latest 20 runs in the configured history
database. Use `--limit 1` for the newest. Pass `--config FILE` to both
commands when using a separate SQLite configuration. For a directory project, use
`agc history --project ./desk` and the same `--project ./desk` on `show`.
Reading history does not start the target. Standalone authored offline
bundles produce an immediate replay summary without writing a history row.

With the synthetic history created by `saved_failure`, these commands inspect the newest
run and its failure. The third command exits 5 because the selection
excluded that test.

```sh
agc history --limit 1
agc show delayed-shipment
agc show parcel/test-13
```

Use `agc show RUN_ID` for the whole run or
`agc show --run RUN_ID delayed-shipment` to pin the test to a run.
Copy the full ID from history. Exact run IDs take precedence. A literal
case-insensitive run prefix must be unique and cannot also match a test
in the newest run. Test IDs are exact and case sensitive. No lookup
searches older runs for a similar test or opens a reference as a file.

| JSON error | Exit | Recovery |
| --- | --- | --- |
| `not_found` | 5 | Check the store, exact ID and selected tests. |
| `ambiguous` | 5 | Supply the complete run ID. |
| `inaccessible` | 4 | Check the project directory and read access. |
| `unreadable` | 4 | Restore the original record and check integrity. |

### Read the saved view

The Rust `Saved` view appears in `data` for `show` and in newest-first
`data.runs` for `history`. An empty history gives an empty array.
The run `id`, `project`, `target` and `suite` identify the selection.
Fixtures use the recorded skill or agent, its declared version when available,
and the bundle version or file digests. Directory records use the project
path and manifest and suite digests. Use JSON for full revisions.
`provisional` flags pending review or incomplete work. `reliability` uses
the counts above and is null for aggregate-only history.

Only an exact test selection supplies `detail`. It holds the test ID,
user input, required and forbidden calls, and attempts keyed by one-based
repetition and mode. Fixture severity is the original rating when present.
Read assertions in recorded order. Null means unavailable.
For a mixed result the terminal focuses on non-passing repetitions. Use `--verbose`
to see individually captured fixture replies. A representative reply
cannot fill a missing repetition. Simulated result counts describe mocks.
Directory attempts include evidence classes, execution grant presence,
ordered requests, one-based positions of argument differences for matching
tools, captured process status and scrubbed output. An empty request list
alone cannot prove that no action occurred. Check the evidence class.
Directory baseline status describes the entire compatible mode.

Use `agc run --preview` to review the next selection and permissions.
Use `agc compare` to check compatibility before claiming an improvement.
For project runs with a comparable baseline, `comparison.regressions`
counts tests marked as regressions by the comparison engine. The run
also includes the reviewed project, target, suite and `suite_version`
digest. The `next` command scopes inspection to the saved selection. An absent
comparison gives no regression count.


### Follow progress

The Rust `Progress` tracker starts with the selected IDs and a positive
repeat count. One completed event for test A in a two-test, two-repeat
run gives `Completed 1/4 [25%]`. Sending the same repetition twice leaves
that count unchanged. An unknown test, a gap or an out-of-range repetition
produces no update. Skipped work stays in the planned denominator.
Use the final checked report for the verdict. Interactive progress goes to
stderr and is disabled in JSON mode.

## Compare a repair

Choose the exact run you reviewed. Inspect the failure, try a focused fix,
then rerun the original full plan. In this synthetic example, `r12` is the original
fixture run and `r13` is the full rerun. Substitute the actual IDs.
Use the [walkthrough](../README.md#find-the-failure-and-check-the-fix) for
copyable run commands or the [planning guide](run-planning.md) for fresh execution.
Tagging sets or replaces the stable reference, so check the selected baseline first.

```sh
agc history
agc show --run r12 delayed-shipment
agc compare tag r12 --name stable

# Debug with --filter delayed-shipment --repeat 1, then rerun the full plan.
agc compare
agc compare r13 --baseline r12 --json
```

With only the focused run available, automatic comparison exits 5. For planned runs it needs a stable pin and
selects the newest eligible later run in the same history, skipping filters,
unfinished plans and different evidence populations. Local project pins use
verified archives in their own mode. A deleted tag target cannot select a
longer ID. Restore the record or review another baseline. Use explicit IDs
to inspect limited comparisons. Aggregate-only history retains the prior
same-skill lookup. Directory behavior snapshots lack a pair of run IDs.

In the [synthetic adapter test](../crates/agentcarousel/tests/agent_adapter.rs),
repetition three opens a trace before checking shipment status. The rerun
checks status first. Executions rise from 59/60 [98.3%] to 60/60 [100%].
Tests passing every repetition rise from 11/12 [91.7%] to 12/12 [100%].
The observed change alone cannot establish cause or predict future runs.

### Read the comparison

Read `data` in the CLI envelope, `comparison.delta` for a project comparison
or the optional dashboard's `/api/compare?a=r12&b=r13` response. The API
uses the project threshold and accepts a baseline tag. Use the CLI to
inspect rejected pairs. JSON contains raw numbers.

| Field | Meaning |
| --- | --- |
| `subject.conditions` on each saved run | Optional [Conditions](../crates/agentcarousel/src/core/models.rs) captured before dispatch. Required SHA-256 hex digests cover grant, evaluator and generation settings. Each selected test ID maps to three digests in input, rubric and seed order. Missing conditions cannot establish a match. |
| `baseline_run_id`, `current_run_id` | Frozen IDs. Compare the same ID only for a self-check. |
| `scope` | Null without both plans. Otherwise `previous` and `latest` keep all planned counts. `execution_delta_pp` and `perfect_delta_pp` are latest minus previous in percentage points. |
| `scope.conditions` | Each factor is `same`, `changed` or `unknown`. `source` and `target_versions` are previous/latest pairs. A null version means unavailable. A target change is expected during a repair. A model name alone cannot verify the weights. |
| `scope.matched` | Test ID to previous/latest Test pair. Both need complete pass or failure evidence, the same test settings, mode, origin, evaluator, grant and repeat count. Inspect `previous_inconsistent` and `latest_inconsistent` by ID. |
| `scope.full` | True only for distinct runs with matching ordered suites and complete matched selections. Read `added`, `removed`, `changed` and `incomparable` separately. Empty lists mean none. `additional_executions` counts planned slots for added tests. |
| `cases`, `comparable_cases`, `regression` | Raw per-ID rate and score gates, including errors and different sample sizes. Deltas use fractions, with null for unavailable case metrics. Check scope separately before claiming improvement. |

The default threshold is 0.05. A drop larger than the configured threshold
or a critical test losing pass rate exits 1 even if the average rises.
Exit 0 means the gate did not fire. Unequal repeats can still yield raw
rates. A changed judge, incompatible mode or disjoint selection exits 2.
For example, a judge change leaves `scope.matched` empty with
`scope.conditions.judge` set to `changed`. Restore the original judge and
rerun. A missing observation limits that test. Never count it as a pass.
See the [positive and negative CLI examples](../crates/agentcarousel/tests/reliability.rs).

## Export and verify a run

A failed test still produces useful evidence. From the repository root,
use fresh output names and run the following offline example.

```sh
agc run examples/skills/parcel-review --offline --ci --html results.html --evidence original.tar.gz --json
agc verify original.tar.gz --json
agc export --last 1 --out evidence.tar.gz --json
agc verify evidence.tar.gz
```

Open the HTML for a summary. The fixture archive contains Markdown
(`report.md`) and machine-readable results (`run.json`). Both use the
[Report fields](#read-the-rust-and-json-fields) above. The separate case
table includes excluded cases. A later export can have different packaging
metadata. Keep the original bytes and any independently recorded digest.

- **Select one run.** Use the same history database as the run.
  `--last 1 --out FILE` selects the newest saved row. For a specific run,
  substitute its full ID for `--last 1`. A unique prefix resolves once.
  [ExportReceipt](../crates/agentcarousel/src/cli/export.rs) requires
  `data.run_id` (the full string ID) and `data.paths` (one file path).
  A successful example is `{"run_id":"r12","paths":["evidence.tar.gz"]}`.
  Repeating the export to the same file exits 4 with `runtime_error`.
  Choose an unused path. For an ambiguous ID use the full key from history.
  Multiple runs use a separate archive index with original and reviewed totals.
- **Check integrity offline.** Pass a gzip tar archive or its extracted
  bundle directory. A valid archive exits 0 even when the evaluation failed.
  Read `data.status` (`integrity_only`), `signature`, `files_verified` (count),
  `conformance` and `spec_version`. For a checked fixture plan, `run_id` and
  `reliability` carry the original ID and recomputed result. Without a plan
  both are absent. `evaluation` reports the recorded overall status when
  available. A changed listed file returns 1 with `verification_failed`.
  Inconsistent identities or counts return 1 with `nonconformant`.
  Restore the original file. A missing path returns 4. An unsigned manifest
  cannot prove authorship.
- **Check a directory runtime record.** Use `agc verify --runtime run.json`
  for the JSON produced by that runtime's `--evidence`. Add `--sha256`
  with a separately trusted `sha256:` digest of the canonical record.
  This reader returns top-level `valid`, `exit` and, on success, `run`,
  `digest`, `reliability` and `evaluation_exit`. An invalid record or digest
  returns 4. A fixture archive's inner JSON cannot replace the archive.
- **Control disclosure.** Extra fixture replies require `--capture-responses`
  during execution and `--include-responses` on export. Missing capture
  produces a warning and zero extra replies. System prompts default to
  digest markers. Review inputs, representative outputs and attachments
  before sharing. Credential scrubbing is best effort.

For both execution names, `--ci` disables prompts. When a directory plan
lacks approval, exit 6 with `status: review_required` reports `planned`
executions, `started: 0`, a message and `next: agc review`. Inspect
`reason` for `approval_missing`, `suite_changed`, `plan_changed` or
`permission_required`. The last includes mode gates, the others include
review progress. Review the current suite and permissions before retrying.
See the [changed suite](../crates/agentcarousel/tests/run_plan.rs) and
[altered archive](../crates/agentcarousel/tests/reliability.rs) checks.
