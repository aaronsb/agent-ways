#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# statusline.sh: the agent segment reads `attend peer whoami --display`, and
# drops out without attend or with one that lacks the command. The git segments parse remotes and mark a dirty tree. Sourcing
# prints nothing, and segments survive a strict-mode caller. Stub `attend`
# binaries stand in for a live session.

set -u
# A BASH_ENV that composes PATH would put a real attend ahead of the stubs
# in every `bash -c` below.
unset BASH_ENV ENV
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT="$ROOT/statusline.sh"
WORK=$(mktemp -d)
BASH_BIN=$(command -v bash)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name expected actual
    if [[ "$2" == "$3" ]]; then
        echo "  PASS: $1"
    else
        echo "  FAIL: $1 — expected [$2], got [$3]"
        fail=1
    fi
}

stub() {  # dir body
    mkdir -p "$WORK/$1"
    printf '#!%s\n%s\n' "$BASH_BIN" "$2" > "$WORK/$1/attend"
    chmod +x "$WORK/$1/attend"
}

# Current attend: --display prints the name alone.
stub current '[[ "$*" == "peer whoami --display" ]] && { echo "Chaucer-2"; exit 0; }; exit 1'

# attend before the grouped CLI: clap rejects `peer` as a usage error.
stub old 'echo "error: unrecognized subcommand" >&2; exit 2'

# attend that hangs past SL_TIMEOUT.
stub hang 'sleep 5'

# PATH with no attend: the system directories, plus bash's own where it
# lives elsewhere (NixOS).
BARE="$(dirname "$BASH_BIN"):/usr/bin:/bin"

# An adapter supplies the session and directory explicitly. Two sessions
# in the same directory must not borrow the status process's identity.
stub explicit '[[ "$*" == "peer whoami --display --harness codex --session thread-a" ]] && echo Alba
[[ "$*" == "peer whoami --display --harness claude-code --session thread-b" ]] && echo Moss
exit 0'
if command -v jq >/dev/null; then
    for pair in 'codex thread-a Alba' 'claude-code thread-b Moss'; do
        read -r kind sid nick <<< "$pair"
        input=$(jq -cn --arg h "$kind" --arg s "$sid" --arg d "$WORK" \
            '{session_id:$s,cwd:$d} + (if $h == "codex" then {harness:$h} else {} end)')
        line=$(PATH="$WORK/explicit:$BARE" "$SCRIPT" <<< "$input")
        check "$kind uses the host session and directory" "🤖 $nick 📁 ${WORK##*/} " "${line%%|*}"
    done
fi

name_with() {  # PATH
    PATH="$1" bash -c "source '$SCRIPT'; sl_agent_name"
}

check "current attend uses --display" "Chaucer-2" "$(name_with "$WORK/current:$BARE")"
check "attend without peer whoami gives no name" "" "$(name_with "$WORK/old:$BARE")"
check "no attend gives no name" "" "$(name_with "$BARE")"
check "no attend drops the agent segment" "" \
    "$(PATH="$BARE" bash -c "source '$SCRIPT'; sl_agent")"
check "agent segment carries a trailing space" "🤖 Chaucer-2 " \
    "$(PATH="$WORK/current:$BARE" bash -c "source '$SCRIPT'; sl_agent")"
check "sourcing prints nothing" "" "$(bash -c "source '$SCRIPT'")"

check "a strict-mode caller survives a failing attend" "survived" \
    "$(cd "$WORK" && PATH="$WORK/old:$BARE" bash -c "set -euo pipefail; source '$SCRIPT'; sl_agent_name >/dev/null; sl_git; sl_remote; echo survived" 2>/dev/null)"

if command -v timeout > /dev/null 2>&1 || command -v gtimeout > /dev/null 2>&1; then
    start=$(date +%s%N)
    out=$(PATH="$WORK/hang:$BARE" SL_TIMEOUT=1 bash -c "source '$SCRIPT'; sl_agent_name")
    elapsed_ms=$(( ($(date +%s%N) - start) / 1000000 ))
    check "a hung attend gives no name" "" "$out"
    check "a hung attend costs one timeout (${elapsed_ms}ms)" "yes" \
        "$( (( elapsed_ms < 1800 )) && echo yes || echo no)"
fi

# zsh -f skips the user's startup files, which could put a real attend
# back on PATH.
if command -v zsh > /dev/null 2>&1; then
    check "sourcing from zsh prints nothing" "" "$(zsh -f -c "source '$SCRIPT'")"
    check "sourcing from zsh under nounset prints nothing" "" "$(zsh -f -u -c "source '$SCRIPT'" 2>&1)"
    check "segments run under zsh" "🤖 Chaucer-2 " \
        "$(PATH="$WORK/current:$BARE" zsh -f -c "source '$SCRIPT'; sl_agent")"
fi

# Git segments, in a throwaway repo.
REPO="$WORK/repo"
git init -q -b main "$REPO"
git -C "$REPO" -c commit.gpgsign=false -c user.name=t -c user.email=t@t commit -q --allow-empty -m init
in_repo() {  # function
    (cd "$REPO" && PATH="$BARE" bash -c "source '$SCRIPT'; $1")
}
check "clean branch" "🔀 main " "$(in_repo sl_git)"
touch "$REPO/dirty"
check "dirty tree is starred" "🔀 main* " "$(in_repo sl_git)"
rm "$REPO/dirty"
git -C "$REPO" checkout -q --detach
check "detached HEAD shows the short sha" "🔀 $(git -C "$REPO" rev-parse --short HEAD) " "$(in_repo sl_git)"
check "no origin, no remote segment" "" "$(in_repo sl_remote)"

git -C "$REPO" remote add origin placeholder
for pair in \
    "git@github.com:o/r.git|o/r" \
    "https://github.com/o/r.git|o/r" \
    "https://github.com/o/r|o/r" \
    "https://github.com/o/r/|o/r" \
    "ssh://git@github.com/o/r.git|o/r" \
    "ssh://git@github.com:22/o/r.git|o/r" \
    "https://x-access-token:SECRET@github.com/o/r.git|o/r"; do
    url=${pair%|*}
    git -C "$REPO" remote set-url origin "$url"
    check "remote $url" "📡 ${pair#*|} " "$(in_repo sl_remote)"
done
git -C "$REPO" remote set-url origin garbage
check "an unparseable remote shows nothing" "" "$(in_repo sl_remote)"

line=$(cd "$WORK" && PATH="$WORK/current:$BARE" bash "$SCRIPT")
if [[ "$line" =~ ^🤖\ Chaucer-2\ 📁\ [^\ ]+\ \|\ 🕐\ [0-9]{2}:[0-9]{2}$ ]]; then
    echo "  PASS: executing renders the full line outside a repo"
else
    echo "  FAIL: executing renders the full line outside a repo — got [$line]"
    fail=1
fi

exit $fail
