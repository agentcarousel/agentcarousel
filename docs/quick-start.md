# Test a skill with Ollama

Run six tests against the [parcel review skill](../examples/skills/parcel-review). At 47 hours overdue, the expected reply is `WAIT 1`. At 48 hours, it’s `TRACE`. AGC sends the instructions and test messages to your model and checks the replies locally.

## Open the example

In a fresh Bash or Zsh session, [build AGC and set your PATH](../README.md#quick-start). Stay in the repository root. Copy the example so its history and results stay separate from your projects.

```sh
work=$(mktemp -d)
cp -R examples/skills/parcel-review "$work/"
cd "$work/parcel-review"
export AGENTCAROUSEL_WORKLOAD=synthetic
export AGENTCAROUSEL_HISTORY_DB="$work/history.db"
```

The [instructions](../examples/skills/parcel-review/prompt.md) and [tests](../examples/skills/parcel-review/.agc/fixtures/cases.yaml) are ready to run.

## Choose a chat model

Set your Ollama server’s base URL and list its installed models.

```sh
endpoint=http://127.0.0.1:11434
curl -fsS "$endpoint/api/tags"
```

Replace the example name with an exact `name` from the response. Keep the `ollama/` prefix. Check the destination and six planned executions.

```sh
model=ollama/llama3.2:3b
agc run --model "$model" --endpoint "$endpoint" --repeat 1 --dry-run
agc run --model "$model" --endpoint "$endpoint" --repeat 1 --verbose
```

`--verbose` shows prompts and replies on stderr. Use a private terminal. For CI or a non-loopback URL, [approve the plan](run-planning.md) first. See [Ollama settings](cli.md#ollama-fixture-urls) and the optional [live viewer](terminal-output.md#watch-a-synthetic-fixture-run).

## Inspect a result

Copy the run ID from the summary. For example, **5/6 [83.3%]** means one execution didn’t pass. Inspect the failing test ID to see why.

```sh
run_id=PASTE_RUN_ID
agc show --run "$run_id" parcel-review/recent-delay --verbose
agc verify ".agc/evidence/$run_id/run.tar.gz"
```

The archive includes a Markdown report. Extra replies can be unavailable unless you enabled `--capture-responses`. Verification checks integrity, so a failed run can verify.

Try `--repeat 5` for 30 executions. Check how many tests passed every time. Keep any results you need from `$work`, then close this shell. Next, [compare a fix](results.md#compare-a-repair) or [set up your project](first-visit.md).
