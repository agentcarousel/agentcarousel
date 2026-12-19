# Test an agent you built

Run your agent on the same examples several times. AgentCarousel records each action it receives, answers intercepted calls with simulated results and compares the actions with your requirements.

[Install the CLI](getting-started.md#install-agentcarousel). For the Python starters on macOS or Linux, check that `python --version` reports Python 3.12. Each SDK runs with a deterministic calendar example. Editing the decision in `choose` changes how it behaves. The separate [live calendar demo](getting-started.md#try-the-calendar-example) exercises a real model.

## Find an existing agent or skill

Run `agc scan` in your project or `agc scan path/to/project --json` from elsewhere.
The list shows Python agent entries and standalone skills with their source locations. Add `--verbose` to see prompts, fixture suites, manifests, possible HTTP services and skipped test modules. This also applies to JSON output. Discovery ignores declarations inside Python strings and comments. To select a test agent deliberately, specify both `--framework` and `--entry`. Scanning reads local files without importing code or contacting services. A service still needs an explicit loopback URL and the HTTP protocol described below.

For example, if `support/bot.py` imports `Agent` from `agents` and defines `helper = Agent(...)`, the entry is `support.bot:helper`. Preview with `agc init --dir path/to/project --dry-run --verbose`. Remove `--dry-run` to create the integration there. Run subsequent commands from the project directory.

Static detection can miss dynamically constructed agents. Scans skip hidden directories, common build and dependency directories, and symlinks. If a scan reaches a limit or skips unreadable source, narrow the directory or specify the framework and entry. If you already have a fixture suite, you can run `agc test cases.yaml` from its directory without initializing an agent.

### Test a standalone skill

Run `agc init` in a folder containing `SKILL.md` to create a project. For legacy checks on an existing suite, use `agc init --skill parcel-review` to select the skill by name. Press Enter to leave a menu without running anything.

AgentCarousel looks for `cases.yaml` or `cases.yml` beside the instructions, in `fixtures/`, or in `fixtures/<skill-name>/`. Choose validation to check the cases. When `mocks/responses.json` is present, you can also replay the recorded answers for five rotations. Replay checks scoring with fixed answers. It does not execute the skill instructions or call a model.

Use `--dry-run` to preview commands. Selecting a skill by name leaves the directory unchanged during discovery. To create a [portable project](projects.md#add-a-skill), pass an instruction file such as `agc init`. In JSON listings, `skills` and `candidates` are separate lists and paths are relative to the scan directory.

## Try a starter

Choose one section and start in a new, empty directory. Each starter includes four reviewed calendar cases and two simulated tools. Check the generated source before authorizing it.

### Google ADK

```sh
agc init --framework google-adk --starter --yes
python -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

For an existing application use `agc init --framework google-adk --entry agent:root_agent`. The adapter supports google-adk 2.17.0 and a single LlmAgent with Python functions or FunctionTool objects. A callback supplies simulated results. Each attempt uses a fresh in-memory runner and one turn containing a role-labelled transcript. Subagents and existing before-tool callbacks are unsupported.

### OpenAI Agents SDK

```sh
agc init --framework openai-agents --starter --yes
python -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

For an existing application use `agc init --framework openai-agents --entry agent:agent`. The adapter uses openai-agents 0.27.0. It replaces FunctionTool invocation handlers in a fresh process for each attempt. It declines handoffs, MCP servers and other tool types. SDK tracing is disabled for the run.

### LangGraph

```sh
agc init --framework langgraph --starter --yes
python -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

For an existing application use `agc init --framework langgraph --entry agent:graph`. Use langgraph 1.3.4 and langgraph-prebuilt 1.1.3. The compiled graph must accept messages, use a direct ToolNode and finish with an AI message. The adapter replaces tools on that node and uses a fresh thread ID. Persistent checkpoints are unsupported. Calls inside arbitrary nodes are outside observation.

### Local HTTP

```sh
agc init --framework http --starter --yes
python agent.py
```

Leave the server running. In another terminal in the same directory run `agc trust --target local` and `agc eval --target local --runs 5 --run-id original`. Stop the server with Ctrl-C. If the port is occupied, stop here and select a free port in both `agent.py` and `.agc/project.toml` before authorizing.

For an existing [protocol service](agent-adapter.md#http-transport), run `agc init --framework http --entry http://127.0.0.1:41793/agent`. Only literal loopback addresses are supported. Redirects and proxies are disabled. The service must isolate each invocation ID and send tool requests to AgentCarousel before acting. Only the service can ensure it actually uses the returned results. For discovery supply a short `--source description.md` with one `Tool: name` line per tool.

## Connect an existing application

Run `agc init --dry-run` in the application root. Detection looks for Python declarations and imports without executing the application. For multiple candidates select `--agent NAME` or specify the framework and `--entry package.module:variable`. The module must be importable from the project root. Install your application's dependencies and the tested SDK version in `.venv`. Use a separate checkout if your application needs a different SDK version.

```sh
agc init --framework google-adk
agc discover --model ollama/qwen2.5:7b --limit 4 --preview
agc discover --model ollama/qwen2.5:7b --limit 4
agc review
agc validate .agc/fixtures
agc trust --target local --show
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

Initialization leaves application files intact. Discovery uses a separate model and reads selected static excerpts. It can miss dynamic tools or instructions. Narrow the input using `--source` and `--exclude`. Prefer a synthetic description for sensitive projects. Inspect the preview yourself because secret detection is heuristic. For hosted generation choose `--model openai/gpt-4o-mini`, set `OPENAI_API_KEY` and review the exact outgoing request. This sends data to OpenAI and may incur charges. Automation must approve the reader and designer requests separately. Follow the [two previews](reference.md#agc-discover) and pass each reviewed digest with `--approve-sha256`.

In review, check messages, tool names, expected outcomes and proposed mock responses. Edit with an executable selected by `EDITOR`, reject, skip or quit and resume later. Resolve ambiguous requirements before acceptance. Use `agc review --list` and repeat `--accept ID` or `--reject ID` for automation. Accepted files go into `.agc/fixtures` and `.agc/mocks`. Inspect these directories before running a suite from another person. Drafts stay inactive. A missing mock returns a tool error. Add [mock responses](fixture-format.md#mock-files) for supported actions.

## Decide what may run

**Approval permits arbitrary application code to run as you.** Only intercepted tool requests are simulated. Imports, other functions, network access and external state can have real effects. Use a controlled environment and test accounts. The application chooses its own model and may make billable calls. The Python launcher clears inherited variables. For a trusted application, list required credential names such as `credentials = ["OPENAI_API_KEY"]` under `[targets.local]` before approval. Supported references also include `GOOGLE_API_KEY` and `ANTHROPIC_API_KEY`. Keep values outside the project.

Run `agc doctor` to diagnose the integration. Review the interpreter, adapter, entry, dependencies, mocks and credential names when approval changes. Interactive approvals live under `~/.agc-trust` and bind to this workspace. Revoke with `agc trust --target local --revoke`. Application edits are allowed within that boundary. Use a separate trusted checkout to review the digest for a matching CI environment. Store it in a protected variable outside the evaluated branch. Never grant credentials or approval to untrusted application code.

```sh
test -n "$AGC_TRUSTED_TARGET_SHA256" || exit 1
agc eval --target local --runs 5
```

## Check what changed

Keep the fixtures fixed. Change your application and repeat the run.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
agc report show candidate --verbose
agc export candidate --out candidate.tar.gz
agc verify candidate.tar.gz
```

A case can fail even when most attempts pass. Check errors and timeouts separately. For each new case, `metrics.rotations_v1.attempts` records the status, observed calls and simulated result count. Older runs may have only a representative trace. Comparison warnings identify changed inputs or settings. Five passes help expose variation but cannot establish a general reliability guarantee. Unsigned evidence supports integrity checks only.
