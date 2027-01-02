# Review a run

From the repository root, preview six tests with five repetitions each. The placeholder model requires no installation. Expect 30 planned executions and zero starts.

```sh
agc carousel examples/skills/parcel-review --model ollama/example:small --preview
```

Check the inputs, destination, tools and count. Use your actual model for a new preview before approval. Zero repetitions exit 2.

| Project | Approval |
| --- | --- |
| Local Ollama skill or rules-only generation | Run directly on loopback, including forwarded ports. Use `--dry-run` (alias of `--preview`) to inspect first. |
| CI, external destinations or judges | Replace `--preview` with `--approve-plan DIGEST` after reviewing that exact plan. |
| Framework agent | Also inspect `agc trust --target local --show` and approve the integration separately. |
| Directory runtime | Run `agc review --preview` with matching settings. Review expectations, requests and isolated execution separately. Existing HTTP services cannot receive real execution permission. |

Repeat review after changes. `--ci` stops on missing approval. Never pipe a preview into approval.

If an automatic baseline has no comparable cases, AGC keeps the new result and the old baseline. JSON reports the skipped baseline ID in `comparison_skipped`. An explicit `--baseline` or `--require-baseline` still requires a valid comparison.

## Run options

| Option | Meaning |
| --- | --- |
| `--repeat N` | Total passes per test and mode. [Fresh default 5](command-migration.md#configuration-precedence). |
| `--filter TEXT` | Case-sensitive ID or description match. Fixture paths also support ID globs. |
| `--tag NAME` | Exact tag within the selection. Directory tests use kind. |
| `--suite` | Choose `fixtures`, a project-relative fixture file or directory `suite.json`. |
| `--tools` | `none` for instructions, `simulated` for mock returns, `real` for approved isolated actions. Directory `--mode all` selects all three. |
| `--offline` | [Score local data](offline.md). A local model run is fresh execution. |

## Rust interfaces

[Planning](../crates/agentcarousel/src/cli/planning.rs) resolves Options and a trusted Source into a Plan of distinct ordered IDs. Keep 1–4096 executions and at most 1000 repetitions for directory evidence. Correct empty or unsupported selections before retrying.

Dispatch rechecks grants. A Trial uses one-based position, repetition and mode. A retry keeps that key. Current adapters allow one attempt. History preserves planned and started counts, accepted results and any stop reason. Cancellation and `--fail-fast` keep the original denominator.

[FixtureRequest](../crates/agentcarousel/src/cli/workflow.rs) accepts optional preview, approval digest, HTML and evidence paths. Use distinct unused paths. [Rust checks](../crates/agentcarousel/tests/run_plan.rs) exercise approval and refusal.
