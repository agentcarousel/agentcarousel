# Run the same tests on every change

Review test proposals locally and commit the accepted fixtures, project manifest and simulated responses. Keep drafts, model overrides, history, evidence and local execution approvals out of Git.

## Establish a baseline

Run `agc carousel` in a trusted workspace. Each accepted test runs five times. The first run with all attempts passing becomes the baseline for this project and execution mode. Live, agent and replay results have separate baselines. A failed first evaluation still produces evidence.

If the first run fails, inspect `agc report show RUN_ID`. Check the expected decision and the exact reply separately. A correct decision can still fail a strict output check. Use `--verbose` to see each attempt, its checks and its response variant. Individual replies are available only when captured. Fix the implementation or the reviewed expectation and rerun in the same mode. For replay, use `agc carousel --replay` with the intended recordings. Editing the prompt alone cannot change a recorded reply.

An explicit `--baseline ID_OR_TAG` takes priority over a compatible run tagged `stable`, then the automatic baseline. To deliberately replace the reference, inspect a completed carousel and, from its project directory, run `agc compare tag RUN_ID --name stable`. This also works for a deliberately chosen imperfect reference. Tagging it does not change the evaluation result. Use `agc report list` to find IDs.

Run `agc carousel --require-baseline --json` on subsequent builds. Changes to tests, mock matching rules or simulated tool results invalidate the overall comparison. In replay mode, you can change the recorded agent replies while keeping those checks fixed. A replay baseline from an older build may need to be established again. Review the new suite and establish a fresh reference before gating on it. Changes to a prompt or application are expected. Review comparison warnings about model or other settings.

## Use a trusted CI baseline

The [replay workflow](../.github/workflows/carousel.yml) tests the public fixture set without credentials. It bootstraps a reference from the trusted base revision within each job, then evaluates the proposed version against that reference. A replay exercises fixtures, scoring and evidence packaging. It cannot measure live behavior.

For live tests on a trusted runner, use the following procedure.

1. Pin a reviewed AGC binary. Set `AGENTCAROUSEL_HISTORY_DB` to an absolute path in a dedicated job directory. Leave the project history setting unset. Configure the model with `AGC_MODEL` and `AGC_ENDPOINT`. Use a trusted self-hosted runner when Ollama is reachable only over your LAN.
2. Bootstrap with `agc carousel --json` from a protected revision. Store the entire `.agc/evidence/` directory as a restricted artifact, keyed by project and execution mode. AGC reads the verified baseline archive directly. Keep SQLite history separately if you need previous reports or other named tags.
3. Restore those files from the approved job into a clean checkout. Run `agc carousel --json --require-baseline`. Keep the exit status and retain the generated evidence even on test failure. Inspect `cases`, `regression`, `suite_changes` and `verification`. Errors before completion return a nonzero status and an error message.
4. Publish a replacement reference only from a reviewed, protected build. Keep runner credentials and baseline write permissions away from untrusted pull requests. Never run unreviewed application code on a private runner.

For agents, install the reviewed runtime and dependencies. Inspect `agc trust --target local --show` independently and supply the approved integration digest in protected `AGC_TRUSTED_TARGET_SHA256`. Never derive approval automatically from the checkout under test. Applications can execute arbitrary code. Review process evaluators as well.
