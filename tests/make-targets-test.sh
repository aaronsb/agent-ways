#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# The suite list in tools/suite-bins drives the Makefile's get-or-build and
# -rebuild pattern rules, `make link`, scripts/install.sh, and one
# build-<name>.yml workflow per binary. Check each consumer against the list.

set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name expected actual
    if [[ "$2" == "$3" ]]; then echo "  PASS: $1"; else echo "  FAIL: $1 — expected [$2], got [$3]"; fail=1; fi
}
has() {  # haystack needle
    grep -qF -- "$2" <<< "$1" && echo yes || echo no
}

bins=$(awk '/^[a-z]/ { print $1 }' "$ROOT/tools/suite-bins")
check "tools/suite-bins lists binaries" "yes" "$([[ -n $bins ]] && echo yes || echo no)"

# Every entry is a real package of the workspace, so a stale entry fails here.
packages=" $(cargo metadata --manifest-path "$ROOT/tools/Cargo.toml" --no-deps --offline --format-version 1 2>/dev/null \
    | jq -r '.packages[].name' | tr '\n' ' ')"
for b in $bins; do
    check "$b is a package in tools/Cargo.toml" "yes" "$([[ $packages == *" $b "* ]] && echo yes || echo no)"
done

# Pattern rules, dry-run. Neither recipe calls $(MAKE) directly, so -n runs nothing.
for b in $bins; do
    get=$(make -s -n -C "$ROOT" "$b" 2>&1)
    check "make $b downloads $b first" "yes" "$(has "$get" "tools/scripts/download-prebuilt.sh $b;")"
    check "make $b falls back to cargo -p $b" "yes" "$(has "$get" "cargo build --release --manifest-path tools/Cargo.toml -p $b ")"
    check "make $b links bin/$b" "yes" "$(has "$get" "tools/target/release/$b\" \"bin/$b.tmp\" && mv -f \"bin/$b.tmp\" \"bin/$b\"")"
    re=$(make -s -n -C "$ROOT" "$b-rebuild" 2>&1)
    check "make $b-rebuild builds with cargo -p $b" "yes" "$(has "$re" "cargo build --release --manifest-path tools/Cargo.toml -p $b")"
    check "make $b-rebuild skips the download" "no" "$(has "$re" "download-prebuilt")"
    check "build-$b.yml builds component $b" "yes" \
        "$(grep -qE "^ *component: $b\$" "$ROOT/.github/workflows/build-$b.yml" 2>/dev/null && echo yes || echo no)"
done

db=$(make -s -n -p -C "$ROOT" help 2>/dev/null)
expected_rebuilds="$(printf '%s-rebuild ' $bins)way-embed-rebuild"
check "update-binaries rebuilds every suite binary and way-embed" "$expected_rebuilds" \
    "$(sed -n 's/^update-binaries: //p' <<< "$db")"
check "relink installs from the same list" "$(echo $bins)" "$(sed -n 's/^SUITE_BINS := //p' <<< "$db")"

# Each caller's paths: filter lists its crate's workspace dependencies.
paths_out=$(bash "$ROOT/scripts/workflow-paths.sh" --check 2>&1)
check "build-*.yml paths match cargo metadata" "0" "$?"
[[ -z $paths_out ]] || echo "$paths_out" | sed 's/^/    /'

# test.yml runs this test, so it must run when a build workflow changes.
for w in "build-*.yml" "reusable-build.yml"; do
    check "test.yml triggers on $w" "2" "$(grep -cF -- "- '.github/workflows/$w'" "$ROOT/.github/workflows/test.yml")"
done

# A failed cargo build stops the get-or-build rule and leaves no bin/attend.
# The app dir holds what the recipe reads; a fake gh finds no release and a
# fake cargo fails its build.
FAILAPP="$WORK/failapp"
mkdir -p "$FAILAPP/tools/scripts" "$FAILAPP/scripts" "$WORK/failbin" "$WORK/failfake"
cp "$ROOT/tools/suite-bins" "$FAILAPP/tools/"
cp "$ROOT/tools/scripts/download-prebuilt.sh" "$ROOT/tools/scripts/prebuilt-lib.sh" "$FAILAPP/tools/scripts/"
cp "$ROOT/scripts/check-rust.sh" "$FAILAPP/scripts/"
printf '#!/bin/sh\n[ "$1" = --version ] && { echo "cargo 1.95.0"; exit 0; }\nexit 101\n' > "$WORK/failbin/cargo"
chmod +x "$WORK/failbin/cargo"
PATH="$WORK/failbin:$ROOT/tests/fixtures/prebuilt:$PATH" FAKE="$WORK/failfake" FAKE_GH_FAIL=api RETRY_MAX=1 \
    HOME="$WORK/home" XDG_CACHE_HOME="$WORK/cache" \
    make -s -f "$ROOT/Makefile" -C "$FAILAPP" attend >/dev/null 2>&1
check "make attend fails when the download and the cargo build both fail" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
check "and leaves no bin/attend" "no" "$([[ -e $FAILAPP/bin/attend || -L $FAILAPP/bin/attend ]] && echo yes || echo no)"

# `make link` and install.sh link the same names from one app dir.
APP="$WORK/app"
mkdir -p "$APP/bin" "$APP/tools"
cp "$ROOT/tools/suite-bins" "$APP/tools/"
for b in $bins; do printf '%s\n' "$b" > "$APP/bin/$b"; done
HOME="$WORK/home" XDG_BIN_HOME="$WORK/make-bin" make -s -f "$ROOT/Makefile" -C "$APP" link >/dev/null 2>&1
fns=$(awk '/^(link_path_binaries|suite_bins)\(\) \{/,/^\}/' "$ROOT/scripts/install.sh")
(
    # shellcheck disable=SC2034  # read by the eval'd install.sh functions
    APP_DIR="$APP" XDG_BIN="$WORK/install-bin"
    eval "$fns"
    link_path_binaries
)
expected=$(printf '%s\n' $bins | sort | tr '\n' ' ')
check "make link links every suite binary" "$expected" "$(ls "$WORK/make-bin" | sort | tr '\n' ' ')"
check "install.sh links every suite binary" "$expected" "$(ls "$WORK/install-bin" | sort | tr '\n' ' ')"

# dev-install builds every suite binary in one cargo call, then swaps the
# builds into the installed app's bin/ (tests/make-link-test.sh runs the swap).
dev=$(HOME="$WORK/home" XDG_BIN_HOME="$WORK/home/.local/bin" make -s -n -C "$ROOT" dev-install APP_DIR="$WORK/devapp" 2>&1)
check "dev-install builds every suite binary" "yes" \
    "$(has "$dev" "cargo build --release --manifest-path tools/Cargo.toml$(printf -- ' -p %s' $bins)")"
check "dev-install swaps the builds into the app" "yes" "$(has "$dev" "_dev_swap")"

# The swap and the restore cover every suite binary and nothing else.
DEVAPP="$WORK/devapp" DEVCO="$WORK/devco"
mkdir -p "$DEVAPP/bin" "$DEVCO/bin"
for b in $bins way-embed; do printf 'app\n' > "$DEVAPP/bin/$b"; printf 'dev\n' > "$DEVCO/bin/$b"; done
HOME="$WORK/home" XDG_BIN_HOME="$WORK/home/.local/bin" make -s -C "$DEVCO" -f "$ROOT/Makefile" _dev_swap APP_DIR="$DEVAPP" >/dev/null 2>&1
check "the swap succeeds" "0" "$?"
check "the swap links each suite binary" "$(echo $bins)" \
    "$(for b in $bins; do [[ $(readlink "$DEVAPP/bin/$b") == "$DEVCO/bin/$b" ]] && printf '%s ' "$b"; done | xargs)"
check "the swap leaves way-embed" "app" "$(cat "$DEVAPP/bin/way-embed")"
HOME="$WORK/home" XDG_BIN_HOME="$WORK/home/.local/bin" make -s -C "$DEVCO" -f "$ROOT/Makefile" dev-restore APP_DIR="$DEVAPP" >/dev/null 2>&1
check "dev-restore succeeds" "0" "$?"
check "dev-restore restores each suite binary" "$(echo $bins)" \
    "$(for b in $bins; do [[ ! -L $DEVAPP/bin/$b && $(cat "$DEVAPP/bin/$b") == app ]] && printf '%s ' "$b"; done | xargs)"
HOME="$WORK/home" XDG_BIN_HOME="$WORK/home/.local/bin" make -s -C "$ROOT" dev-restore APP_DIR="$WORK/no-app" >/dev/null 2>&1
check "dev-restore refuses a missing app" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"

# purge-attend-state refuses while an `attend sensor host` is live. Its pgrep must not
# match its own recipe, whose command line holds the pattern. The fake pgrep
# runs the real one and keeps only the matches in this test's process tree,
# so a sensor host elsewhere on the machine decides nothing here. It
# leaves itself out, as the real pgrep does: its own arguments hold the
# pattern.
REAL_PGREP=$(command -v pgrep)
mkdir -p "$WORK/purgebin"
cat > "$WORK/purgebin/pgrep" <<PGREP
#!/usr/bin/env bash
found=1
for pid in \$("$REAL_PGREP" "\$@"); do
    [[ \$pid -eq \$\$ ]] && continue
    p=\$pid
    while [[ -n \$p && \$p -gt 1 ]]; do
        if [[ \$p -eq $$ ]]; then echo "\$pid"; found=0; break; fi
        p=\$(ps -o ppid= -p "\$p" | tr -d ' ')
    done
done
exit \$found
PGREP
chmod +x "$WORK/purgebin/pgrep"
purge() { PATH="$WORK/purgebin:$PATH" XDG_CACHE_HOME="$WORK/purge-cache" XDG_STATE_HOME="$WORK/purge-state" make -s -C "$ROOT" purge-attend-state >/dev/null 2>&1; }
exists() { [[ -e $1 ]] && echo yes || echo no; }
mkdir -p "$WORK/purge-cache/attend/heartbeat" "$WORK/purge-state/attend/signals" "$WORK/purge-state/attend/state" "$WORK/purge-state/attend/members"
purge
check "purge-attend-state proceeds with no sensor host" "0" "$?"
check "and wipes the attend cache" "no" "$(exists "$WORK/purge-cache/attend")"
check "and wipes the message store" "no" "$(exists "$WORK/purge-state/attend/signals")"
check "and wipes the seen-sets" "no" "$(exists "$WORK/purge-state/attend/state")"
check "and keeps the member registry" "yes" "$(exists "$WORK/purge-state/attend/members")"
# XDG roots with a space resolve whole. A split on the space would land on
# the decoys at the first word, which must survive.
SPC="$WORK/c space/cache" SPS="$WORK/s space/state"
mkdir -p "$SPC/attend/heartbeat" "$SPS/attend/signals" "$SPS/attend/state" "$SPS/attend/members" \
    "$WORK/c/attend/heartbeat" "$WORK/s/attend/signals" "$WORK/s/attend/state"
PATH="$WORK/purgebin:$PATH" XDG_CACHE_HOME="$SPC" XDG_STATE_HOME="$SPS" make -s -C "$ROOT" purge-attend-state >/dev/null 2>&1
check "purge-attend-state proceeds with spaced XDG roots" "0" "$?"
check "and wipes the spaced attend cache" "no" "$(exists "$SPC/attend")"
check "and wipes the spaced message store" "no" "$(exists "$SPS/attend/signals")"
check "and wipes the spaced seen-sets" "no" "$(exists "$SPS/attend/state")"
check "and keeps the spaced member registry" "yes" "$(exists "$SPS/attend/members")"
check "and leaves the cache decoy at the split path" "yes" "$(exists "$WORK/c/attend/heartbeat")"
check "and leaves the message-store decoy at the split path" "yes" "$(exists "$WORK/s/attend/signals")"
check "and leaves the seen-set decoy at the split path" "yes" "$(exists "$WORK/s/attend/state")"
mkdir -p "$WORK/purge-cache/attend/heartbeat" "$WORK/purge-state/attend/signals"
(exec -a "attend sensor host" sleep 30) &
live=$!
purge
check "purge-attend-state refuses while a sensor host is live" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
check "and keeps the attend cache" "yes" "$(exists "$WORK/purge-cache/attend")"
check "and keeps the message store" "yes" "$(exists "$WORK/purge-state/attend/signals")"
kill "$live" 2>/dev/null
wait "$live" 2>/dev/null

# test-unit builds tui-harness, names it for the terminal tests and requires
# tmux where there is one. Stub cargo and tmux show what the tests would see.
mkdir -p "$WORK/unit-bin"
cat > "$WORK/unit-bin/cargo" <<'STUB'
#!/bin/sh
case "$1" in
    build) echo '{"reason":"compiler-artifact","executable":"'"$STUB_BIN"'"}' ;;
    test) echo "bin=$TUI_HARNESS_BIN require=$TUI_HARNESS_REQUIRE_TMUX"; exit "${STUB_TEST:-0}" ;;
esac
STUB
printf '#!/bin/sh\nexit "${STUB_TMUX:-0}"\n' > "$WORK/unit-bin/tmux"
chmod +x "$WORK/unit-bin/cargo" "$WORK/unit-bin/tmux"
unit() {  # VAR=value...
    env -u TUI_HARNESS_BIN -u TUI_HARNESS_REQUIRE_TMUX PATH="$WORK/unit-bin:$PATH" "$@" make -s -C "$ROOT" test-unit 2>&1
}
harness="$WORK/unit-bin/cargo"  # any executable file stands in for the binary
out=$(unit STUB_BIN="$harness")
check "test-unit names the harness it built and requires tmux" "yes" "$(has "$out" "bin=$harness require=1")"
check "and says the tests passed" "Unit tests passed." "$(tail -1 <<< "$out")"
out=$(unit STUB_BIN="$harness" STUB_TMUX=127)
check "without tmux it names the harness and does not require tmux" "yes" "$(grep -qxF "bin=$harness require=" <<< "$out" && echo yes || echo no)"
check "and its last line says the terminal tests were skipped" "yes" "$(has "$(tail -1 <<< "$out")" "terminal tests were SKIPPED")"
unit STUB_BIN="$harness" STUB_TEST=1 >/dev/null
check "test-unit fails when a test fails" "yes" "$([[ $? -ne 0 ]] && echo yes || echo no)"
out=$(unit STUB_BIN="$WORK/no-such-binary"); rc=$?
check "test-unit fails when the build names no binary" "yes" "$([[ $rc -ne 0 ]] && echo yes || echo no)"
check "and runs no test" "no" "$(has "$out" "require=")"

exit $fail
