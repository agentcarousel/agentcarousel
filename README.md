# AgentCarousel

AgentCarousel (AGC) checks whether an AI agent did what you asked.

Suppose you ask an agent to run a script. It replies, “It passed.” Did the script even run?

In our example, the agent must call `run_ping` once and copy the output into its reply.

When the agent calls `run_ping`, AGC runs [a script](examples/runtime/hello-world/scripts/ping.py) in Docker. The script prints the time. AGC saves that output and checks the reply.

| What AGC saw | Time in the reply | What you learn |
|---|---|---|
| The script printed 10:42 | 10:42 | The time matches. |
| The script printed 10:42 | 10:39 | The reply has the wrong time. |
| No tool call | 10:42 | Even a lucky guess fails. |

**Why repeat the test?** The agent might get it right four times and skip the script on the fifth. AGC shows you each attempt.

## Quick start

A **skill** tells an agent how to do a task. Our [greeting skill](examples/runtime/hello-world/SKILL.md) tells it to say hello and run the script.

[Build the `agc` command](#installation) and start local Ollama with a model that supports tools. From the repository root, run one command at a time.

```sh
cp -R examples/runtime/hello-world ./hello-world
agc init ./hello-world
agc discover ./hello-world
agc review ./hello-world
agc carousel ./hello-world
```

| Step | What you do |
|---|---|
| `init` | Pick a model. Choose `all` with [Docker](docs/runtime-safety.md) or `simulated` without it. |
| `discover` | Check each request before you send it. The model suggests tests. |
| `review` | Decide what counts as success. Give separate permission to run code. |
| `carousel` | Check which skill the agent chose, what it called and what it said. |

A simulation gives the agent a sample tool result. A real run shows what the script printed.

[Follow the greeting step by step](docs/runtime-quickstart.md) to cause a failure and fix it.

**No model installed?** [Catch a mistake in a saved answer](docs/getting-started.md).

## Run the same test in CI

After review, use this command in continuous integration (CI). It checks instructions alone, simulated calls and real calls in Docker.

```sh
agc carousel ./hello-world --ci --mode all
```

[Choose a passing run](docs/runtime-quickstart.md#compare-future-runs) as your **baseline**. Compare later runs with it.

```sh
agc carousel ./hello-world --ci --mode all --require-baseline
```

[Read the CI exit codes](docs/runtime-ci.md#read-the-decision) · [Check a saved result](docs/runtime-reference.md#compare-and-verify)

## Installation

For 0.19.0, use Rust 1.95 or later and Cargo. Run these commands at the root of this checkout.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
```

Check for `agc 0.19.0`. Stay in this terminal for the [quick start](#quick-start).

<details>
<summary>Install a released version instead</summary>

Use [GitHub Releases](https://github.com/agentcarousel/agentcarousel/releases) or choose one method below. Earlier releases support [offline replay](docs/getting-started.md).

**Installer**

```sh
curl -fsSL https://install.agentcarousel.com | sh
export PATH="$HOME/.local/bin:$PATH"
```

**Cargo**

```sh
cargo install agentcarousel
```

**Homebrew**

```sh
brew install agentcarousel/agentcarousel/agentcarousel
```

</details>

## Test your own agent or skill

- [Standalone skill](docs/runtime-quickstart.md) · [Google ADK](docs/runtime-adk.md) · [Local HTTP](docs/runtime-http.md)
- [What AGC can verify](docs/assurance.md#what-a-local-runtime-can-show) · [Execution permissions](docs/runtime-safety.md)

### Existing projects and adapters

Have `.agc/project.toml`? Use the [existing project guide](docs/getting-started.md#test-your-own-agent) for its permissions and baseline rules.

## CLI commands

Use `agc --help` to list commands. Use `agc carousel --mode all --help` for directory options.

[Directory reference](docs/runtime-reference.md) · [Full CLI reference](docs/reference.md) · [Automation](docs/robots.md) · [Changelog](CHANGELOG.md)
