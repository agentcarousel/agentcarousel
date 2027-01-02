# Changelog

## 0.20.0 — Unreleased

- [Test a scribe](README.md#test-a-local-model) with Ollama, reproduce a failure offline and [check it in CI](docs/ci.md).
- Write tests in YAML or JSON, review generated cases and preview a run before approval.
- Fresh runs repeat each test five times per mode by default. Inspect failures with `agc show` and compare full runs against a named baseline.
- Check recorded answers with `agc run --offline --example`. Local Ollama runs support `--verbose` for prompts and replies.
- `agc compare` checks per-test pass rates and flags unknown model revisions. Rust callers get `Option<u32>` for `Metrics::runs_succeeded`.
- Removed `agc test`, `agc eval` and `--replay`. Use `agc carousel` or `agc run`, adding `--offline` for saved answers. Replace `--runs N` or `-n N` with `--repeat N`.
