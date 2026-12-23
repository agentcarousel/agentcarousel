# Maintainer release guide

Rehearse the release first. Once a maintainer approves the commit, version and destinations, publish once and verify what users can download.

## Before a release

1. Include the version in [Cargo.toml](../crates/agentcarousel/Cargo.toml), update [Cargo.lock](../Cargo.lock) and add release notes under a `## X.Y.Z — date` heading in [CHANGELOG.md](../CHANGELOG.md). Review these changes together.
2. Run the [contributor checks](../CONTRIBUTING.md#five-minute-dev-loop) from a clean checkout. Verify the crate with `cargo publish --dry-run --locked -p agentcarousel`.
3. Check existing workflow runs, tags, GitHub Releases, crates.io versions and the Homebrew formula. If a release is underway or the version is already in use, [check what shipped](#failed-or-incomplete-releases) before proceeding.

## Rehearse the release

Run [`releasing`](../.github/workflows/releasing.yml) manually on the revision under review. Set `version` to the crate version and leave `dry_run=true` (the default). Check the run's commit SHA, all seven builds and the `release-assets` artifact, including the archives, `install.sh` and `SHA256SUMS`.

The workflow runs the Linux and Apple silicon binaries during the build. It cross-compiles the Intel Mac and Windows binaries without running them.

Confirm that the GitHub Release, crates.io and Homebrew jobs all show **skipped**. A rehearsal creates no tag and publishes nothing. Check publishing permissions separately.

## External package managers

The `ENABLE_EXTERNAL_PUBLISHING` repository variable controls **both** external jobs. Leave it unset for a GitHub-only release. When it is `true`, both jobs depend on a successful GitHub Release. Confirm that both destinations are approved and ready before publishing.

- **crates.io** requires trusted publishing with `CRATES_IO_TRUSTED_PUBLISHING=true` or a `CARGO_REGISTRY_TOKEN`. The job skips the upload if the version already exists.
- **Homebrew** requires a least-privilege `HOMEBREW_TAP_TOKEN` with permission to update the tap. The [update script](../packaging/update-homebrew.sh) uses checksums from the GitHub Release.

The three publication jobs use the `release` environment.

## Publish once

Record the approved SHA on `main`, the version and the destinations. Confirm that the checks passed on that SHA. Choose **one** route.

- **Tag push.** Push the matching `vX.Y.Z` tag on the approved commit. This starts publication. The GitHub Release step requires that tag to exist.
- **Manual release.** Confirm that `main` still points to the approved SHA, then run `releasing` on `main` with the approved `version` and `dry_run=false`. The GitHub Release step targets the workflow commit when creating the tag.

## Verify the published release

1. Confirm the tag resolves to the approved SHA. Compare the GitHub Release notes with the changelog and verify the archives, installer, checksums and provenance attestations.
2. If external publishing was enabled, confirm the crate version on crates.io and verify the tap's version, download URLs and checksums against the release.
3. Start the separate [`smoke` workflow](../.github/workflows/smoke.yml) **manually**. Set `version` to the published tag. Leaving it empty selects the latest release. Check the downloaded binaries, including Intel Mac and Windows, and the installer results. Record which platforms ran. The published binary matrix omits Linux ARM64 musl.
4. Test a clean install and an upgrade in separate disposable directories. Confirm that each installed `agc --version` reports the intended version.

## Failed or incomplete releases

Stop and inspect every attempt, the tag and each destination. A cancelled build can leave a pushed tag without a GitHub Release. Do not start a second publication while one is in progress.

Never move or reuse a published tag. If the released files need correction, fix the cause on `main` and prepare a new patch version. If only an external package job failed, verify the existing release assets and checksums before a maintainer retries only the failed destination.

## Historical prerequisite for 0.15.0

Release 0.15.0 required a public comment period of at least 14 full days and recorded acceptance of [RFC 0004](https://github.com/agentcarousel/assurance-spec/pull/10). Its checklist also called for matching the bundled schema and HTML template to the accepted files, running the carousel vectors through both verifiers and checking the cross-platform rehearsal.
