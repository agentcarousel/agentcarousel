# AgentCarousel

AgentCarousel (AGC) repeats a task to check whether your AI agent follows instructions every time.

The greeting test asks the agent to call `run_ping` once and quote its full output, including the time. A skipped call or an old timestamp fails the test.

## Installation

Build 0.19.0 from the repository root with Rust 1.95 or later.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
```

## Quick start

Start Ollama locally with a model that supports tools. [No model? Try an offline replay](docs/getting-started.md).

Run one command at a time. At setup, choose `simulated` for sample output or `all` to include real calls in Docker.

```sh
cp -R examples/runtime/hello-world ./hello-world
cd hello-world
agc init
agc discover
agc review
agc carousel
```

Exit 6 after `discover` means review is pending. Check the tests and model requests before approval. Running code requires separate permission.

AGC shows five attempts per test in each mode. Rerun in CI with `agc carousel . --ci`.

[Find and fix a failure](docs/runtime-quickstart.md) · [Google ADK, HTTP and CI](docs/runtime-reference.md)
