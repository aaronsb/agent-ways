#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# `make link` puts the suite on PATH and writes nothing under ~/.claude.
# `make dev-install` swaps each binary in the installed app's bin/ for a
# link to a checkout's build and keeps the installed one aside; `make
# dev-restore` puts it back. The swap is tested through `_dev_swap`,
# dev-install's last step, so no cargo build runs. MAKEFILE overrides the
# Makefile under test.
#
# References:
# - ADR-519 item 1: ~/.claude holds only what Claude Code itself manages.

set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
MAKEFILE="${MAKEFILE:-$ROOT/Makefile}"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name expected actual
    if [[ "$2" == "$3" ]]; then echo "  PASS: $1"; else echo "  FAIL: $1 — expected [$2], got [$3]"; fail=1; fi
}

bins=$(awk '/^[a-z]/ { print $1 }' "$ROOT/tools/suite-bins")
export HOME="$WORK/home" XDG_BIN_HOME="$WORK/home/.local/bin"
mkdir -p "$HOME"

# The installed app: a released binary for each suite name, and way-embed.
APP="$WORK/app"
mkdir -p "$APP/bin" "$APP/tools"
cp "$ROOT/tools/suite-bins" "$APP/tools/"
for b in $bins way-embed; do printf 'app %s\n' "$b" > "$APP/bin/$b"; done

# --- make link -------------------------------------------------------------
make -s -f "$MAKEFILE" -C "$APP" link >/dev/null 2>&1
check "make link succeeds" "0" "$?"
for b in $bins; do
    check "make link links $b onto PATH" "$APP/bin/$b" "$(readlink "$XDG_BIN_HOME/$b")"
done
check "make link leaves way-embed in the app" "no" "$([[ -e $XDG_BIN_HOME/way-embed || -L $XDG_BIN_HOME/way-embed ]] && echo yes || echo no)"
check "make link writes nothing under ~/.claude" "no" "$([[ -e $HOME/.claude ]] && echo yes || echo no)"
make -s -f "$MAKEFILE" -C "$APP" link >/dev/null 2>&1
check "make link is idempotent" "$APP/bin/ways" "$(readlink "$XDG_BIN_HOME/ways")"

# --- dev-install's swap ----------------------------------------------------
# A checkout with every suite binary built, as dev-install leaves bin/.
DEV="$WORK/checkout"
mkdir -p "$DEV/bin" "$DEV/.git"
for b in $bins; do printf 'dev %s\n' "$b" > "$DEV/bin/$b"; done
swap() { make -s -f "$MAKEFILE" -C "$DEV" _dev_swap APP_DIR="$APP" 2>&1; }
restore() { make -s -f "$MAKEFILE" -C "$DEV" dev-restore APP_DIR="$APP" 2>&1; }
kept="$APP/bin/.dev-installed"

out=$(swap)
check "the swap succeeds" "0" "$?"
for b in $bins; do
    check "the swap links the app's $b to the dev build" "$DEV/bin/$b" "$(readlink "$APP/bin/$b")"
    check "the swap keeps the installed $b aside" "app $b" "$(cat "$kept/$b" 2>/dev/null)"
done
check "PATH reaches the dev build through the app" "dev ways" "$(cat "$XDG_BIN_HOME/ways")"
check "the swap leaves way-embed alone" "app way-embed" "$(cat "$APP/bin/way-embed")"
check "the swap writes nothing under ~/.claude" "no" "$([[ -e $HOME/.claude ]] && echo yes || echo no)"

# Again: the kept copy is still the installed binary, not the dev link.
swap >/dev/null
check "a second swap keeps the installed binary aside" "app ways" "$(cat "$kept/ways")"
check "a second swap keeps a real file aside" "file" "$([[ -L $kept/ways ]] && echo link || echo file)"

# dev-restore puts each installed binary back.
out=$(restore)
check "dev-restore succeeds" "0" "$?"
for b in $bins; do
    check "dev-restore puts the installed $b back" "app $b" "$(cat "$APP/bin/$b")"
    check "and it is a file again" "file" "$([[ -L $APP/bin/$b ]] && echo link || echo file)"
done
check "dev-restore removes the kept folder" "no" "$([[ -e $kept ]] && echo yes || echo no)"
out=$(restore)
check "dev-restore with nothing swapped fails" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
check "and says so" "yes" "$(grep -q 'nothing restored' <<< "$out" && echo yes || echo no)"

# A binary an update replaced after the swap stays, and its stale kept copy goes.
swap >/dev/null
rm "$APP/bin/attend"
printf 'release attend\n' > "$APP/bin/attend"
restore >/dev/null
check "dev-restore keeps a binary replaced since the swap" "release attend" "$(cat "$APP/bin/attend")"
check "dev-restore restores the others" "app ways" "$(cat "$APP/bin/ways")"
check "and drops the stale kept copy" "no" "$([[ -e $kept/attend ]] && echo yes || echo no)"
# The swap after that update keeps the newer binary aside.
swap >/dev/null
check "a swap after an update keeps the newer binary" "release attend" "$(cat "$kept/attend")"
restore >/dev/null

# An app built from source links bin/<name> into its own build: that link
# is the installed binary, kept and restored as a link.
mkdir -p "$APP/tools/target/release"
printf 'app-built ways\n' > "$APP/tools/target/release/ways"
rm "$APP/bin/ways" && ln -s "$APP/tools/target/release/ways" "$APP/bin/ways"
swap >/dev/null
check "a source-built app's link is kept aside" "$APP/tools/target/release/ways" "$(readlink "$kept/ways")"
restore >/dev/null
check "and restored" "$APP/tools/target/release/ways" "$(readlink "$APP/bin/ways")"

# A binary the app does not have: the swap records its absence, a second
# swap keeps that record, and dev-restore removes the dev link.
mv "$APP/bin/attend-chat" "$WORK/attend-chat.app"
swap >/dev/null
check "a swap records a binary the app lacks" "yes" "$([[ -e $kept/attend-chat.absent ]] && echo yes || echo no)"
swap >/dev/null
check "a second swap does not keep the dev link aside" "no" "$([[ -e $kept/attend-chat || -L $kept/attend-chat ]] && echo yes || echo no)"
out=$(restore)
check "dev-restore removes a dev link the app had no binary for" "no" "$([[ -e $APP/bin/attend-chat || -L $APP/bin/attend-chat ]] && echo yes || echo no)"
check "and says so" "yes" "$(grep -q "removed $APP/bin/attend-chat" <<< "$out" && echo yes || echo no)"
check "and restores the others" "file app ways-mcp" "$([[ -L $APP/bin/ways-mcp ]] && echo link || echo file) $(cat "$APP/bin/ways-mcp")"

# A kept copy that is itself a dev link, from an older dev-install, is
# never moved back into bin/.
mkdir -p "$kept"
ln -s "$DEV/bin/attend-chat" "$kept/attend-chat"
ln -s "$DEV/bin/attend-chat" "$APP/bin/attend-chat"
restore >/dev/null
check "dev-restore never restores a dev link" "no" "$([[ -e $APP/bin/attend-chat || -L $APP/bin/attend-chat ]] && echo yes || echo no)"
check "and drops it from the kept folder" "no" "$([[ -e $kept ]] && echo yes || echo no)"
mv "$WORK/attend-chat.app" "$APP/bin/attend-chat"

# An older dev-install linked the PATH into a checkout: dev-restore points
# those links back at the app.
ln -sfn "$DEV/bin/ways" "$XDG_BIN_HOME/ways"
ln -sfn "$DEV/bin/attend" "$XDG_BIN_HOME/attend"
out=$(restore)
check "dev-restore repoints PATH links into a checkout" "0" "$?"
check "ways on PATH names the app again" "$APP/bin/ways" "$(readlink "$XDG_BIN_HOME/ways")"
check "attend on PATH names the app again" "$APP/bin/attend" "$(readlink "$XDG_BIN_HOME/attend")"
check "a PATH link into the app is left as it is" "$APP/bin/ways-mcp" "$(readlink "$XDG_BIN_HOME/ways-mcp")"

# The swap and the restore never leave a binary missing: each link is made
# beside its path and renamed over it. A spy on ln and mv records whether
# the app's ways is there whenever either runs.
SPY="$WORK/spy"
mkdir -p "$SPY"
for tool in ln mv; do
    printf '#!/usr/bin/env bash\n{ [[ -e "%s" || -L "%s" ]] && echo present || echo missing; } >> "%s"\nexec "%s" "$@"\n' \
        "$APP/bin/ways" "$APP/bin/ways" "$WORK/spy.log" "$(command -v "$tool")" > "$SPY/$tool"
    chmod +x "$SPY/$tool"
done
PATH="$SPY:$PATH" swap >/dev/null
PATH="$SPY:$PATH" restore >/dev/null
check "the app's ways is never missing during a swap or a restore" "0" "$(grep -c missing "$WORK/spy.log")"
check "the spy saw the swap and the restore" "yes" "$([[ $(wc -l < "$WORK/spy.log") -gt 4 ]] && echo yes || echo no)"
check "and the restore brought the app's ways back" "$APP/tools/target/release/ways" "$(readlink "$APP/bin/ways")"

# Refusals: no app, and the app itself as the checkout.
out=$(make -s -f "$MAKEFILE" -C "$DEV" _dev_swap APP_DIR="$WORK/no-app" 2>&1)
check "the swap refuses a missing app" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
out=$(make -s -f "$MAKEFILE" -C "$APP" _dev_swap APP_DIR="$APP" 2>&1)
check "the swap refuses the app as its own checkout" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
check "the app's binaries stay" "file app ways-mcp" "$([[ -L $APP/bin/ways-mcp ]] && echo link || echo file) $(cat "$APP/bin/ways-mcp")"

# An app reached through a symlinked share dir, built from source: its
# bin/ways link records the physical path ($(CURDIR)), not APP_DIR. That
# link is the installed binary, not a dev link, so dev-restore keeps it.
SHARE_REAL="$WORK/share-real"
mkdir -p "$SHARE_REAL/agent-ways/bin" "$SHARE_REAL/agent-ways/tools/target/release"
ln -s "$SHARE_REAL" "$WORK/share"
LAPP="$WORK/share/agent-ways"
for b in $bins; do printf 'app %s\n' "$b" > "$SHARE_REAL/agent-ways/bin/$b"; done
printf 'app-built ways\n' > "$SHARE_REAL/agent-ways/tools/target/release/ways"
rm "$SHARE_REAL/agent-ways/bin/ways"
ln -s "$SHARE_REAL/agent-ways/tools/target/release/ways" "$SHARE_REAL/agent-ways/bin/ways"
lkept="$LAPP/bin/.dev-installed"
make -s -f "$MAKEFILE" -C "$DEV" _dev_swap APP_DIR="$LAPP" >/dev/null 2>&1
check "a swap through a symlinked share dir keeps the source-built link aside" \
    "$SHARE_REAL/agent-ways/tools/target/release/ways" "$(readlink "$lkept/ways")"
check "and records no absence for it" "no" "$([[ -e $lkept/ways.absent ]] && echo yes || echo no)"
make -s -f "$MAKEFILE" -C "$DEV" dev-restore APP_DIR="$LAPP" >/dev/null 2>&1
check "dev-restore through a symlinked share dir leaves bin/ways in place" \
    "$SHARE_REAL/agent-ways/tools/target/release/ways" "$(readlink "$LAPP/bin/ways")"
check "and the app's ways runs" "app-built ways" "$(cat "$LAPP/bin/ways" 2>/dev/null)"

exit $fail
