# Contributing to AgentCarousel

Start with a small change and a test that shows what it fixes. Use the [example agents](../examples/agents) and [example skills](../examples/skills) to reproduce problems. Follow the [code of conduct](CODE_OF_CONDUCT.md) and [report vulnerabilities privately](SECURITY.md).

## Keep independent evaluations blind

All contributors and coding agents must follow these rules during local development, review and publication.

- Use synthetic or already public examples for development and regression tests. Never inspect or tune against held-out cases, answers, scoring rules or per-case results.
- Keep independent benchmarks outside the checkout. Only a separate evaluator may access them. Share aggregate results that cannot reveal individual cases.
- Review staged files and every outgoing commit, including removed files, logs and recordings. Never commit private cases or their derivatives. The automated check can recognize reserved paths only.
- If a case leaks, report it privately, retire it from independent evaluation and replace it before measuring performance on unseen tasks again.

## Check your change

When changing [domain behavior](../docs/domain.md), update the specification, [machine-readable rules and examples](../crates/agentcarousel/schemas/domain/v1/), Rust types and positive and negative controls together. Describe the compatibility impact and rollback. Run `cargo test --locked --test domain` and the affected consumer checks.

Run these commands at the repository root with Rust and Python 3 installed.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
git diff --cached
python3 scripts/check-public-files.py
```

Run `cargo deny --locked check` for dependency changes. If an assurance check or a linked test changes, update the [assurance code map](../docs/assurance-code-map.md) and run `agc robots map`.

To check the index automatically, install `scripts/check-public-files.py` as your Git pre-commit hook or call it from your existing hook.
