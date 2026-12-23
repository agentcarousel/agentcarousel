# Contributing to AgentCarousel

AgentCarousel tests AI agents with repeatable tasks. You can help by improving the tasks and guides, or by changing the program itself. This page shows how to get started with either kind of contribution.

---

## Security

Keep undisclosed vulnerabilities out of public issues, pull requests and discussions. See [SECURITY.md](SECURITY.md#reporting-a-vulnerability) for private reporting instructions.

---

## Start contributing

Browse [open issues](https://github.com/agentcarousel/agentcarousel/issues) or [file a bug report or feature request](https://github.com/agentcarousel/agentcarousel/issues/new/choose) to discuss a larger change. For a small, focused fix, you can submit a pull request directly. Please keep proposals and examples free of credentials, customer data, and private business information.

---

## Fixture and doc contributions

Fixtures and documentation are the primary way the community shapes what AgentCarousel tests.

### Fixture policy

Fixtures merged to `main` must:

- Pass `agc validate` and `agc test --offline true` without errors.
- Not embed secrets, private keys, or customer data.
- Pair at least one `happy-path` case with one `failure-mode` or `error-handling` case.

### Fixture proposal checklist

Open an issue with the title `Fixture proposal: <skill-or-agent-id>` and fill in:

| Section | Your answers |
|---|---|
| **Skill / agent id** | Stable kebab-case id matching the project directory. |
| **Goal** | One sentence: what user intent does this fixture prove? |
| **Cases** | Table or list: case id, one-line description, tags (`smoke`, `happy-path`, `error-handling`). |
| **Tool calls** | Names and trigger conditions, or "none". |

After issue acceptance, copy [templates/fixture-skeleton.yaml](templates/fixture-skeleton.yaml) to `.agc/fixtures/cases.yaml` inside your [project](docs/projects.md). Validate the suite and run it from the project directory before opening a PR.

See [docs/getting-started.md](docs/getting-started.md) for the full process and [docs/fixture-format.md](docs/fixture-format.md) for field reference.

---

## Source code contributions

For bug fixes and feature work:

1. **Open an issue** describing the problem or proposal.
2. **Discuss** — wait for a maintainer to confirm the approach before investing significant time.
3. **Fork and branch** — branch off `main`; name branches `fix/`, `feat/`, or `chore/` as appropriate.
4. **Build and test locally** — see [Five-minute dev loop](#five-minute-dev-loop) below.
5. **Open a PR** — link the public issue when there is one, describe what changed and why, and include test coverage for new behavior.
6. **Review** — address feedback; keep commits focused.

Maintainers review focused, well-described pull requests. A linked issue helps with larger changes but is not required for small fixes.

---

## Five-minute dev loop

Use rustup so Cargo runs with the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). CI also checks the [minimum supported Rust version](crates/agentcarousel/Cargo.toml), currently 1.95.

If you need a fresh checkout, run `git clone https://github.com/agentcarousel/agentcarousel` and then `cd agentcarousel`. From the repository root, build the CLI, check the code map and validate each project. The smoke test replays saved replies offline and needs no API key.

```bash
cargo build --locked -p agentcarousel --bin agc
./target/debug/agc robots map
for project in skills/* agents/*; do
  ./target/debug/agc validate "$project"
done
./target/debug/agc test skills/ambient-scribe --filter-tags smoke --offline true
```

Each project should validate. The cases tagged `smoke` should pass and the remaining cases should appear as skipped.

When changing documentation, run each changed example from its stated directory and compare the actual exit code with the expected one. In the [library walkthrough](examples/outcomes/), one agent deliberately reports a reservation after a timeout. Both the evaluation and the outcome check should exit 1 for that error.

Before you push, run these checks from the repository root.

```bash
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo build --locked -p agentcarousel --all-features
```

The [CI workflow](.github/workflows/agentcarousel.yml) also checks for unused dependencies with `cargo machete`, checks shell scripts with ShellCheck and audits workflows with zizmor. A [separate security audit](.github/workflows/audit.yml) checks dependency advisories. Maintainers can follow the [release guide](docs/releasing.md).

To install your build locally, run `cargo install --path crates/agentcarousel --locked`. Cargo puts `agc` in `~/.cargo/bin` by default.

---

## Where things live

When you add, change or remove an assurance capability, update the [assurance code map](docs/assurance-code-map.md#maintaining-this-map) in the same pull request. Keep its links current when moving code, records or tests. Update the [walkthrough](docs/assurance.md) if the change affects what users can conclude.

Keep new machine-readable and agent-specific commands and flags under [`agc robots`](docs/robots.md). Run `./target/debug/agc robots map` from the repository root to check the line ranges with your build.

Everything is in one crate, `crates/agentcarousel/src/`.

| Directory | What is there |
|---|---|
| `cli/` | The `Command` enum in [`cli/mod.rs`](crates/agentcarousel/src/cli/mod.rs) lists top-level commands. [`cli/robots.rs`](crates/agentcarousel/src/cli/robots.rs) defines the `agc robots` subcommands in `Action`. |
| `fixtures/` | Loading and schema-checking `cases.yaml`, and the mock engine that answers tool calls. |
| `runner/` | Running cases: `executor.rs` and `orchestration.rs` (the eval loop), `generator.rs` (model calls), `agent_adapter.rs` (agent transports), `batch.rs`. |
| `evaluators/` | Scoring: `rules.rs`, `golden.rs`, `process.rs`, `judge.rs` (the LLM judge). |
| `reporters/` | Terminal output and the SQLite run history (`history.rs`). `dashboard/` sits behind the `dashboard` feature. |
| `cli/assurance.rs`, `cli/export.rs`, `cli/verify.rs` | The evidence bundle: what `agc export` writes and `agc verify` checks. |
| `core/` | Shared types (`Run`, `Case`, ...). |

Tests are in `crates/agentcarousel/tests/` (CLI behavior) and next to the code they cover.

### Check command help

[`cli/help.rs`](crates/agentcarousel/src/cli/help.rs) groups top-level commands under **Getting started**, **Results and evidence** and **Advanced commands**. New top-level commands default to the last group. For each new help page, add three examples in [`cli/help/examples.rs`](crates/agentcarousel/src/cli/help/examples.rs).

```bash
cargo test --locked --lib every_help_page_fits_and_its_examples_parse
```

Expect one test to pass. It checks that help lines stay under 80 columns, that visible subcommands appear and that the examples parse. Run the examples separately to check their behavior.

---

## Good first issues

Look for the [`good first issue`](https://github.com/agentcarousel/agentcarousel/labels/good%20first%20issue) label. Small fixture additions to `skills/prompt-injection-detector/` and doc fixes are always welcome.

---

## Installing a build

For pre-built binaries, see [GitHub releases](https://github.com/agentcarousel/agentcarousel/releases).

## Community standards

Participation is covered by the [Code of Conduct](CODE_OF_CONDUCT.md). Please use GitHub issues and pull requests for public project work. Do not include private business documents, customer data, or credentials in contributions.
