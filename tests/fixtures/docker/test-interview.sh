#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# No provider or GitHub credentials in Docker's environment, build or mounts.
set -euo pipefail
cd "$(dirname "$0")/../../.."
fixture=tests/fixtures/docker
harness=${HARNESS:-}
mode=${MODE:-check}
if [[ ! $harness =~ ^[a-z][a-z0-9-]*$ || ! -f "$fixture/interview/$harness.sh" ]]; then
    echo "Set HARNESS to one of:" >&2
    for f in "$fixture"/interview/*.sh; do basename "$f" .sh >&2; done
    exit 2
fi
# shellcheck source=/dev/null
source "$fixture/interview/$harness.sh"
: "${review:?}" "${provider_file:?}" "${native_provider:?}" "${default_model:?}"
provider=${PROVIDER:-$native_provider}
case "$provider" in
    "$native_provider") model=${INTERVIEW_MODEL:-$default_model} ;;
    openrouter)
        [[ -n ${router_model:-} ]] || { echo "OpenRouter is unavailable for $harness" >&2; exit 2; }
        provider_file=OPENROUTER_API_KEY_FILE
        model=${INTERVIEW_MODEL:-$router_model}
        [[ $model =~ ^[a-zA-Z0-9@._~-]+/[a-zA-Z0-9._:~-]+$ ]] || {
            echo "Set INTERVIEW_MODEL to a full OpenRouter model ID (owner/model)" >&2
            exit 2
        }
        ;;
    *) echo "Unsupported PROVIDER for $harness. Choose $native_provider or openrouter." >&2; exit 2 ;;
esac
runtime=()
terminal=()
case "$mode" in
    check) runtime+=(--network none) ;;
    live|chat)
        key_file=${INTERVIEW_KEY_FILE:-${!provider_file:-}}
        # Reject mixed files and gateway/native mix-ups before Docker starts.
        if [[ ! -f "$key_file" || ! -r "$key_file" || ! -s "$key_file" ]] ||
            ! LC_ALL=C awk -v provider="$provider" '
                { sub(/\r$/, "") }
                /^$/ { next }
                /[[:space:]]/ || (++keys > 1) { bad = 1 }
                (/^sk-or-/) != (provider == "openrouter") { bad = 1 }
                END { exit (bad || keys != 1) }
            ' < "$key_file"; then
            echo "Set INTERVIEW_KEY_FILE or $provider_file to one readable $provider key" >&2
            exit 2
        fi
        if [[ $mode == chat || $review == yes ]]; then
            [[ -t 0 && -t 1 ]] || { echo "This mode requires a terminal" >&2; exit 2; }
            terminal=(-it)
        fi
        ;;
    *) echo "MODE must be check, live or chat" >&2; exit 2 ;;
esac
mount_client
bins=${WAYS_BINARIES:-tools/target/release}
scratch=$(mktemp -d)
stage=$scratch/fixture
container=
cleanup() {
    if [[ -n $container ]]; then docker rm -f "$container" >/dev/null 2>&1 || true; fi
    rm -rf "$scratch"
}
trap cleanup EXIT
mkdir -p "$stage/bin"
while read -r name; do
    [[ -x "$bins/$name" ]] || { echo "Build $name first" >&2; exit 2; }
    cp -L "$bins/$name" "$stage/bin/"
done < <(awk '/^[a-z]/ {print $1}' tools/suite-bins)
git archive HEAD > "$stage/source.tar"
cp "$fixture/run-interview.sh" "$stage/"
cp "$fixture/interview/$harness.sh" "$stage/adapter.sh"
# Allow the container UID to traverse the mount. Keep the host parent private.
chmod -R a+rX "$stage"
echo "Interview $harness ($mode, $provider, $model), source $(git rev-parse --short HEAD)"
container=$(docker run --rm -d --init --pull=never --cap-drop=ALL --security-opt no-new-privileges \
    "${runtime[@]}" --mount "type=bind,src=$stage,dst=/fixture,readonly" \
    "${ACTIVATION_IMAGE:-agent-ways-fixture:tier1-native-2.1.306}" sleep 1800)
docker exec "$container" bash /fixture/run-interview.sh "$harness" setup
if [[ $mode != check ]]; then
    if [[ $review == yes ]]; then
        docker exec -it "$container" bash /fixture/run-interview.sh "$harness" review
    fi
    # Supply just this key to an unprivileged process via stdin. /dev/shm
    # belongs to the disposable container and the reader unlinks it.
    docker exec -i "$container" sh -ec 'umask 077; cat > /dev/shm/interview-key' < "$key_file"
fi
docker exec "${terminal[@]}" "$container" bash /fixture/run-interview.sh "$harness" "$mode" "$provider" "$model"
