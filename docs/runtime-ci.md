# Run a directory project in CI

Use a trusted checkout and an approved local model for a real evaluation. Test pull requests with deterministic stand-ins. A pull request can change both the program and its tests, so keep it away from approval files, model servers, Docker sockets and credentials.

## Check incoming changes offline

This example runs the Rust runtime tests, including the local provider fixtures. The ignored Docker tests need a separate controlled machine. Start the job with the locked dependencies already cached or vendored.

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

The fetch step downloads public dependencies. Omit it with a complete local cache. No model credentials are needed.

## Evaluate an approved project

Use a separate, restricted runner with a trusted installed AGC, a loopback Ollama server and preloaded Docker images. Prepare the project, permissions and baseline on that machine under the same account and directory. Protect the workflow and its environment. The directory must contain only the reviewed sources. A different checkout needs its own approval.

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

Configure exclusive host access separately. CI concurrency only coordinates jobs sharing the same group. Keep output and evidence private. Use a dedicated runner that never accepts jobs from untrusted branches.

## Read the decision

| Exit | Meaning |
|---|---|
| 0 | All requested checks passed |
| 1 | Confirmed failure or prohibited drift |
| 2 | Invalid arguments or scenario definition |
| 3 | Missing configuration or required execution environment |
| 4 | Runtime or evidence error |
| 5 | Missing model, image or required baseline |
| 6 | Review needed, preliminary results or incomplete observations |

An observed failure takes precedence. Otherwise an error or missing resource takes precedence over a pending review. Read the separate mode results before acting. Rerun with `--runs N` for a different number of rotations. A different count requires a matching baseline.
