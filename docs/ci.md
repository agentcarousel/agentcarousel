# Catch a regression in CI

[Carousel replay](../.github/workflows/carousel.yml) checks the [Scribe example](quick-start.md) on pull requests. It changes one prepared reply, checks that AGC catches the substitution, then restores the answer. Both comparisons use the original passing baseline.

## Run it locally

[Build AGC](../README.md#quick-start) and install `jq`. From the repository root, run the [same script](../scripts/scribe-demo.sh) with Bash.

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

Save this as `.github/workflows/skill.yml` in a repository with [synthetic fixtures and prepared replies](offline.md) at its root. It builds a pinned 0.20.0 CLI. Only upload reports you can share with everyone who can read the repository.

```yaml
name: Check skill
on: pull_request
permissions:
  contents: read
jobs:
  replay:
    runs-on: ubuntu-latest
    env:
      AGENTCAROUSEL_WORKLOAD: synthetic
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          persist-credentials: false
      - name: Install AGC
        run: |
          cargo install --locked --git https://github.com/agentcarousel/agentcarousel \
            --rev 6b6d753750f94f87da67db11fa79fa90e3e0a428 --bin agc agentcarousel
      - name: Check replies
        id: check
        shell: bash
        run: |
          set -euo pipefail
          out=$(mktemp -d)
          echo "reports=$out" >> "$GITHUB_OUTPUT"
          export AGENTCAROUSEL_HISTORY_DB="$RUNNER_TEMP/history.db"
          code=0
          agc carousel --offline --suite fixtures --ci --json \
            --html "$out/results.html" --evidence "$out/run.tar.gz" > "$out/results.json" || code=$?
          if (( code <= 1 )); then
            agc verify "$out/run.tar.gz"
            jq -er '.summary.reliability | "Passed \(.passed)/\(.planned) executions"' \
              "$out/results.json" >> "$GITHUB_STEP_SUMMARY"
          fi
          exit "$code"
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9
        if: always() && steps.check.outputs.reports != ''
        with:
          name: skill-results
          path: ${{ steps.check.outputs.reports }}
          retention-days: 7
```

A failed evaluation fails this job. Use a [reviewed live run](quick-start.md#run-live) to evaluate a model or prompt change.
