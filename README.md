# AgentCarousel

AgentCarousel gives developers a CLI for testing AI agent behavior in CI with repeatable fixtures, optional LLM-as-a-judge scoring, and evidence bundles anyone can verify offline.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Quickstart](#quickstart) · [Why AgentCarousel](#why-agentcarousel) · [Documentation](#documentation)

## Quickstart

Run one fixture against a scripted reply in under two minutes. The commands use a POSIX shell on macOS or Linux (x64 or ARM64), with `curl`, `tar`, and either `sha256sum` or `shasum`. Internet access is needed for installation. The eval works without internet access after installation and requires no API keys or Rust toolchain. [Windows x64, Homebrew, and Cargo installation](docs/getting-started.md#other-installation-options)

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

The installer verifies the release archive against its published SHA-256 checksum. The next block creates a temporary workspace with a fixture, a matching mock, and its own SQLite history database. Keep this shell open for the follow-on recipes.

```sh
demo_dir=$(mktemp -d) && cd "$demo_dir" && mkdir -p fixtures/hello mocks

cat > agentcarousel.toml <<'TOML'
[report]
history_db = "history.db"
TOML

cat > fixtures/hello/cases.yaml <<'YAML'
schema_version: 1
skill_or_agent: hello
cases:
  - id: hello/greets
    tags: [smoke]
    input:
      messages:
        - role: user
          content: Say hello.
    expected:
      output:
        - kind: equals
          value: "Hello, world!"
YAML

cat > mocks/hello.json <<'JSON'
[
  {
    "tool": "agent_response",
    "args_match": {"case_id": "hello/greets"},
    "response": "Hello, world!"
  }
]
JSON

agc eval fixtures/hello/cases.yaml --execution-mode mock --run-id hello-world
```

Mock generation uses the saved reply. The CLI may attempt a best-effort public pricing lookup. Look for `PASS` on `greets` and one passed case in the summary. In JSON output, look for `data.cases[0].status` set to `passed`. [Inspect, compare, or export this run](docs/getting-started.md)

## Why AgentCarousel

Use scripted replies for fast, repeatable checks of your fixtures and assertions on pull requests. Use the same cases with a live model or your own agent to measure actual behavior. Save runs in local SQLite history, compare them with a baseline in CI, and export SHA-256 manifests that recipients can verify offline. Add minisign when recipients need to authenticate who signed an archive.

## Documentation

| Goal | Guide |
|---|---|
| Validate, compare, and export your first run | [Getting started](docs/getting-started.md) |
| Understand execution modes, scoring, history, and evidence | [Concepts](docs/concepts.md) |
| Write cases and describe what a suite covers | [Fixture format](docs/fixture-format.md) · [Scope profiles](docs/scope-profile.md) |
| Evaluate your own agent and capture its tool calls | [Agent adapter](docs/agent-adapter.md) |
| Look up commands, flags, defaults, and credentials | [CLI reference](docs/reference.md) |
| Map tagged cases to control evidence and generate OSCAL reports | [Compliance reference](docs/reference.md#agc-compliance) · [AIUC-1 crosswalk](docs/frameworks/aiuc-1.md) · [Versioned crosswalk reports](docs/frameworks/crosswalk-reports.md) |
| Interpret scores and evidence | [Methodology](METHODOLOGY.md) · [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) |

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)
