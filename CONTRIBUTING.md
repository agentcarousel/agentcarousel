# Contributing to AgentCarousel

AgentCarousel tests AI agents with repeatable tasks. You can help by improving the tasks and guides, or by changing the program itself. This page shows how to get started with either kind of contribution.

---

## Security

Do **not** open a public issue for undisclosed vulnerabilities. See [SECURITY.md](SECURITY.md).

---

## Start contributing

Browse open issues or open a new issue to discuss a larger change before investing significant time. For a small, focused fix, you can submit a pull request directly. Please keep proposals and examples free of credentials, customer data, and private business information.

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

Requires stable Rust (1.95+; the repo pins a toolchain in `rust-toolchain.toml`).

```bash
git clone https://github.com/agentcarousel/agentcarousel && cd agentcarousel
cargo build -p agentcarousel                         # debug binary at target/debug/agc
cargo test --all                                     # unit and integration tests, all offline
for project in skills/* agents/*; do ./target/debug/agc validate "$project"; done
./target/debug/agc test skills/ambient-scribe --filter-tags smoke --offline true   # offline smoke run, no API key
```

Before you push, run the same gates CI runs:

```bash
cargo fmt --all
cargo clippy -p agentcarousel --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release
```

CI also checks the minimum Rust version, unused dependencies (`cargo machete`), workflow safety, and dependency advisories. Maintainers can follow the [release guide](docs/releasing.md).

To install your build: `cargo install --path crates/agentcarousel --locked` puts `agc` in `~/.cargo/bin`.

---

## Where things live

When you add, change or remove an assurance capability, update the [assurance code map](docs/assurance-code-map.md#maintaining-this-map) in the same pull request. Keep its links current when moving code, records or tests. Update the [walkthrough](docs/assurance.md) if the change affects what users can conclude.

Keep new machine-readable and agent-specific commands under [`agc robots`](docs/robots.md). Run `agc robots map` to check the line ranges in the code map.

Everything is in one crate, `crates/agentcarousel/src/`.

| Directory | What is there |
|---|---|
| `cli/` | One file per command (`eval.rs`, `export.rs`, `verify.rs`, ...). `cli/mod.rs` has the command list and the help groups. |
| `fixtures/` | Loading and schema-checking `cases.yaml`, and the mock engine that answers tool calls. |
| `runner/` | Running cases: `executor.rs` and `orchestration.rs` (the eval loop), `generator.rs` (model calls), `agent_adapter.rs` (agent transports), `batch.rs`. |
| `evaluators/` | Scoring: `rules.rs`, `golden.rs`, `process.rs`, `judge.rs` (the LLM judge). |
| `reporters/` | Terminal output and the SQLite run history (`history.rs`). `dashboard/` sits behind the `dashboard` feature. |
| `cli/assurance.rs`, `cli/export.rs`, `cli/verify.rs` | The evidence bundle: what `agc export` writes and `agc verify` checks. |
| `core/` | Shared types (`Run`, `Case`, ...). |

Tests are in `crates/agentcarousel/tests/` (CLI behavior) and next to the code they cover.

To add a command: create `cli/<name>.rs`, register it in the `Command` enum in `cli/mod.rs`, and add it to `HELP_GROUPS` there. A test fails if a command has no help group.

---

## Good first issues

Look for the [`good first issue`](https://github.com/agentcarousel/agentcarousel/labels/good%20first%20issue) label. Small fixture additions to `skills/prompt-injection-detector/` and doc fixes are always welcome.

---

## Installing a build

For pre-built binaries, see [GitHub releases](https://github.com/agentcarousel/agentcarousel/releases).

## Community standards

Participation is covered by the [Code of Conduct](CODE_OF_CONDUCT.md). Please use GitHub issues and pull requests for public project work. Do not include private business documents, customer data, or credentials in contributions.
