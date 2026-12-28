#!/usr/bin/env bash
# Run against a full checkout before any real publication.
set -euo pipefail

event="${1:?missing event}"
ref="${2:?missing ref}"
tag="${3:?missing version tag}"

case "$event:$ref" in
  "push:refs/tags/$tag"|"workflow_dispatch:refs/heads/main") ;;
  *) echo "Only a version tag push or a manual release from main can publish." >&2; exit 1 ;;
esac

if ! git merge-base --is-ancestor HEAD refs/remotes/origin/main; then
  echo "The release commit must be part of main." >&2
  exit 1
fi

if ! tagged=$(git rev-parse --verify "refs/tags/$tag^{commit}") || [[ "$tagged" != "$(git rev-parse HEAD)" ]]; then
  echo "The owner must create the version tag on the exact release commit first." >&2
  exit 1
fi
