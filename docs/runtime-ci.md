# Run the tests in CI

Use the same directory and account you used for [review](runtime-quickstart.md). CI cannot answer approval prompts.

```sh
agc carousel . --ci --mode all
```

Add `--require-baseline` to compare each mode with an approved run. Keep the same number of attempts.

## Read the decision

| Exit | What it means |
|---|---|
| 0 | All required checks passed. |
| 1 | A check failed or behavior drifted from the baseline. |
| 2 | Check the arguments or test definition. |
| 3 | Check the project setup and execution environment. |
| 4 | AGC could not run the test or verify the evidence. |
| 5 | A model, image or required baseline is missing. |
| 6 | AGC needs a review or more evidence. Results may be provisional. |

A confirmed failure takes priority. Otherwise, an error or missing resource takes priority over a pending review.

## Check incoming changes offline

A pull request can change the tests and the code. Keep it away from credentials, approvals, model servers and Docker sockets.

This job downloads dependencies and runs offline tests. Skip the fetch if you have all the dependencies.

```yaml
name: Offline runtime tests
on: pull_request
permissions:
  contents: read
jobs:
  fixtures:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          persist-credentials: false
      - run: cargo fetch --locked
      - run: cargo test --offline --locked --lib runtime::
      - run: cargo test --offline --locked --lib providers::ollama
```

## Evaluate an approved project

Use a separate runner with a trusted CLI, a local Ollama server and the approved Docker images. Keep the checkout, reports and logs private. Never run untrusted branches here.

```yaml
name: Approved agent checks
on: workflow_dispatch
permissions: {}
concurrency: local-model
jobs:
  evaluate:
    if: github.ref == 'refs/heads/main'
    environment: reviewed-agent
    runs-on: [self-hosted, approved-agent]
    steps:
      - name: Run five rotations per mode
        working-directory: /srv/approved/hello-world
        run: agc carousel . --ci --mode all --require-baseline --json
```

The concurrency group covers only jobs in that group. Arrange exclusive access to the model host separately.
