#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Print the notes of the GitHub Release for TAG, for the release job of
# .github/workflows/reusable-build.yml: the tag message's body, then a `---`
# rule, then the fixed text in NOTES (the workflow's release-notes input). The
# update preview (`ways manage update`) cuts the install text at that rule. A
# tag whose body is empty gives NOTES alone.
#
# scripts/release.sh tag writes the body from `ways manage release-notes`. The
# checkout leaves the tag a lightweight ref to its commit, which carries no
# message, so the script fetches the tag object from origin first. The
# %(contents:body) format leaves out the tag's signature.
#
# The notes never block a release: when the fetch or the read fails, the
# script prints a warning to the log and NOTES alone, and exits 0.
#
# Usage:
#   NOTES=<fixed text> scripts/ci-release-notes.sh TAG

set -uo pipefail

tag="${1:?usage: ci-release-notes.sh TAG}"
body=""
if ! git fetch --quiet --no-tags origin "+refs/tags/${tag}:refs/tags/${tag}"; then
  echo "::warning::could not fetch tag ${tag}; the release carries the fixed notes alone" >&2
elif ! body="$(git for-each-ref "refs/tags/${tag}" --format='%(contents:body)')"; then
  echo "::warning::could not read the message of tag ${tag}; the release carries the fixed notes alone" >&2
  body=""
fi
if [[ -n "${body//[[:space:]]/}" ]]; then
  printf '%s\n\n---\n\n%s\n' "$body" "${NOTES:-}"
else
  printf '%s\n' "${NOTES:-}"
fi
