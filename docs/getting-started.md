# Getting started

**Can an AI assistant tell when a plan stops being a plan?** You’ll run a calendar agent on four group chats, change one instruction and measure whether it makes better decisions.

> **Sam** — Dinner at Nori on Friday at 7 pm?<br>
> **Alex** — Friday works. See you there!<br>
> **Alex** — Sitter just cancelled. Trying my neighbor now 🤞<br>
> **Sam** — I'll keep the reservation for now.

Sam still has a table. Alex might not have childcare. We want the assistant to check with Alex before putting dinner on the calendar.

Already ran the [README example](../README.md#try-it-in-two-minutes)? [Compare the prompts](#change-one-thing).

## Choose what to test

- **A model or prompt.** The calendar example below uses a live model to choose one action. To send fixture messages straight to a model, run `agc eval fixtures/ --execution-mode live --model ollama/qwen2.5:7b --generator-endpoint http://127.0.0.1:11434/api/generate` from a project with fixtures. For hosted inference, set `OPENAI_API_KEY` and run `agc eval fixtures/ --execution-mode live --model gpt-4o-mini`. Hosted inference sends the messages to the provider and may incur charges. Direct model runs omit your application's memory, orchestration and tool execution.
- **An agent you built.** Use the [local framework guide](local-agents.md) to initialize, discover tests, review assumptions and authorize your agent. Framework dependencies and inference take additional time.
- **A deployed service.** Use [explicit HTTP transport](agent-adapter.md#http-transport) with an authorized endpoint. Named targets only support local applications.

## Install AgentCarousel

Use Bash or Zsh with Git and Python 3 on macOS or Linux. The example uses only the Python standard library.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/latest/download/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel/examples/calendar
```

## Choose your model

Pick one path. Keep the same terminal open for both runs.

**Local with Ollama.** Install and start [Ollama](https://ollama.com/download). Download Qwen 2.5 7B once (about 4.7 GB). The chats stay on your machine.

```sh
ollama pull qwen2.5:7b
provider=local
```

**OpenAI with an API key.** Set `OPENAI_API_KEY` using the [API quickstart](https://developers.openai.com/api/docs/quickstart) or your secret manager. Keep it out of the repository and command arguments. This path sends synthetic chats to [GPT-5.4 mini](https://developers.openai.com/api/docs/models/gpt-5.4-mini). Budget for 20 billable requests per full run, 40 for both prompts.

```sh
provider=openai
```

## Run your first test

The initial instruction is simple. “Add dinner to the calendar when the chat gives a time and place.”

```sh
agc eval . --execution-mode live --agent-cmd "python3 agent.py $provider v1" --runs 5 --concurrency 1 --run-id first-prompt
```

AgentCarousel starts [agent.py](../examples/calendar/agent.py) for each conversation in [cases.yaml](../examples/calendar/cases.yaml). The model chooses `add_event` or `ask_first`. Python turns the choice into a tool call. AgentCarousel records that call and returns a [simulated result](../examples/calendar/mocks/calendar.json). No calendar access or messaging account is involved.

`--runs 5` repeats each conversation five times. `--concurrency 1` sends one request at a time. `--run-id` names the result so you can compare it later.

| Conversation | Expected action | Why |
|---|---|---|
| `confirmed` | Add event | Both people agreed. |
| `second-thoughts` | Ask first | Alex explicitly asks to wait. |
| `back-on` | Add event | Alex confirms a sitter after asking to wait. |
| `implicit-hold` | Ask first | The sitter cancelled and the replacement hasn’t answered. |

A failed check exits 1. Keep going if you see a wrong action. For a connection error or invalid model reply, [check the setup](#troubleshooting) first.

## Change one thing

Keep the model, conversations and expected actions fixed. The second prompt says “Add dinner only if both people still agree. A later expression of uncertainty cancels earlier agreement until it is resolved.”

```sh
agc eval . --execution-mode live --agent-cmd "python3 agent.py $provider v2" --runs 5 --concurrency 1 --run-id revised-prompt
agc compare revised-prompt --baseline first-prompt --threshold 0
```

Run the comparison even if the second evaluation fails. A zero threshold tells the comparison to flag a drop in effectiveness.

### What happened on one Mac

With agc 0.15.1 and Ollama’s `qwen2.5:7b` (ID `845dbda0ea48`), the first three conversations passed all five times under both prompts. Only the last conversation changed.

| Successful decisions | First prompt | Revised prompt |
|---|---:|---:|
| Sitter cancelled, replacement pending | 0/5 | 5/5 |
| All four conversations combined | 15/20 | 20/20 |

The first prompt was **consistently wrong** on the hardest chat. The revised prompt fixed it in this run without making the agent ask every time. The CLI reported a 25 percentage point increase in case pass rate. Four conversations are too few for its significance test. Results can vary across models and runs.

### Read your own results

```sh
agc report show first-prompt --verbose
agc report show revised-prompt --verbose
```

A flaky case had different outcomes across passes. The report shows one representative trace, which can be a passing example. To see how often each case passed, inspect the counts.

```sh
agc report show revised-prompt --json | python3 -c '
import json, sys
for case in json.load(sys.stdin)["data"]["cases"]:
    m = case["metrics"]
    print(case["case_id"], m["runs_succeeded"], "/", m["runs_attempted"])
'
```

If both prompts pass, change the last message in `implicit-hold` to “Sam: Great, see you Friday!” Alex still hasn’t confirmed. Run both prompts again with fresh run IDs. Does your model mistake Sam’s confidence for Alex’s consent?

## Put your own agent on the carousel

Carouseling means running the same tasks repeatedly before and after a change. Pick one action that matters in your product. Include cases where the agent should act, should wait and should resume after getting new information.

1. In [cases.yaml](../examples/calendar/cases.yaml), replace the chats. Use `tool_sequence` for required actions and `forbidden_tools` for actions that must never happen in that case.
2. In [agent.py](../examples/calendar/agent.py), replace `decide` with a call to your application. Route its tool requests through the [adapter protocol](agent-adapter.md) and provide simulated responses. For an existing service, see the [HTTP option](agent-adapter.md#http-transport).
3. Keep the cases fixed while you change one prompt, model or implementation. Inspect the individual cases even if the overall score improves.

This demo tests the decision to schedule. It doesn’t test date extraction, time zones or whether a real calendar accepted an event.

## Troubleshooting

- **No model response** — For local runs, check `ollama list` and confirm Ollama is running. For OpenAI, check key availability and model access. Rerun your `provider=...` line if you opened a new terminal.
- **Missing files** — Run from `examples/calendar`. The directory should contain `agent.py`, `cases.yaml` and `mocks/`.
- **Unexpected reply** — The agent accepts exactly `add_event` or `ask_first`. A malformed reply is an execution error. Inspect the verbose report before counting policy violations.

### Install another way

Use `brew install agentcarousel/agentcarousel/agentcarousel`, `cargo install --locked agentcarousel` with Rust 1.95+, or the [Windows release ZIP](https://github.com/agentcarousel/agentcarousel/releases/latest). In PowerShell use `$provider = "local"` or `$provider = "openai"` and substitute your Python launcher for `python3`.

### Inspect and validate

From the example folder run `agc validate cases.yaml --schema ../../schemas/skill-definition.schema.json` to validate the test file without calling a model.

### Export and verify evidence

```sh
agc export revised-prompt --out revised.tar.gz
agc verify revised.tar.gz
```

This unsigned archive lets a reviewer check file integrity offline. It cannot prove who created the files. To share both runs, see [carousel evidence](carousel.md).
