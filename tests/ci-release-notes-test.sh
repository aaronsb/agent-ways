#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# scripts/ci-release-notes.sh against a scratch origin: a tag whose message
# carries notes, read from a checkout that holds the tag as a lightweight ref
# the way actions/checkout leaves it; a tag with an empty body; and, where
# ssh-keygen is present, an SSH-signed tag whose signature stays out of the
# notes; and a tag it cannot fetch, which gives the fixed text alone. The
# signing key is a throwaway made in the scratch directory.

set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT="$ROOT/scripts/ci-release-notes.sh"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name expected actual
    if [[ "$2" == "$3" ]]; then echo "  PASS: $1"; else echo "  FAIL: $1 — expected [$2], got [$3]"; fail=1; fi
}

# Git reads only this config, so the operator's signing and hooks stay out.
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=$WORK/gitconfig
printf '[user]\n\tname = t\n\temail = t@t\n[commit]\n\tgpgsign = false\n[tag]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n' > "$GIT_CONFIG_GLOBAL"

src=$WORK/src
git init -q "$src"
git -C "$src" commit -q --allow-empty -m base
git -C "$src" tag -a --cleanup=whitespace ways-v1.1.0 -m "ways v1.1.0" -m $'## Fixes\n\n- a fix\n\nPull requests: #7'
git -C "$src" tag -a ways-v1.0.0 -m "ways v1.0.0"
signed=no
if command -v ssh-keygen >/dev/null; then
    ssh-keygen -q -t ed25519 -N '' -C t -f "$WORK/key" >/dev/null
    git -C "$src" -c gpg.format=ssh -c user.signingkey="$WORK/key" \
        tag -s --cleanup=whitespace ways-v1.2.0 -m "ways v1.2.0" -m $'## Features\n\n- a feature' && signed=yes
fi
git clone -q --bare "$src" "$WORK/origin.git"

# The checkout: the commit, and each tag as a lightweight ref to it.
co=$WORK/co
git init -q "$co"
git -C "$co" remote add origin "$WORK/origin.git"
sha=$(git -C "$src" rev-parse HEAD)
git -C "$co" fetch -q --no-tags origin "$sha"
for t in ways-v1.0.0 ways-v1.1.0 ways-v1.2.0; do git -C "$co" tag "$t" "$sha"; done

notes() { (cd "$co" && NOTES=$'Install text.\nSecond line.' bash "$SCRIPT" "$1") 2>&1; }

check "a tag with notes puts them ahead of the fixed text, after a rule" \
    $'## Fixes\n\n- a fix\n\nPull requests: #7\n\n---\n\nInstall text.\nSecond line.' "$(notes ways-v1.1.0)"
check "a tag with an empty body gives the fixed text alone" $'Install text.\nSecond line.' "$(notes ways-v1.0.0)"
if [[ "$signed" == yes ]]; then
    check "a signed tag's signature stays out" $'## Features\n\n- a feature\n\n---\n\nInstall text.\nSecond line.' "$(notes ways-v1.2.0)"
else
    echo "  SKIP: ssh-keygen is not present; the signed tag is not checked"
fi
check "a tag origin does not hold gives the fixed text alone" $'Install text.\nSecond line.' \
    "$(cd "$co" && NOTES=$'Install text.\nSecond line.' bash "$SCRIPT" nope-v1 2>/dev/null)"
check "  and exits 0" ok "$( (cd "$co" && bash "$SCRIPT" nope-v1 >/dev/null 2>&1) && echo ok || echo fail)"
check "  with a warning in the log" "::warning::could not fetch tag nope-v1" \
    "$( (cd "$co" && bash "$SCRIPT" nope-v1 2>&1 >/dev/null) | grep -oF '::warning::could not fetch tag nope-v1')"
git -C "$co" remote set-url origin "$WORK/missing.git"
check "an origin that cannot be reached gives the fixed text alone" "Install text." \
    "$(cd "$co" && NOTES="Install text." bash "$SCRIPT" ways-v1.1.0 2>/dev/null)"

exit $fail
