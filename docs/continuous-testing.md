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

## Require evidence before reporting success

For an agent that changes something on a user's behalf, test the same request with different simulated replies. A confirmation for the right change should lead to completion. A timeout or a receipt for another change should lead to deferral. Include a request the agent must refuse without making a call.

Keep the [outcome expectations](fixture-format.md#outcome), case count and number of attempts under independent review. An agent that edits its own tests could remove the hard cases. Run the following example from [the library project](../examples/outcomes/) with the current build on your path, Python 3 and `jq`. Use a fresh directory for each run so a failed command cannot leave an earlier pass in place.

```sh
set -eu
work=$(mktemp -d)
export AGENTCAROUSEL_HISTORY_DB="$work/history.db"
eval_status=0
agc eval fixtures --execution-mode live --agent-cmd 'python3 agent.py' \
  --mock-dir mocks --runs 3 --json > "$work/run.json" || eval_status=$?
gate_status=0
agc robots results "$work/run.json" --require-outcomes > "$work/gate.json" || gate_status=$?
cat "$work/gate.json"
test "$eval_status" -eq 0
test "$gate_status" -eq 0
jq -e '.outcome_gate.status == "met" and .outcomes.total.cases == 5 and .outcomes.total.planned == 15' "$work/gate.json"
```

As a negative control, use `python3 agent.py premature` in the same command. The job should fail even though the tool sequences still match. Keep the run and gate output for review. Compare the tested application and fixture revisions with the approved ones. The [gate](robots.md#require-supported-outcomes) checks recorded behavior, while a separate review determines whether the suite covers the risks users face.
