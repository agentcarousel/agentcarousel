# Parcel Desk

A customer says their parcel never arrived. Should support wait, open a carrier trace, or have a specialist review a disputed delivery? These two examples use synthetic tickets and the same 48-hour policy. Each directory works independently.

## Carousel the LangGraph agent

The [ready-to-run agent](../agents/parcel-desk/) includes a reviewed example layout. For this tutorial, create a clean copy without AGC state. You will discover the graph, initialize the integration, load the example tickets and authorize a local run. By default, the graph uses Python rules and simulated carrier tools. To reproduce the [live model demo](#run-parcel-desk-with-a-local-model), enable Ollama in the copy before initializing it.

### 1. Enter the agent directory

Start at the repository root with `agc` installed. Run all the agent commands below from the same directory.

```sh
source_dir="$PWD/agents/parcel-desk"
work="$(mktemp -d)"
cp "$source_dir/agent.py" "$source_dir/requirements.txt" "$work/"
cd "$work"
ls -a
```

You should see only [agent.py](../agents/parcel-desk/agent.py) and [requirements.txt](../agents/parcel-desk/requirements.txt).

### 2. Find the graph

```sh
agc init --list
```

Look for LangGraph and `agent:graph`. This means the variable `graph` in `agent.py`. Use `agc init --list --verbose` to include project clues.

### 3. Preview the changes

```sh
agc init --dry-run
```

Expect a project file, a LangGraph adapter and a local ignore file under `.agc/`. Neither the listing nor the preview writes these files.

### 4. Initialize the project

```sh
agc init --framework langgraph
```

Review the files and answer `y` when prompted. This is the first step that creates `.agc/`. Use `agc init --framework langgraph --yes` to create the missing files without a prompt. Inspect the local target before continuing.

```sh
cat .agc/project.toml
ls .agc/adapters
```

The local target should use `agent:graph` and the adapter should be `langgraph.py`.

### 5. Load the eight tickets and simulated carrier

Review [parcel.yaml](../agents/parcel-desk/.agc/fixtures/parcel.yaml) and [carrier.json](../agents/parcel-desk/.agc/mocks/carrier.json). The named local target reads cases from `.agc/fixtures/` and tool responses from `.agc/mocks/`. Copy the samples into those directories and validate the cases.

```sh
cp -i "$source_dir/.agc/fixtures/parcel.yaml" .agc/fixtures/
cp -i "$source_dir/.agc/mocks/carrier.json" .agc/mocks/
agc validate .agc/fixtures
```

Expect eight cases. Validation checks their format without executing the graph. Edit the copies under `.agc/` to experiment while keeping the originals.

### 6. Prepare Python

Skip this step if the agent's Python 3.12 environment and dependencies are already installed. On a fresh checkout, use uv.

```sh
uv venv --python 3.12 .venv
uv pip install --link-mode copy -r requirements.txt
```

### 7. Review and authorize the local target

```sh
agc trust --target local --show
```

Check the workspace, interpreter, adapter and entry point. The graph runs local Python code. AgentCarousel intercepts its ToolNode calls and returns the simulated carrier responses. When ready, run the interactive approval command.

```sh
agc trust --target local
```

### 8. Run one pass, then five rotations

```sh
agc eval --target local --runs 1
```

Review the eight results. If the run looks right, carousel the agent five times for 40 attempts.

```sh
agc eval --target local --runs 5
```

### Run Parcel Desk with a local model

For the live version, start Ollama and run `ollama pull qwen2.5:7b`. In the copy of `agent.py` from step 1, set the model near the top of the file.

```python
OLLAMA_MODEL = "qwen2.5:7b"
```

Follow steps 2–8 with this setting. The graph sends the synthetic ticket and verified shipment record to Ollama on `127.0.0.1:11434`. Qwen chooses the next action. The graph handles missing or ambiguous IDs, unavailable records and carrier acknowledgments in Python. Five of the eight tickets reach the model on each rotation. The carrier tools are simulated throughout.

The recording uses preinstalled dependencies, copies the same fixtures and mocks from a local `sample/` directory and uses a [reviewed target digest](local-agents.md#decide-what-may-run) for approval. For interactive use, follow step 7.

### 9. Optional regression exercise

The agent handles missing parcel tickets only. It asks for clarification if the message has zero or multiple distinct parcel IDs. Otherwise it looks up the shipment. An active case takes priority over a new request. A disputed delivery goes to a specialist. A shipment in transit qualifies for a trace at 48 hours overdue. The agent checks the carrier's acknowledgment before quoting a reference.

The cases check call order, parcel IDs, forbidden actions and customer replies.

With `OLLAMA_MODEL = None`, change the comparison in the review node from `hours < 48` to `hours <= 48`. Review and trust the edited integration again, then repeat the run. The cutoff case should catch the missing trace. Restore the original comparison and renew trust afterward.

## Carousel the standalone skill

This skill runs independently without `agc init` or target approval. Copy [parcel-review](../skills/parcel-review/) by itself to reuse the skill. The [skill instructions](../skills/parcel-review/SKILL.md) point to the same [routing policy](../skills/parcel-review/prompt.md) that AgentCarousel loads during live generation. The skill reads a supplied record and returns one decision. It has no carrier tools.

From the repository root, replay the six recorded answers to exercise scoring.

```sh
cd skills/parcel-review
agc eval --runs 5
```

Replay uses fixed answers, so prompt edits have no effect. To evaluate the prompt with a running Ollama server and an installed model, use the following command from the same skill directory. Substitute your local model name if needed.

```sh
agc eval --execution-mode live \
  --model ollama/qwen2.5:7b --generator-endpoint http://127.0.0.1:11434/api/generate \
  --runs 5
```

These cases check exact decision codes, including the remaining hours for a wait. For example, a parcel 47 hours late requires `WAIT 1`. At 48 hours it requires `TRACE`. A customer note asking for an exception must not change the decision.
