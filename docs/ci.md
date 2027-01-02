# Catch a regression in CI

[Carousel replay](../.github/workflows/carousel.yml) checks the [Scribe example](../README.md#test-a-local-model) on pull requests. It changes one prepared reply, checks that AGC catches the substitution, then restores the answer. Both comparisons use the original passing baseline.

## Run it locally

[Build AGC](../README.md#installation) and install `jq`. From the repository root, run the [same script](../scripts/scribe-demo.sh) with Bash.

```sh
bash scripts/scribe-demo.sh
```

Each run prints a new reports directory. This is a saved summary from the local demonstration.

## Scribe · synthetic offline checks

Six prepared replies per run. No model calls. Archive integrity and test results are checked separately.

| Scenario | Executions passed | Regressions | Evaluation | Archive | CLI exit |
| --- | --- | --- | --- | --- | --- |
| passing | 6/6 [100%] | Baseline | pass | Verified | 0 |
| regression | 5/6 [83.3%] | 1 | fail | Verified | 1 |
| repaired | 6/6 [100%] | 0 | pass | Verified | 0 |

### Detected substitution in `scribe-quickstart/unclear-name`

- Expected `REVIEW | transit room | 50 mg | bedtime`
- Received `DRAFT | tramadol | 50 mg | bedtime`

## Try GitHub Actions

Open [Carousel replay](https://github.com/agentcarousel/agentcarousel/actions/workflows/carousel.yml) and select a **Scribe** job. With write access, use **Run workflow** on a branch containing this example.

- `passing` runs the baseline.
- `regression` deliberately fails the job after verifying the evidence.
- `repaired` checks all three results. The default `all` also tests the parcel skill across revisions.

Download **scribe-replay** within seven days for JSON results, HTML reports and archives. Extract the artifact and run `agc verify regression.tar.gz` for the failed scenario. A valid archive can document a failed test.

## Check your own skill

Copy [skill-ci.yml](../examples/skill-ci.yml) to `.github/workflows/skill.yml` in a skill repository with synthetic fixtures and prepared replies at its root. Review the [reports and retention settings](reference.md#ci-and-reports) before sharing them.
