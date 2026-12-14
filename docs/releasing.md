# Maintainer release guide

This guide describes the public release path for AgentCarousel maintainers.

## Before a release

For 0.15.0, wait for at least 14 full days of public comment and a recorded acceptance of [RFC 0004](https://github.com/agentcarousel/assurance-spec/pull/10). Compare the bundled carousel schema and HTML template with the accepted files, rerun the carousel vectors through both verifiers and confirm the cross-platform release dry run passes before tagging.

1. Confirm the release changes are reviewed on `main` and documented in `CHANGELOG.md`.
2. Update the crate version in `crates/agentcarousel/Cargo.toml` and ensure the lockfile is current.
3. Run the checks in [Contributing](../CONTRIBUTING.md#five-minute-dev-loop), then verify the crate package with `cargo publish --dry-run --locked -p agentcarousel`.
4. Create and push a version tag such as `v0.15.0` from the reviewed commit on `main`.

The `releasing` workflow builds and smoke-tests supported targets, creates checksums, and publishes a GitHub Release with provenance attestations. Review the workflow run and release page after it completes.

## External package managers

Publishing to crates.io and updating the Homebrew tap are disabled unless the repository variable `ENABLE_EXTERNAL_PUBLISHING` is set to `true`. Keep it unset while the credentials and trusted-publishing configuration are unavailable. Before enabling it, configure crates.io trusted publishing or `CARGO_REGISTRY_TOKEN`, and a least-privilege `HOMEBREW_TAP_TOKEN` in the `release` environment. Confirm the destinations and permissions with a dry run first.

## Failed or incomplete releases

Do not move or reuse a published version tag. Inspect the failed job, fix the cause on `main`, and publish a new patch version and tag. If the GitHub Release exists but an external package step failed, verify the published assets and checksums before retrying only the failed destination.
