# Run tests with AgentCarousel 0.20.0

Use `agc carousel` or `agc run`. Both names select the same command.
Each fresh invocation gets its own run ID and records how it was started.

Try these from the repository root. The final command is a negative check.
It exits 2 before opening history or starting a target.

```sh
agc carousel --help
agc run --offline --example
agc run examples/skills/parcel-review --offline --json
agc run --repeat 0
```

## Update a script

| Previous interface | Current interface |
| --- | --- |
| `agc test` or mock `agc eval` with fixture paths | `agc run PATH --offline`. Drop the boolean after the flag. |
| Carousel with `--replay` | `agc carousel --offline --suite fixtures` in a skill project. This keeps verified project archives and baseline checks. |
| `--runs N` or `-n N` | `--repeat N` sets total passes per selected test and mode. |
| Live `agc eval` | Preview the target or adapter and review the digest. Use `--approve-plan DIGEST` with the same settings. |
| Batch generation | `agc run PATH --batch --repeat 1 --preview`. Review before submission. Inspect each returned ID with `agc batch status ID` and `agc batch fetch ID`. |
| Result lookup | Use `agc history`, `agc show ID`, `agc compare` and `agc verify ARCHIVE`. |

The retired commands and switches are rejected. Existing records remain in place.
Review any automation that previously assumed a single fresh attempt.
A Project stores settings and history. A Target is the skill, agent or system
under test. A Suite orders Tests. A Run executes the selection. Each Result
explains the outcome and its evidence.

## Which settings win?

For [project model settings](../crates/agentcarousel/src/cli/profile.rs),
`agc config --show` displays the source of each value. Later values win.
Read user configuration (`$XDG_CONFIG_HOME/agentcarousel/config.toml` with
an absolute base, otherwise `~/.config/agentcarousel/config.toml`), then
`agentcarousel.toml`, then `agentcarousel.local.toml`. Within a file,
discovery and generator settings override the shared model. Then apply
`AGC_MODEL` and `AGC_ENDPOINT` for those two roles, then explicit flags.
Judges use their own settings. Changing provider clears the inherited endpoint.
For a project, `--repeat` overrides the configured `carousel.runs` count.

For commands using the [shared configuration](../crates/agentcarousel/src/cli/config.rs),
start with built-in defaults. Load **one** base file. An explicit `--config FILE`
must exist. Otherwise use `agentcarousel.toml` in the working directory,
then `~/.config/agentcarousel/config.toml` if the first is absent.
[Local settings](../crates/agentcarousel/src/cli/local_config.rs) in
`agentcarousel.local.toml` override generator and judge models and endpoints.
Explicit command flags win. Fix invalid TOML before retrying.

For [SQLite history](../crates/agentcarousel/src/reporters/history.rs),
`[report].history_db` wins over `AGENTCAROUSEL_HISTORY_DB`, then the user
default applies. Keep the same database for inspection, comparison and export.
A project manifest selects its own target and inputs. Directory runtime
approvals are separate. Check the resolved plan before sending data.

## Select and approve

[Run options](../crates/agentcarousel/src/cli/workflow.rs) accept optional
project or fixture paths. Start in the project directory or supply its path.
Use `--suite fixtures` or `--suite suite.json` when both project kinds exist.
For standalone generation specify a project-relative fixture and a model.
The [planning reference](run-planning.md) covers target and tool permissions.

- Fresh runs default to five repetitions unless configured. Select with
  `--filter TEXT` and `--tag NAME`. Fixture paths also support ID globs and
  `--filter-tags` for a comma-separated list. Correct invalid or empty selections.
- `--preview` starts zero executions. Review destinations, permissions and
  counts. Recheck after changes. A configured local target also needs independent
  `agc trust` authorization. Directory runtimes use `agc review` grants.
  `--ci` disables prompts. A missing approval returns 6.
- `--offline` alone reads the [pinned local bundle](offline.md).
  Its preview returns selected, repeat and planned counts without scoring.
  With a fixture path, AGC scores local mocks and saves a local history entry.
  Use `--mock-dir DIR` to override the configured directory. Local rules and
  golden files are supported. Executable evaluators and external judges are refused.
- A fixture mock defaults to one observation per test.
  For a single pass match only `case_id`, as in the
  [debug example](../examples/greeting/after/answers.json). To replay multiple
  synthetic observations, give each `agent_response` a unique exact
  `args_match` such as `{"case_id":"demo/greeting","repetition":1}`.
  Supply every one-based position through N. A missing or duplicate position
  rejects the run. One unnumbered reply cannot supply five observations.
  Use the pinned bundle for original execution IDs and observed tool traces.

## Advanced fixtures

[EvalArgs](../crates/agentcarousel/src/cli/eval.rs) supplies fixture engine
settings through the same parser. Choose a generator, an explicit
`--agent-cmd` program or an `--agent-url` HTTP adapter. A program inherits
the local environment. Review its code and dependencies independently.
Use `--agent-token-env` for a token reference. HTTP requires HTTPS unless
explicitly allowing literal loopback. Tool returns are simulated.

Select rules, golden, process, judge or all with `--evaluator`. Use
`--judge` to authorize judge selection and review the plan before sending
anything. `--judge-recordings` sends mock responses to that judge and
requires separate approval. This is an external operation. Use
`--generator-endpoint` and `--judge-endpoint` for separate destinations.
`--timeout` is in seconds and defaults to the runner setting. `--concurrency`
sets the worker limit for parallel single passes. Repetition and fail-fast
use the ordered plan. Batch submits one provider job per repetition and
returns ordered `batch_ids`, case count and repeat count. Check accepted
jobs before retrying a partial submission.

[FixtureRequest](../crates/agentcarousel/src/cli/workflow.rs) carries preview
(default false), optional approval digest and optional new `--html` and
`--evidence` files. Use distinct unused destinations. With no explicit outputs,
project runs keep their regular archives and fixture runs keep history.
HTML summarizes verdicts. Verify the archive separately. Verification can
succeed for a failing run.

## Exit codes

JSON is automatic on redirection. Read the command exit as well as the
result. Exit 0 indicates success, 1 a failed evaluation or regression,
2 invalid arguments, 3 configuration errors, 4 project or execution errors,
5 missing inputs and 6 pending review or inconclusive evidence.
See the [binary checks](../crates/agentcarousel/tests/command_migration.rs)
and [synthetic execution checks](../crates/agentcarousel/tests/run_plan.rs).
