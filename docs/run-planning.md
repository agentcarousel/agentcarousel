# Review a run before it starts

Preview the ordered tests, how many times they will run, where data goes and
which tools the target can use. Preview sends no requests. Local generation is
fresh execution. A simulated tool result describes the tool response only.

From the repository root, preview a skill with six fixture tests. The
placeholder model needs no installation for this preview. Expect 30 planned
executions and zero starts. The second command
rejects zero repetitions before contacting the target.

```sh
agc carousel examples/skills/parcel-review --model ollama/example:small --preview
agc carousel examples/skills/parcel-review --model ollama/example:small --repeat 0 --preview
```

For skills and fixture files, review the displayed inputs and destination.
For a framework agent, also inspect `agc trust --target local --show` and
authorize the exact integration separately. Replace `--preview` with
`--approve-plan DIGEST` only after independent review. Never pipe a preview
straight into approval. A changed file, target, setting, selection or count
requires a new review. CI stops with `review_required` and zero started
executions when approval is missing.

For a directory runtime, use `agc review --preview` with the same selection,
mode, endpoints and count. Review expected behavior, requests and any isolated
execution separately. Apply the corresponding review options before running.
An existing HTTP service cannot receive real execution permission.

## Local Rust interfaces

[Planning](../crates/agentcarousel/src/cli/planning.rs) operates below command
dispatch. It uses the current fixture, application trust and directory loaders.
The types are internal. They carry no authority from serialized input.

| Type | Required inputs and result |
| --- | --- |
| Options | Missing target and suite require an unambiguous source. Choose `--suite fixtures`, a project-relative fixture file or the directory runtime's `--suite suite.json`. Target labels are `skill`, `fixture`, `local` or the directory runtime name. Exact `--tag` intersects a case-sensitive ID or description substring from `--filter`. Directory cases use kind as tag. Omit both for the full selection. |
| Source | The loader supplies project, target, suite, binding digest, destinations, permissions, ordered modes and supported choices. Use `--tools none` for instructions, `simulated` for simulated returns and `real` for separately approved isolated actions. Unsupported choices fail. Directory mode `all` selects all three. |
| Plan | Resolve a nonempty ordered list of distinct IDs. Retain original indices and total. Explicit `--repeat` sets total passes per mode, then a configured count applies, then five. Require 1 to 4,096 planned executions, at most 1,000 repetitions for directory evidence. Preview, CI and fail-fast default to false. JSON preserves numeric counts. |
| Trial and Step | Each repetition covers the selection in each mode. Position, repetition and attempt start at one. Settle carries the result and a failure flag. Retry keeps the trial key and checks current permission again. Cancel ends dispatch. Both current adapters allow one attempt per trial. |
| Dispatch and History | The fixture adapter provides a plan, current-grant callback and progress callback. The executor records one run ID, planned and started trials, attempts, accepted rows and an optional stop reason. A missing reason means the grid completed. Cancellation, interruption, revoked permission and fail-fast preserve planned counts. Inspect partial records before retrying. Only complete runs proceed to archive verification. |

A focused run cannot establish a full-suite baseline. Fixture history keeps
excluded rows separate. Directory evidence stores completed attempts in the
verifier's mode, case and repetition order. Execution follows the reviewed
pass order.

Run the [synthetic CLI checks](../crates/agentcarousel/tests/run_plan.rs)
with `cargo test --frozen -p agentcarousel --test run_plan`. They use local
test servers. [Scheduler checks](../crates/agentcarousel/src/cli/planning.rs)
exercise retries, invalid limits and cancellation without a provider.
