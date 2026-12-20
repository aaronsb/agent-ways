#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Compare a released native 1.x installation with the committed candidate.
# Use the same isolated Claude image as test-activation.sh. No Codex needed.
set -euo pipefail
cd "$(dirname "$0")/../../.."
old=${WAYS_1_BINARIES:?Set WAYS_1_BINARIES to the 1.65.0 suite bin directory}
new=${WAYS_BINARIES:-tools/target/release}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/old" "$stage/new"
git archive ways-v1.65.0 > "$stage/old.tar"
git archive HEAD > "$stage/new.tar"
for name in $(git show ways-v1.65.0:tools/suite-bins | awk '/^[a-z]/ {print $1}'); do
    cp -L "$old/$name" "$stage/old/"
done
for name in $(awk '/^[a-z]/ {print $1}' tools/suite-bins); do
    cp -L "$new/$name" "$stage/new/"
done
cp -L "${WAY_EMBED_BIN:-$new/way-embed}" "$stage/new/way-embed"
cp tests/fixtures/docker/seed/claude/settings.json "$stage/seed.json"
cp tests/fixtures/docker/run-upgrade.sh "$stage/"
chmod -R a+rX "$stage"
for scenario in --failed-refresh --upgrade; do
    docker run --rm --pull=never --network none --cap-drop=ALL --security-opt no-new-privileges \
        --mount "type=bind,src=$stage,dst=/fixture,readonly" \
        "${ACTIVATION_IMAGE:-agent-ways-fixture:tier1-native-2.1.306}" bash /fixture/run-upgrade.sh "$scenario"
done
