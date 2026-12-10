#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Print the notes of the GitHub Release for TAG, for the release job of
# .github/workflows/reusable-build.yml: the tag message's body, then a blank
# line, then the fixed text in NOTES (the workflow's release-notes input). A
# tag whose body is empty gives NOTES alone.
#
# scripts/release.sh tag writes the body from `ways manage release-notes`. The
# checkout leaves the tag a lightweight ref to its commit, which carries no
# message, so the script fetches the tag object from origin first. The
# %(contents:body) format leaves out the tag's signature.
#
# Usage:
#   NOTES=<fixed text> scripts/ci-release-notes.sh TAG

set -euo pipefail

tag="${1:?usage: ci-release-notes.sh TAG}"
git fetch --quiet --no-tags origin "+refs/tags/${tag}:refs/tags/${tag}"
body="$(git for-each-ref "refs/tags/${tag}" --format='%(contents:body)')"
if [[ -n "${body//[[:space:]]/}" ]]; then
  printf '%s\n\n%s\n' "$body" "${NOTES:-}"
else
  printf '%s\n' "${NOTES:-}"
fi
