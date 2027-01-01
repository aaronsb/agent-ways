#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Exercise the branch's installer with both CLIs in the existing tier 1
# image. No network, login, host configuration or writable host mounts.
#
# References:
# - ADR-186, the Debian fixture and the branch binaries.
# - ADR-520 cards C and D, activation and clean-home verification.

set -euo pipefail
cd "$(dirname "$0")/../../.."
terminal=()
case "$*" in
    "") ;;
    --idle) ;;
    --review)
        if [[ ! -t 0 || ! -t 1 ]]; then
            echo 'Run --review in a terminal to review the plugin hooks in Codex.' >&2
            exit 2
        fi
        terminal=(-it)
        ;;
    *) echo "Usage: $0 [--review|--idle]" >&2; exit 2 ;;
esac
bins=${WAYS_BINARIES:-tools/target/release}
codex=${CODEX_BIN:-$(command -v codex || true)}
if [[ ! -x "$codex" || ! -f "$codex" ]]; then
    echo 'Set CODEX_BIN to the standalone Linux codex executable.' >&2
    exit 2
fi
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/binaries"
while read -r name; do
    [[ -x "$bins/$name" ]] || { echo "missing $bins/$name" >&2; exit 2; }
    cp -L "$bins/$name" "$stage/binaries/$name"
done < <(awk '/^[a-z]/ {print $1}' tools/suite-bins)
git archive HEAD > "$stage/source.tar"
cp tests/fixtures/docker/run-activation.sh "$stage/"
# The image runs as tester, whose uid can differ from the builder's.
chmod -R a+rX "$stage"
image=${ACTIVATION_IMAGE:-agent-ways-fixture:tier1-native-2.1.306}
if [[ ${1:-} == --idle ]]; then
    package=$(dirname "$(dirname "$(realpath "$codex")")")
    [[ -f "$package/codex-package.json" && -x "$package/bin/codex" ]] || {
        echo "The TUI needs the standalone Codex package with its helper binaries." >&2
        exit 2
    }
    docker run --rm --init --pull=never --network none --cap-drop=ALL --security-opt no-new-privileges \
        --mount "type=bind,src=$stage,dst=/fixture,readonly" \
        --mount "type=bind,src=$package,dst=/package,readonly" \
        "$image" bash -ec 'tar xf /fixture/source.tar tests/fixtures/docker
          export WAYS_BINARIES=/fixture/binaries PATH=/package/bin:/fixture/binaries:$PATH
          timeout 240 python3 -Bu tests/fixtures/docker/codex_idle.py'
    exit
fi
docker run "${terminal[@]}" --rm --pull=never --network none --cap-drop=ALL --security-opt no-new-privileges \
    --mount "type=bind,src=$stage,dst=/fixture,readonly" \
    --mount "type=bind,src=$(realpath "$codex"),dst=/usr/local/bin/codex,readonly" \
    "$image" bash /fixture/run-activation.sh "$@"
