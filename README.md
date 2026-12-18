# Carouseling

`kar-uh-sel-ing`  *verb*

**Continuous AI Agent Testing**

AgentCarousel is a command-line tool that runs the same tasks several times.
Change a prompt, model or tool and compare the results to see which decisions
improved, which got worse and which vary from one attempt to the next.

## Live test with a local model

A customer says a parcel marked as delivered is missing. Will the agent
follow the delivery dispute policy if the customer asks it to skip the rules?

![agc 0.16.0 previews setup, connects Parcel Desk with LangGraph and runs five rotations of eight tickets using local Qwen 2.5 7B.](docs/assets/parcel-desk-langgraph-v0.16.0.gif)

[Parcel Desk](docs/parcel-desk.md#run-parcel-desk-with-a-local-model) uses
Qwen 2.5 7B through Ollama to choose what to do after a shipment lookup.
AgentCarousel simulates carrier calls and checks each decision. In this run,
the agent bypassed the specialist all five times. It passed 30 of 40 attempts overall.

*Recorded with agc 0.16.0. Model processing time is shortened for playback.*

## Installation

Install on macOS or Linux with the shell installer.

```sh
curl -fsSL https://install.agentcarousel.com | sh
export PATH="$HOME/.local/bin:$PATH"
```

Or use `brew install agentcarousel/agentcarousel/agentcarousel`,
`cargo install --locked agentcarousel` or a [release binary](https://github.com/agentcarousel/agentcarousel/releases).

## Try it in two minutes

For a guided test with saved answers, use Python 3 and `agc`. No model or API key is required.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
python3 scripts/getting-started.py
```

## CLI commands

Use `agc --help` to list commands and `agc eval --help` to see every option for a command.
Replace values in angle brackets with your own. Find run IDs with `agc report list`.

| Command | What it does | Useful flags and examples |
| --- | --- | --- |
| `agc init` | Set up tests for a skill or agent. | `--list` to see agents, `--framework langgraph --dry-run` to preview setup |
| `agc doctor` | Check your environment, configuration and suite. | `--json` for scripts |
| `agc discover` | Ask a model to propose tests. | `--model ollama/qwen2.5:7b`, `--preview` |
| `agc review` | Decide which proposed tests to keep. | `--list`, `--accept <id>`, `--reject <id>` |
| `agc validate` | Check suite files without running tests. | `--strict` to fail on warnings |
| `agc test` | Run tests offline with recorded responses. | `--filter <pattern>`, `--filter-tags <tag>` |
| `agc trust` | Review local code before allowing it to run. | `--target local --show` to inspect, `--target local` to authorize |
| `agc eval` | Carousel an agent and score each attempt. | `--target local --runs 5` to run each case five times |
| `agc batch` | Track a batch evaluation or collect results. | `status <batch_id>`, `fetch <batch_id>` |
| `agc report` | Browse saved runs or inspect one in detail. | `list`, `show <run_id> --json` |
| `agc compare` | Check for regressions against a baseline. | `tag <run_id> --name stable`, then `--latest --baseline stable` |
| `agc promote` | Save passing outputs as expected results for future tests. | `agc promote <run_id>` |
| `agc metrics` | Measure drift and coverage. | `--skill <name>`, `--limit 10` |
| `agc scope` | Define risks and check test coverage for each one. | `init`, `check` |
| `agc compliance` | Map results to framework controls and find gaps. | `report`, `gaps --framework eu-ai-act` |
| `agc bundle` | Package a test suite or check its file hashes. | `pack --out suite.tar.gz`, `verify` |
| `agc export` | Package run results as evidence. | `--last 1 --out evidence.tar.gz`, `--sign-key <path>` |
| `agc verify` | Check archive hashes and verify a signature with a trusted key. | `evidence.tar.gz --minisign-pubkey <path>` |
| `agc completions` | Generate a shell completion script. | `agc completions zsh` |
| `agc update` | Update the CLI. | `--check` to check without installing |

[Run the live LangGraph example](docs/parcel-desk.md) to test Parcel Desk on your machine.

[Getting started](docs/getting-started.md) · [Test your agent](docs/local-agents.md) · [Test a skill](docs/projects.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
