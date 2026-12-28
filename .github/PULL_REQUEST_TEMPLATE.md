## What changed

<!-- Describe the user-visible or maintainer-visible change. -->

## Why

<!-- Link the public issue, if one exists. -->

## Verification

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --locked --all-targets --all-features -- -D warnings`
- [ ] `cargo test --locked --all-features`
- [ ] `cargo build --locked -p agentcarousel --all-features`
- [ ] `./target/debug/agc robots map`
- [ ] Ran changed examples and recorded expected failures, actual exit codes and any skipped checks
- [ ] Updated docs or examples when behavior changed
- [ ] Updated `docs/assurance-code-map.md` in this PR if an assurance capability or a referenced function, record or test changed
- [ ] Reviewed all outgoing commits for credentials, private data and held-out evaluation material
- [ ] Followed the [benchmark isolation rules](https://github.com/agentcarousel/agentcarousel/blob/main/.github/CONTRIBUTING.md#keep-independent-evaluations-blind) during development
