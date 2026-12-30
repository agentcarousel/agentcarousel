# Changelog

## 0.20.0 — Unreleased

- Run tests with `agc carousel` or `agc run`. Use `--repeat N` for the total number of repetitions per test and mode. Fresh runs default to five.
- Review the [command migration guide](docs/command-migration.md) before updating automation. Try `agc run --offline --example` without a model.

## 0.19.1 — Unreleased

- `agc compare` exits 1 when a matched case's pass rate drops beyond the configured threshold, even without effectiveness scores. A drop exactly at the threshold is allowed.
- Comparisons use complete attempt records or valid counts. If no case has a comparable pass rate or score, `agc compare` exits 2.
- Saved tags point to full run IDs. Use `--baseline-tag` to select a tag when a run shares its name. A failed database update preserves the previous project baseline.
- Rust callers now receive `Option<u32>` for `Metrics::runs_succeeded` so a missing count stays distinct from zero.

## 0.19.0 — 2026-12-28

Test a skill or agent from its directory. Review generated cases, repeat them with `agc carousel`, and verify the saved results offline.
