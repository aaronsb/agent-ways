#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# scripts/migrate-to-agents: a preview changes nothing; --apply moves
# tracked files with git mv and untracked ones with mv, in a directory whose
# name has a space too; a destination that holds the `ways init` stub is
# replaced; any other destination that exists is skipped and its source
# kept; --force replaces it and keeps it as <name>.replaced-<timestamp>;
# the opt-out markers move; the handoff stays.
#
# References:
# - ADR-519 item 1: the migration script and what it moves.

set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SCRIPT="$ROOT/scripts/migrate-to-agents"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name expected actual
    if [[ "$2" == "$3" ]]; then echo "  PASS: $1"; else echo "  FAIL: $1 — expected [$2], got [$3]"; fail=1; fi
}
has() { [[ -e "$1" ]] && echo yes || echo no; }
# The script's copy of a `ways init` stub, $1. tools/ways-cli's init tests
# hold the copies to the binary's.
stub() { cat "$ROOT/scripts/migrate-to-agents.stubs/$1"; }

echo "migrate-to-agents"

P="$WORK/proj"
mkdir -p "$P/.claude/ways/dom/a" "$P/.claude/attend/sensors"
printf -- '---\ndescription: a\n---\n' > "$P/.claude/ways/dom/a/a.md"
printf 'enabled: true\n' > "$P/.claude/ways.yaml"
printf 'disinclude\n' > "$P/.claude/.ways-embed"
printf 'kind: command\n' > "$P/.claude/attend/sensors/disk.yaml"
printf 'handoff\n' > "$P/.claude/handoff.wrap.md"
touch "$P/.claude/no-agents-migration" "$P/.claude/no-doc-tooling" "$P/.claude/no-adr-tooling"
git -C "$P" init -q
git -C "$P" -c user.name=t -c user.email=t@t add .claude/ways .claude/ways.yaml
git -C "$P" -c user.name=t -c user.email=t@t -c commit.gpgsign=false commit -qm init
# Untracked: the attend overlay and the sensor spec.
printf 'governor: {}\n' > "$P/.claude/attend.yaml"
# Destinations that exist already: the stub ways.yaml a session start's
# `ways init` wrote, and a template someone edited.
mkdir -p "$P/.agents/ways"
stub ways.yaml > "$P/.agents/ways.yaml"
check "the script carries a ways.yaml stub" "yes" "$([[ -s "$P/.agents/ways.yaml" ]] && echo yes || echo no)"
printf 'mine\n' > "$P/.agents/ways/_template.md"
printf 'theirs\n' > "$P/.claude/ways/_template.md"

before=$(cd "$P" && find . -path ./.git -prune -o -print | sort; git -C "$P" status --porcelain)
out=$(cd "$P" && "$SCRIPT")
rc=$?
after=$(cd "$P" && find . -path ./.git -prune -o -print | sort; git -C "$P" status --porcelain)
check "preview exits 0" "0" "$rc"
check "preview changes nothing" "$before" "$after"
check "preview names a git mv" "yes" "$(grep -q 'would    git mv .claude/ways/dom/a/a.md -> .agents/ways/dom/a/a.md' <<<"$out" && echo yes || echo no)"
check "preview names a plain mv" "yes" "$(grep -q 'would    mv .claude/attend.yaml -> .agents/attend.yaml' <<<"$out" && echo yes || echo no)"
check "preview names the stub it replaces" "yes" "$(grep -qF 'would    git mv .claude/ways.yaml -> .agents/ways.yaml (replaces the ways init stub)' <<<"$out" && echo yes || echo no)"

out=$(cd "$P" && "$SCRIPT" --apply)
rc=$?
check "apply exits 0" "0" "$rc"
check "tracked way moved" "yes" "$(has "$P/.agents/ways/dom/a/a.md")"
check "tracked way gone from .claude" "no" "$(has "$P/.claude/ways/dom")"
check "tracked ways.yaml replaced the stub" "enabled: true" "$(cat "$P/.agents/ways.yaml")"
check "stub replacement reported" "yes" "$(grep -qF 'moved    git mv .claude/ways.yaml -> .agents/ways.yaml (replaces the ways init stub)' <<<"$out" && echo yes || echo no)"
check "a replaced stub leaves no copy" "" "$(cd "$P" && find .agents -name '*.replaced-*')"
check "embed marker moved" "disinclude" "$(cat "$P/.agents/.ways-embed" 2>/dev/null)"
check "untracked attend.yaml moved" "governor: {}" "$(cat "$P/.agents/attend.yaml" 2>/dev/null)"
check "untracked sensor moved" "kind: command" "$(cat "$P/.agents/attend/sensors/disk.yaml" 2>/dev/null)"
check "emptied .claude/attend removed" "no" "$(has "$P/.claude/attend")"
check "existing destination kept" "mine" "$(cat "$P/.agents/ways/_template.md")"
check "skipped source kept" "theirs" "$(cat "$P/.claude/ways/_template.md")"
check "skip reported" "yes" "$(grep -q 'skip     .claude/ways/_template.md' <<<"$out" && echo yes || echo no)"
check "skip says how to finish" "yes" "$(grep -qF '.agents/ways/_template.md already exists; merge it by hand, or run again with --force' <<<"$out" && echo yes || echo no)"
for m in no-agents-migration no-doc-tooling no-adr-tooling; do
    check "marker $m moved" "yes no" "$(has "$P/.agents/$m") $(has "$P/.claude/$m")"
done
check "handoff left in place" "handoff" "$(cat "$P/.claude/handoff.wrap.md")"

# A stub template is replaced too; a template that differs by one byte is
# kept.
T="$WORK/template"
mkdir -p "$T/.claude/ways" "$T/.agents/ways" "$T/e/.claude/ways" "$T/e/.agents/ways"
stub _template.md > "$T/.agents/ways/_template.md"
check "the script carries a template stub" "yes" "$(grep -q '^# Way Template$' "$T/.agents/ways/_template.md" && echo yes || echo no)"
{ stub _template.md; printf 'x\n'; } > "$T/e/.agents/ways/_template.md"
printf 'old template\n' | tee "$T/.claude/ways/_template.md" > "$T/e/.claude/ways/_template.md"
out=$(cd "$T" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --apply)
check "stub template replaced" "old template" "$(cat "$T/.agents/ways/_template.md")"
out=$(cd "$T/e" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --apply)
check "edited template kept" "x" "$(tail -n 1 "$T/e/.agents/ways/_template.md")"
check "edited template's source kept" "old template" "$(cat "$T/e/.claude/ways/_template.md")"

# --force replaces any destination and keeps the file it held beside it.
# Without --apply it changes nothing.
G="$WORK/force"
mkdir -p "$G/.claude/ways" "$G/.agents/ways"
printf 'mine\n' > "$G/.agents/ways/_template.md"
printf 'theirs\n' > "$G/.claude/ways/_template.md"
before=$(cd "$G" && find . | sort)
out=$(cd "$G" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --force)
check "force preview changes nothing" "$before" "$(cd "$G" && find . | sort)"
check "force preview names the copy it keeps" "yes" "$(grep -qE 'would    mv .claude/ways/_template.md -> .agents/ways/_template.md \(keeps the file it replaces as .agents/ways/_template.md.replaced-[0-9]{8}T[0-9]{6}Z\)' <<<"$out" && echo yes || echo no)"
out=$(cd "$G" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --apply --force)
check "force: apply exits 0" "0" "$?"
check "force: destination replaced" "theirs" "$(cat "$G/.agents/ways/_template.md")"
check "force: source gone" "no" "$(has "$G/.claude/ways/_template.md")"
check "force: the replaced file is kept" "mine" "$(cat "$G"/.agents/ways/_template.md.replaced-* 2>/dev/null)"

# A tracked way and an untracked file beside it, in a directory whose name
# has a space: the tracked file moves with git mv, the other with mv.
S="$WORK/spaced"
mkdir -p "$S/.claude/ways/my dom/b"
printf -- '---\ndescription: b\n---\n' > "$S/.claude/ways/my dom/b/b.md"
git -C "$S" init -q
git -C "$S" -c user.name=t -c user.email=t@t add ".claude/ways/my dom/b/b.md"
git -C "$S" -c user.name=t -c user.email=t@t -c commit.gpgsign=false commit -qm init
printf 'scratch\n' > "$S/.claude/ways/my dom/b/notes.txt"
out=$(cd "$S" && "$SCRIPT" --apply)
check "spaced: apply exits 0" "0" "$?"
check "spaced: tracked way moved with git mv" "yes" "$(grep -qF 'moved    git mv .claude/ways/my dom/b/b.md -> .agents/ways/my dom/b/b.md' <<<"$out" && echo yes || echo no)"
check "spaced: untracked file moved with mv" "yes" "$(grep -qF 'moved    mv .claude/ways/my dom/b/notes.txt -> .agents/ways/my dom/b/notes.txt' <<<"$out" && echo yes || echo no)"
check "spaced: untracked file arrived" "scratch" "$(cat "$S/.agents/ways/my dom/b/notes.txt" 2>/dev/null)"
check "spaced: git sees the tracked move as a rename" "R" "$(git -C "$S" status --porcelain -- ".claude/ways/my dom/b/b.md" ".agents/ways/my dom/b/b.md" | cut -c1)"
check "spaced: the untracked file stays untracked" "??" "$(git -C "$S" status --porcelain --untracked-files=all -- ".agents/ways/my dom/b/notes.txt" | cut -c1-2)"
check "spaced: .claude/ways emptied" "no" "$(has "$S/.claude/ways/my dom")"

# Outside a git work tree every move is a plain mv.
Q="$WORK/plain"
mkdir -p "$Q/.claude/ways/x"
printf 'w\n' > "$Q/.claude/ways/x/x.md"
out=$(cd "$Q" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --apply)
check "plain mv outside git" "yes" "$(grep -q 'moved    mv .claude/ways/x/x.md -> .agents/ways/x/x.md' <<<"$out" && echo yes || echo no)"
check "plain mv moved the file" "w" "$(cat "$Q/.agents/ways/x/x.md" 2>/dev/null)"

# A failed move exits non-zero: the destination's parent is a file.
F="$WORK/fail"
mkdir -p "$F/.claude/ways/y" "$F/.agents"
printf 'y\n' > "$F/.claude/ways/y/y.md"
printf 'not a dir\n' > "$F/.agents/ways"
mkdir -p "$F/.claude/attend/sensors"; printf 's\n' > "$F/.claude/attend/sensors/s.yaml"
printf 'blocker\n' > "$F/.agents/attend"
out=$(cd "$F" && GIT_CEILING_DIRECTORIES="$WORK" "$SCRIPT" --apply 2>&1)
check "a failed move exits non-zero" "1" "$?"

# A copy of the script with no stub copies beside it keeps every
# destination, and says why.
N="$WORK/nostubs"
mkdir -p "$N/bin" "$N/p/.claude" "$N/p/.agents"
cp "$SCRIPT" "$N/bin/"
stub ways.yaml > "$N/p/.agents/ways.yaml"
printf 'enabled: true\n' > "$N/p/.claude/ways.yaml"
out=$(cd "$N/p" && GIT_CEILING_DIRECTORIES="$WORK" "$N/bin/migrate-to-agents" --apply)
check "no stub copies: says so" "yes" "$(grep -q '^note     no stub copies' <<<"$out" && echo yes || echo no)"
check "no stub copies: the stub is kept" "yes" "$(cmp -s <(stub ways.yaml) "$N/p/.agents/ways.yaml" && echo yes || echo no)"

check "usage error exits 2" "2" "$(cd "$P" && "$SCRIPT" --bogus >/dev/null 2>&1; echo $?)"

if (( fail )); then echo "migrate-to-agents: FAILED"; exit 1; fi
echo "migrate-to-agents: all passed"
