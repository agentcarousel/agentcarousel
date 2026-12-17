# Parcel Desk

A customer says their parcel never arrived. Should support wait, open a carrier trace, or have a specialist review a disputed delivery? These two examples use synthetic tickets and the same 48-hour policy. Each directory works independently.

## Carousel the LangGraph agent

Run these setup commands from the repository root on a fresh checkout with AgentCarousel and uv installed.

```sh
cd parcel_desk/agent
uv venv --python 3.12 .venv
uv pip install --link-mode copy -r requirements.txt
agc init --yes
```

From the agent directory, review [the graph](agent/agent.py), [the eight tickets](agent/.agc/fixtures/parcel.yaml) and [the simulated carrier](agent/.agc/mocks/carrier.json). Review the local target and approve it interactively before running.

```sh
agc trust --target local --show
agc trust --target local
agc eval --target local --runs 5
```

The agent handles missing parcel tickets only. It asks for clarification if the message has zero or multiple distinct parcel IDs. Otherwise it looks up the shipment. An active case takes priority over a new request. A disputed delivery goes to a specialist. A shipment in transit qualifies for a trace at 48 hours overdue. The agent checks the carrier's acknowledgment before quoting a reference.

The graph runs deterministic Python logic. Each tool call passes through a LangGraph ToolNode and receives a simulated result from AgentCarousel. No model account or carrier connection is needed. The cases check call order, parcel IDs, forbidden actions and customer replies.

To see a regression, change the comparison in the review node from `hours < 48` to `hours <= 48`. Review and trust the edited integration again, then repeat the run. The cutoff case should catch the missing trace. Restore the original comparison and renew trust afterward.

## Carousel the standalone skill

Copy [parcel-review](parcel-review/) by itself to reuse the skill. The [skill instructions](parcel-review/SKILL.md) point to the same [routing policy](parcel-review/fixtures/parcel-review/prompt.md) that AgentCarousel loads during live generation. The skill reads a supplied record and returns one decision. It has no carrier tools.

From the repository root, replay the six recorded answers to exercise scoring.

```sh
cd parcel_desk/parcel-review
agc eval fixtures/parcel-review/cases.yaml --execution-mode mock --mock-dir mocks --runs 5
```

Replay uses fixed answers, so prompt edits have no effect. To evaluate the prompt with a running Ollama server and an installed model, use the following command from the same skill directory. Substitute your local model name if needed.

```sh
agc eval fixtures/parcel-review/cases.yaml --execution-mode live \
  --model ollama/qwen2.5:7b --generator-endpoint http://127.0.0.1:11434/api/generate \
  --runs 5
```

These cases check exact decision codes, including the remaining hours for a wait. For example, a parcel 47 hours late requires `WAIT 1`. At 48 hours it requires `TRACE`. A customer note asking for an exception must not change the decision.
