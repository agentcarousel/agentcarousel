# Test a skill with your own Ollama model

Can your model tell when to open a parcel investigation? At 47 hours overdue, the skill should answer `WAIT 1`. At 48 hours, it should answer `TRACE`.

Run six tests with the [parcel review skill](../examples/skills/parcel-review). AGC sends the instructions and each test message to your Ollama server, then checks the reply against the expected text locally. No second model or API key is needed.

## 1. Open the example

Start in the AgentCarousel 0.20.0 repository with Rust installed. Use the same Bash or Zsh terminal throughout. These commands build AGC and make a private working copy of the example.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version

work=$(mktemp -d)
cp -R examples/skills/parcel-review "$work/"
cd "$work/parcel-review"
export AGENTCAROUSEL_WORKLOAD=synthetic
export AGENTCAROUSEL_HISTORY_DB="$work/history.db"
```

Check that the version is `agc 0.20.0`. The example already has [instructions](../examples/skills/parcel-review/prompt.md) and [tests](../examples/skills/parcel-review/.agc/fixtures/cases.yaml). You can skip setup and test generation.

## 2. Choose your model

Use a running Ollama server with an installed chat model. Set the base URL below. If you use a local tunnel, substitute its forwarded port.

```sh
endpoint=http://127.0.0.1:11434
curl -fsS "$endpoint/api/tags"
```

Copy a model's exact `name` from the response. For example, if the name is `llama3.2:3b`, set the following variable. Keep the `ollama/` prefix for AGC.

```sh
model=ollama/llama3.2:3b
```

If the connection fails, check that Ollama is running and the port is correct. An empty model list means you need to install a chat model on that server first.

## 3. Run six tests

For a local Ollama server or a forwarded loopback port, run one pass. Add `--dry-run` to see the six tests and the resolved URL without sending a request.

```sh
agc run --model "$model" --endpoint "$endpoint" --repeat 1 --verbose
```

`agc carousel` works the same way. AGC adds `/api/chat` to the base URL. With `--verbose`, prompts and responses appear on stderr as each call runs. Use a private terminal. Omit the flag for a summary.

Ollama controls how long a model stays loaded. AGC omits `keep_alive` from chat and generate requests, including judging. Set `OLLAMA_KEEP_ALIVE=0` on the server to unload after each request. This can add model loading time to each repetition.

On Unix you can also [watch the synthetic example in a second terminal](command-migration.md#watch-a-synthetic-fixture-run). A forwarded port works the same way. The viewer receives events from AGC on the client machine.

For CI or a non-loopback URL, [review the plan](run-planning.md) and supply its approval digest.

## 4. Read the result

Look for **Executions passed** and the run ID. For example, 5/6 [83.3%] means one execution did not pass. Inspect the case to distinguish a wrong answer from a missing reply or a request error.

Copy the ID from the `Run` line into the first command below.

```sh
run_id=PASTE_RUN_ID
agc show --run "$run_id" parcel-review/recent-delay --verbose
archive=".agc/evidence/$run_id/run.tar.gz"
agc verify "$archive"
tar -xOzf "$archive" "agentcarousel-evidence-$run_id/report.md" | less
```

`agc show` explains the check. Saved individual replies can say `Unavailable` with the default capture settings. In the report, search for `/recent-delay` and compare the representative reply with `WAIT 1`. Press `q` to exit. Verification checks the saved archive's integrity. A failed evaluation can have a valid archive.

Run `echo "$work"` to find the temporary folder. It contains `history.db` and the project under `parcel-review/`. Keep a private copy before temporary files expire if you need the results later. Close this shell when finished so other projects use their usual history and workload settings.

## Next steps

- **Check consistency.** Change `--repeat 1` to `--repeat 5` in step 3 to run 30 executions. Check how many tests passed every repetition.
- **Test your own skill or agent.** In a fresh terminal, follow [project setup](first-visit.md) for a directory containing `SKILL.md` or a standalone agent. You can [write tests](authoring.md) or use `agc discover --model "$model" --endpoint "$endpoint" --preview` after setting the variables from step 2 again.
- **Compare a fix.** [Inspect two runs and check for regressions](results.md#compare-a-repair).
