# Moving to one way to run tests

Write down what the agent should do. Run those tests repeatedly, inspect a failed
repetition, fix the target and compare the same full selection again. A short
filtered run helps debug a failure. It cannot establish a full-suite improvement.

This reference records the **0.19.1 baseline** and the **proposed 0.20.0
migration**. The examples in the design sections describe acceptance targets.
They do not announce availability.

## Reproduce the baseline without a provider

From the repository root run `cargo test --frozen -p agentcarousel --test command_migration`
with cached dependencies. The [integration tests](../crates/agentcarousel/tests/command_migration.rs)
start the checkout binary with isolated history, CI and JSON output. They
exercise local branches only. No endpoint or API key is needed.

| Input and test | What 0.19.1 does | Check at cutover |
| --- | --- | --- |
| Project with an empty `.agc/project.toml`, `routing_depends_on_files_and_flags` | `agc --json carousel --history --ci` exits 2 with nested `error.code=invalid_args`. Add `.agc/runtime/config.json` containing `{}` and the same arguments give a string error and `exit=2`. | Parse once. Reject invalid combinations before project resolution. |
| Directory, same test | Explicit `--mode real --history` forces runtime validation. Adding `--replay` to the two-marker CI example forces the other parser. Neither reaches setup. | Use one diagnostic for both command names. Reject ambiguous sources before dispatch. |
| Skill project, `selected_recordings_round_trip` | Initialize from SKILL.md, replay one rotation, inspect the same ID with `report show`, verify the archive. | Preserve the prompt digest, history lookup, comparison and independent verification. |
| Standalone YAML and explicit project directory, same test | Direct file with ID glob and directory with tag filter each pass one case and record the other as skipped. | Select in suite order. Carry exclusions separately. |
| Standalone JSON, same test | The same schema-1 bytes load as YAML but fail as a .json file (3). | Test paired concise YAML and JSON and reject a missing expectation in either format. Keep historical readers. |
| Agent starter, `ci_stops_at_untrusted_target` | HTTP starter with no trust digest exits 4 with `project_error` before history or adapter execution. | Require independently reviewed trust and exact execution approval even in CI. |
| New syntax, `proposed_options_are_not_legacy_aliases` | `run`, carousel's `--repeat`, `--offline`, `--tools` and zero replay rotations fail parsing (2). | Invert the supported cases, test alias parity and reject `test`, `eval`, `--runs` and zero repetitions. |

### Why two parsers disagree

Paths below start at `crates/agentcarousel/src`. In `cli/mod.rs`, completion
runs first. Then `runtime/project/mod.rs::run_project` asks
`runtime/project/command.rs::parse` about init, discover, review and carousel.
Replay opts out. Runtime, mode, execution/expectation/request/baseline approval,
agent endpoint or image flags force that parser even on errors. Otherwise a
successful parse needs a runtime config or an eligible inventory without a
project marker (init or CI). A parse failure can fall through to Clap's
`Cli`. Avoid probing with an unconfigured CI run. It can initialize a model.

`cli/project.rs::prepare` resolves the nearest project up to a Git boundary
or a single explicit project for fixture commands. `cli/test.rs::run_test`
uses the fixture runner. `cli/eval.rs::run_eval_command` handles mock, live,
adapter and batch paths. `cli/workflow.rs::execute` starts the executable
again through `child` with JSON, eval, count and run ID, treats exit 1 as
scored work, then reads history, compares and checks evidence. Directory
execution has its own store and approval checks. Merging only the help text
would leave both routes active.

## Proposed Rust boundaries

Use a single Clap command with a visible run alias. Parse options before
looking at files. Resolve inputs into validated values, preview the ordered
selection and exact permissions, then pass one approved plan to the executor.
Recheck scope, digests, grants, destination and expiry at dispatch and retry.
Never infer consent from a path, setup step, model response or CI variable
containing an unreviewed digest.

| Concept | Existing Rust owner and representation | Proposed boundary and synthetic example |
| --- | --- | --- |
| Project | Private `cli/framework::Project`, `cli/project::Skill` and directory `command::Project`, `review::Store` | Resolve one scoped project with settings and history. Renaming Desk keeps its ID. Reject two roots. |
| Target | Private framework `Target`, skill `Prompt`, runtime `review::Config`, serialized `core::RunSubject` | Pin skill instructions and host, independent agent and adapter, or a system composition. Reject agent A1 without an approved adapter. |
| Suite | `fixtures::load_fixture` produces `core::FixtureFile`. Directory review uses private `design::Suite`. Filtered cases are transient. | Order immutable test versions in suite S4. Select only applicable positions. Reuse S4 on a new target after checking assignment and coverage. |
| Test | `core::Case`, `CaseId`, `CaseInput` and directory `design::Case` | Greet v1 takes “Say hello.” and expects exactly “Hello!”. Direct loading is setup. A different reply expectation creates a new version. |
| Run | Private workflow `Record`, runtime `run::Run` and serialized `core::Run` with `RunId` | Freeze selection, modes, repetitions, limits, approvals and configuration fingerprint for U. Two tests × five repetitions × one mode plan ten executions. |
| Result | `core::CaseResult`, `CaseStatus`, `RunSummary` and directory `run::ModeResult` | Key by (U, position 2, repetition 3, mode). Preserve expected and observed reply, ordered trace, origin and failed assertion. A retry has a new attempt ID. Accept once and reject late settlement. |

Keep validation in Rust. Parse versioned files and storage records through
explicit adapters. Generate portable representations only from reviewed
schemas. Keep private paths, credentials and answer keys out of target input
and diagnostics. Resolve stable IDs by scope and kind plus immutable version.
A display name, digest or latest version alone cannot resolve identity. Retain
source bytes and provenance. Changed source locations require rebinding and
review. Preserve existing schema versions and original evidence on read.

The executable type example in `selected_recordings_round_trip` loads a
`FixtureFile`, decodes the response into `Run` and checks each `CaseStatus`.
It also exercises rejection before a run exists. The six boundaries above
describe ownership, without adding a second Rust model or a wire schema.

## Proposed command and option migration

Use `agc carousel` or its exact alias `agc run`. Both must share help, planning,
execution, evidence and exits. Remove the three retired spellings outright.
The table names regression targets, including tests to adapt at cutover.
Option destinations describe capabilities. Only the approved command names
and semantics are fixed.

| Existing invocation or option | Replacement and owner | Regression target |
| --- | --- | --- |
| `agc test PATHS --offline true`, bare fixture test, `agc eval PATHS` or `--execution-mode mock`, `carousel --replay` | `agc run PATHS --offline`. Resolve project mocks or explicit `--mock-dir`. Convert `--offline false` and `--no-offline-default` to explicitly authorized fresh plans. Never silently run live. | `selected_recordings_round_trip`, `mock_error_stubs`, `portable_projects` |
| `eval -n N`, `eval --runs N`, both carousel parsers' `--runs N` | `carousel --repeat N`, positive total per test and mode. Old eval defaults to one, directory accepts 1–1000, workflow reads `profile.rs` and `carousel.runs`. Preserve explicit approved counts. Fresh default five. | `proposed_options_are_not_legacy_aliases`, terminal rotation tests, reject replay beyond available observations |
| `--filter`, `--filter-tags`, `--fail-fast`, `--fail-on-severity` | Shared selection and exit policy. Keep ID globs and any matching tag. Use long names because `-F` means fail fast in test and filter in eval. Reject invalid or empty selections. | `selected_recordings_round_trip`, `test_exit_codes`, `compare` |
| `eval --target local`, `eval --execution-mode live --agent-cmd CMD` or `--agent-url URL` | Fresh `carousel` with trusted local, stdio or HTTP target. Keep `--agent-token-env`, `--allow-loopback-agent-http`, exact origin, ordered requests and simulated tool responses separate from agent claims. | `ci_stops_at_untrusted_target`, `framework_local`, `agent_adapter`, `execution_permissions` |
| `eval --execution-mode live`, `--model`, `--generator-endpoint`, `--disable-max-tokens`, `--seed` | Fresh run generator settings. Keep `--endpoint` distinct from agent and judge destinations. Resolve the `-m` collision (test mock directory, eval model). | `eval_live_mode`, `eval_run_hint_negative`, `compatibility_018` |
| `eval --evaluator rules/golden/process/judge/all`, `--judge`, `--judge-model`, `--judge-endpoint` | Run assertion policy. Preserve deterministic gates, rubric results and explicit judge authority. No external judge in replay. | `judge_mode_enforces_deterministic_checks`, `portable_projects` |
| `eval --execution-mode batch` | Approved fresh batch submission through the run planner. Keep `cli/batch_cmd.rs` status and fetch tied to saved state. | Add submit/status/fetch fixture with missing paths and mismatched IDs at planner integration. |
| `--config`, `--run-id`, `--timeout`, `--concurrency` | Resolve once with `cli/config.rs`, `local_config.rs` and `profile.rs`. Bind seconds, worker limit and effective settings. Preserve history identity and reject collisions. | `robot_mode`, `report_show_humanized`, `compare` |
| `--runtime`, `--agent-endpoint`, `--image`, `--mode`, `--preview`, `--ci` | Resolve target and modes (instructions, simulated, real, all) separately from tool grants. Keep `--resume`, `--approve-sha256` in discovery and `--approve-requests`, `--approve-expectations`, `--approve-execution`, `--approve-baseline` in review. | `routing_depends_on_files_and_flags`, `scripts/test-runtime-evidence.py`, `execution_permissions` |
| `carousel --history`, `report list/show`, `--baseline`, `--require-baseline` | `agc history`, `agc show`, `agc compare` and explicit compatible baseline gates. Keep directory records and SQLite/file history readable. | `selected_recordings_round_trip`, `compare`, `compatibility_018` |
| `--evidence`, `--html`, `--capture-responses`, internal `--progress-events` | Output adapters for the same Result. Retain opt-in private capture, scrub secrets, separate progress from JSON, preserve `export` and `verify`. | `export_evidence_pack`, `assurance_evidence`, `assurance_provenance`, `report_show_humanized` |

Today `cli/fixture_utils.rs::apply_case_filter` treats a glob compilation
error as a match for every case. Include `--filter '['` as a rejection
case before enabling dispatch through the new selection path.

Replay admits only local fixtures and distinct saved observations, each once.
Reject requests exceeding the recordings. No network, inference, target,
script, tool or external judge may run. A local model counts as fresh.
`--tools` is absent today. The execution policy owner must define accepted
values and capability checks with the plan owner before exposing it.
Simulated results cannot prove real effects. An observed prohibited call
fails even with a correct reply. Missing visibility is inconclusive.

### Callers to change together

- Replace the eval subprocess in `cli/workflow.rs` with the shared executor.
  Replace the generated five-rotation mock action in `cli/framework/init.rs`
  with `run --offline` over available recordings. Keep validate independent.
  Test the printed command and interactive launch with `scripts/test-carousel-terminal.py`.
  Check generated `frameworks/*` fixtures and adapters with `framework_local`.
- Update `cli/help.rs`, `help/examples.rs`, `framework/scan.rs`, the compact help
  in `mod.rs`, and the eval-specific adapter metadata in `robots.rs`.
  `completions.rs` and dynamic completion use the Clap tree. Exercise Bash,
  Fish and Zsh plus `robots` and `robot_mode` against that same tree.
- Update batch recovery, compare and compliance hints, promote's golden
  example, report help, dashboard index and review empty states, README
  and runner/model comments. Audit `cli/subject.rs`, `reporters/history.rs`,
  `cli/export.rs` and `verify.rs` for stored command strings. Keep old provenance,
  fixture scope text, archived examples and counts intact.
- In `.github/workflows/agentcarousel.yml` map the smoke loop to
  `run "$dir" --offline --filter-tags smoke` and parcel-review to
  `run examples/skills/parcel-review --offline`. Check exit and JSON artifacts.
  Move `scripts/test-calendar-tutorial.py` to an approved stdio run with
  `--repeat 2 --concurrency 1`. Move terminal script run IDs and filters
  to explicit offline runs. Test directory evidence separately. Update pinned
  consumers only with matching approved binaries, checksums and contract tests.
- Repeat the inventory with `git grep -nE 'agc (test|eval)|--runs|"(eval|test)"'`.
  Classify generated argv, hints, assertions and historical data separately.
  Also inspect Clap-derived names, config keys and aliases that lack literals.

### Proposed output and failures

Both `agc carousel --filter greeting --repeat 1 --preview` and
`agc run --filter greeting --repeat 1 --preview` should give this summary
for one matching test out of five in one mode.

```text
  Selected tests   1/5 [20%]
  Repetitions      1
  Planned          1 test execution
```

A larger synthetic run with one failed execution illustrates the two counts.

```text
  ✗ Handle a delayed shipment     4/5 [80%] · Inconsistent
    Repetition 3 opened a trace before checking shipment status.

  Executions passed                 59/60 [98.3%]
  Tests passing every repetition    11/12 [91.7%]
```

Inconsistent requires comparable passes and failures in one mode. Count all
planned positions, including interruptions and missing results. Count a test
as fully passing only across every planned repetition and mode. Preserve
later reviews separately. Archive integrity alone says nothing about success.

Use `cli/exit_codes.rs::ExitCode` as the starting point for one typed
outcome mapping. Proposed exits are Ok (0), Failed (1, inspect results),
ValidationFailed (2, fix the named field), ConfigError (3, repair settings),
RuntimeError (4, inspect infrastructure), NotFound (5, check the reference)
and approval required (6, review the exact request). Directory codes already
differ from fixture codes. The CLI and results owners must reconcile them
before cutover. Keep failed verification distinct from a failed assertion.

Use one JSON document on stdout. Adapt `cli/output.rs::JsonOutput` with
`ok`, canonical `command` and either typed `data` or `JsonError` with code,
safe message and suggestions. Return scored failures with their results.
Keep numeric counts, IDs, modes, origin, exclusions and unavailable evidence
explicit. Send progress separately. The results owner defines the final
schema and missing-value rules. The suite owner defines paired authoring,
canonical bytes and limits. The CLI owner resolves short options, profile
migration and batch syntax before implementation.
