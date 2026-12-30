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
The [synthetic fixture test](../crates/agentcarousel/tests/reliability.rs)
checks this separate example with a failure on repetition three.

```text
Executions passed                 59/60 [98.3%]
Tests passing every repetition     11/12 [91.7%]
Inconsistent tests                1
Critical failures                 0
Missing evidence                  0
```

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

In the synthetic Parcel Desk example, these commands inspect the newest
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
