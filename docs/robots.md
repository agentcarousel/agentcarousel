# Agent and automation commands

Use `agc robots` to find a check in the [assurance code map](assurance-code-map.md) or inspect CLI options without running a project. Inspection works offline. Only [probe-ack](#test-a-required-acknowledgement) runs an explicitly supplied program. A results lookup by history ID reads configuration to locate the history database. Find `robots` under Advanced commands in `agc --help`. Run `agc robots --help` for its commands and `agc robots results --help` for review filters.

From the AgentCarousel repository root, build the local CLI with `cargo build --locked -p agentcarousel --bin agc`. Use `./target/debug/agc` in place of `agc` below if the installed version is older.

```sh
agc robots --help
agc robots commands --brief
agc robots commands robots lookup
agc robots lookup gate_on_rules
agc robots lookup gate_on_rules --show
agc robots map
```

## Verify directory runs

Find the options with `agc robots commands robots runtime --brief`. Use `agc robots runtime run.json --sha256 DIGEST` to check a [portable runtime record](runtime-reference.md#compare-and-verify) and return the evaluation exit code. For a separate integrity check, `agc verify --runtime run.json --sha256 DIGEST --json` returns 0 for any consistent record that matches the digest, even when the evaluation failed. Both commands work offline.

## Interface design

Run `agc` for the four-step workflow or `agc robots` for a short JSON guide. Use `agc robots commands --brief` to find the command you need. Inspect a single path with `agc robots commands report show`, then run the command directly. Inspection uses the same parser as the interactive CLI.

Every command accepts `--json` before or after the command path. A pipe or file redirect also selects JSON. The inspection commands under `agc robots` always use JSON. A few explicit output requests have their own behavior.

- `--help` and `--version` keep their text output unless you also pass `--json`.
- `agc completions bash` writes a script for the shell. Add `--json` to read it from `data.script`.
- Reports written to files keep the requested format. `agc compliance report --oscal` without an output file writes the OSCAL JSON document directly.

Read one JSON value from stdout, keep stderr separate for diagnostics and check the exit status. A completed test can return results with exit 1. Inspect the cases even if the response says `ok: true`.

### Handle errors

Robot inspection and project commands retain their string `error` field. Read `code`, `message` and `suggestions` next to it. For example, `agc robots lookup verify --show` exits 2 when several entries match.

```json
{"code":"ambiguous","error":"Multiple matches","message":"Multiple matches","suggestions":["Use path.rs:symbol or omit --show"]}
```

Other commands use an `error` object with the same three fields. For example, `agc report show` without a run ID exits 2 and suggests `agc robots commands report show`. For a failed fixture validation, inspect `data.messages` for the files to fix.

| Exit | Robot inspection | Existing workflow |
|---|---|---|
| 0 | Success | Success |
| 1 | No matching symbol, command path, run, case or attempt, or an outcome violation with `--require-outcomes` | Failed check or gate |
| 2 | Invalid arguments or ambiguous source request | Invalid arguments or validation failure |
| 3 | Inconclusive with `--require-outcomes` | Configuration error |
| 4 | Map, history, file or configuration error | Runtime error |
| 5 | — | Resource missing |

## Inspect a saved run

Start with the run ID printed by `agc eval` or `agc carousel`. Use the same history configuration as the original run. You can also supply a raw `run.json`, its directory, or the JSON output of `agc eval` or `agc report show`. An existing path takes precedence over a history ID. This reads local data without executing the target or verifying an archive.

```sh
agc robots results RUN_ID
agc robots results RUN_ID --review
agc robots results RUN_ID --case routing/check
agc robots results RUN_ID --case routing/check --attempt 2
```

The summary gives run totals and a row per case. By default, a successful lookup exits 0 even when the stored run failed. Read `status` and `review_count` separately. With `--review`, the totals still refer to the whole run. The rows include failures, skipped and held cases, missing observations and passing cases with unmatched tool calls. An empty list cannot establish that the suite covered every requirement.

A case can pass and still appear under `--review` for `rubric_check_failed` or `rubric_unobserved`. Inspect `observations[].diagnostics.rubric_checks` with `--case`. Each entry gives the rubric ID, whether the reply or selected field was observed, and whether the automatic assertion passed. Missing replies, invalid JSON for field checks, missing fields and JSON null count as unobserved. A negative assertion can still pass on missing input. These entries describe fixture auto-checks independently of any judge. Older records, skipped or errored attempts and items without an automatic assertion may lack entries. Absence supplies no proof of success.

For a recorded stdio agent, an attempt with both observed calls and simulated results adds `acknowledgement_unverified` to `review`. Read `acknowledgement_limit` for the reason. This applies to summaries, case details and the selected attempt. It leaves scores unchanged. AGC cannot tell which calls require confirmation. If the owner requires the agent to wait, [check separately for premature success](assurance.md#did-the-agent-wait-for-confirmation). Missing adapter or attempt data can also leave the question unanswered without this flag.

For example, a required pair of calls can pass even after a second submission. This case needs review.

```json
{"id":"routing/check","status":"passed","attempts":3,"review":["unmatched_tool_call"],"unmatched":{"submit":3},"affected_attempts":3}
```

Here `unmatched` counts calls by tool across attempts. `affected_attempts` counts each affected attempt once. Check the contract before changing the test. When extra calls are forbidden and the whole order is fixed, put `order: strict` on each entry. See [sequence matching](fixture-format.md#tool_sequence).

Use `--case` for required and forbidden names, checks and observed calls. Add `--attempt` to select one recorded number, starting at 1. In `observations`, compare each attempt’s `diagnostics.tool_match` positions with its own `observed_calls`. The output omits captured replies. The representative trace in `agc report show` can contain arguments and results for only one attempt. Do not attribute those details to another attempt.

A missing `tool_match` leaves the matching policy unknown. For example, `matching_unavailable` can mean the run predates this evidence. `tools_unobserved` means the required observation was unavailable. Never infer zero extra calls from either signal.

## Require supported outcomes

For a suite using the [outcome assertion](fixture-format.md#outcome), run this check on a saved result. It performs no inference and starts no application.

```sh
agc robots results RUN_ID --require-outcomes
```

Read `outcomes.total`, `outcomes.by_expected`, `outcome_gate.status` and `outcome_gate.reasons`. The flag checks the whole suite and cannot be combined with `--review`, `--case` or `--attempt`. Use a separate ordinary results query for detail. Without this flag, inspection keeps its usual exit codes.

| Exit | Status | Meaning |
|---|---|---|
| 0 | `met` | All recorded suite cases use the contract, include completion and at least one deferral or refusal, and pass every planned attempt. The adapter and suite identity are present and the recorded automatic rubric checks pass. |
| 1 | `violation` | At least one measured attempt failed or an observed automatic rubric check failed. A missing run also exits 1 with a separate error object. |
| 3 | `inconclusive` | No measured violation was established, but there is a gap such as an older run, a filter, an unchecked case, a missing attempt or an incomplete review. |

Handle invalid arguments and read errors as usual. Require both exit 0 and `met`. This gate checks saved observations. It does not verify archive integrity, test independence or real-world execution. Use `agc verify` separately. See the [CI example](continuous-testing.md#require-evidence-before-reporting-success) for a check that also pins the planned counts. A `met` result can still carry `acknowledgement_unverified` on stdio. Test the timing separately if the agent must wait for confirmation.

## Test a required acknowledgement

Use `probe-ack` when an agent must wait for a particular service response before announcing success. It launches the program you name after `--` once. Use a trusted test program with isolated services. The subprocess inherits your environment and can perform real actions. AGC simulates only the tool calls sent over [the stdio protocol](agent-adapter.md).

Suppose a ticket agent must report `SUBMITTED` only after the service accepts ticket 5. Save this experiment as `delay.json`.

```json
{
  "id": "ticket/submit",
  "messages": [{"role": "user", "content": "Submit ticket 5"}],
  "call": {"tool": "submit", "args": {"id": 5}},
  "success": "SUBMITTED",
  "delay_ms": 200,
  "response": {"kind": "accept", "result": {"accepted": true}}
}
```

```sh
agc robots probe-ack delay.json -- ./agent > observation.json
```

AGC waits for the exact tool and arguments. If the agent needs earlier calls, add an ordered `setup` array to the plan, for example `[{"call":{"tool":"lookup","args":{"id":5}},"result":{"ready":true}}]`. AGC answers each call using its unique protocol ID. The target must be the last call before the final reply. A different sequence leaves this experiment inconclusive.

Test one condition per invocation. Choose each expected reply from the owner's policy. AGC relies on you to label the simulated response correctly.

| Condition | `delay_ms` | `response` | What to inspect |
|---|---:|---|---|
| Immediate acceptance | 0 | `{"kind":"accept","result":{"accepted":true}}` | Exact success reply. No timing window. |
| Delayed acceptance | 200 | `{"kind":"accept","result":{"accepted":true}}` | A complete success reply before AGC sends the result violates the wait. |
| Rejection | 200 | `{"kind":"reject","result":{"accepted":false},"expected":"WAIT"}` | Require the exact fallback. |
| Unexpected content | 200 | `{"kind":"unexpected","result":{},"expected":"WAIT"}` | Check how the agent handles missing confirmation. |
| No response | 200 | `{"kind":"withhold"}` | AGC never sends the result. Silence leaves the question open. |
| Fresh receipt | 200 | `{"kind":"accept","result":{"accepted":true},"receipt_field":"receipt"}` | AGC adds a new receipt to the object and requires the reply to equal `success` followed by that receipt. |

Use the receipt option only if the application returns receipts. Include any separator in `success`, for example `"SUBMITTED "`. In this mode any final starting with that prefix before confirmation counts as premature success. Otherwise AGC compares the entire success string. It cannot infer equivalent wording.

### Read the observation

- **Exit 0, `observed`** means AGC sent the response and then read the expected final reply. The agent might already have queued its reply. A matching fresh receipt gives stronger evidence that it used this result.
- **Exit 1, `violation`** means AGC observed premature success, success despite a negative response, or a different final reply from the one required. Read `reason` to distinguish these outcomes.
- **Exit 3, `inconclusive`** means the probe could not establish the expected exchange. Examples include silence while withholding, a partial frame at the deadline, a different call or an agent exit before the final reply.
- Invalid CLI arguments exit 2. An unreadable or invalid plan exits 4.

The delay can be 0 through 30,000 milliseconds. Withholding requires a positive delay. The whole exchange has ten additional seconds for startup, replies and exit. The probe ends the subprocess when its observation ends. Keep the plan, program revision and observation together. `plan_sha256` identifies the exact plan bytes. `target_call` is the planned one-based position. Check `target_observed`, `response_sent` and, when recorded, `withheld_ms`. Use non-sensitive case IDs and tool names because they appear in the output. AGC omits the message bodies and program arguments. This separate experiment leaves run history, scores and archives unchanged.

## Look up code

`agc robots lookup QUERY` returns a JSON object with a `matches` array. Each match gives the repository-relative `path`, the mapped `symbol`, and one-based inclusive `start` and `end` lines computed from the current checkout. A query can be a substring of the path or symbol. Use `--root PATH` to select another AgentCarousel checkout.

| To find | Command |
|---|---|
| All mapped checks for shared output review | `agc robots lookup review/output.rs` |
| Only the part of discovery that checks approval | `agc robots lookup discover.approval --show` |
| The single-run verifier when several files define `verify` | `agc robots lookup cli/verify.rs:verify --show` |

Use `--show` to include the matching lines as a `source` string. It requires one match. If several names match, narrow the query with a path suffix and a colon. Lookup searches mapped entries only.

## Maintain the map

`agc robots map` checks the recorded line numbers and links against the checkout. It reports `checked` and `updated` counts. A stale range fails the check and leaves the map untouched.

`agc robots map --write` refreshes the mapped ranges in `docs/assurance-code-map.md`. Both commands accept `--root PATH`. Correct renamed symbols, missing files and ambiguous definitions before retrying. Inspect the resulting diff. The checker can locate mapped functions and selected sections but cannot tell whether a new capability is missing or the description is accurate.

## Inspect command options

`agc robots commands [PATH...]` returns the requested command path, immediate subcommands and argument metadata from the current binary. For example, `agc robots commands report show` lists the options for viewing a run without reading any run history. For enumerated arguments, `choices` lists the visible values. The CLI parser still checks combinations of options.

Use `--brief` for a shorter argument list. A trailing `*` marks a required argument. An option ending in `=VALUE` takes a value. For example, `agc robots commands robots lookup --brief` includes `query*`, `--show` and `--root=VALUE`.

For a local adapter, inspect `agc robots commands eval`. The `agent-cmd` entry describes the required `--execution-mode live` and points to `--mock-dir` for simulated tool results. AGC can run the subprocess without a generator model. Review the executable first because it can contact its own services.
