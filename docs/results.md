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
