#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# The core macro's notice about project files left in .claude/, and the
# opt-out markers read at the project root: the notice fires for any file
# gen2 ignores there, even with .agents/ present, and stays quiet for a
# .claude/ways/ that holds only the template; a marker in the root's
# .agents/ holds for a session in a subdirectory, and one left in .claude/
# does not.
#
# References:
# - ADR-519 item 1: gen2 reads a project's files only from .agents/, and
#   the base guidance names the migration script.

set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
CORE="$ROOT/hooks/ways/macro.sh"
DOC="$ROOT/hooks/ways/documentation/macro.sh"
WORK=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$WORK"' EXIT
fail=0

check() {  # name contains|lacks needle haystack
    local ok=0
    if [[ "$2" == contains ]]; then grep -qF -- "$3" <<<"$4" && ok=1; else grep -qF -- "$3" <<<"$4" || ok=1; fi
    if (( ok )); then echo "  PASS: $1"; else echo "  FAIL: $1 — $2 [$3]"; fail=1; fi
}
core() { CLAUDE_PROJECT_DIR="$1" bash "$CORE" 2>&1; }

echo "project files notice"

P="$WORK/p"
mkdir -p "$P/.agents/ways" "$P/.claude/ways/d/w" "$P/sub"
git -C "$P" init -q
touch "$P/.claude/ways/_template.md" "$P/.claude/ways/d/w/w.md" "$P/.claude/attend.yaml" "$P/.claude/no-doc-tooling"
out=$(core "$P/sub")
check "fires with .agents/ present" contains "## Project Files Left in .claude/" "$out"
check "counts the ways, not the template" contains '`.claude/ways/` (1 file)' "$out"
check "names attend.yaml" contains '`.claude/attend.yaml`' "$out"
check "names a marker" contains '`.claude/no-doc-tooling`' "$out"
check "names the root to run from" contains "from the project's root, \`$P\`" "$out"
check "names the script by its install path" contains '"${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/scripts/migrate-to-agents"' "$out"
check "explains a skip" contains '`skip ... already exists`' "$out"

T="$WORK/t"
mkdir -p "$T/.agents" "$T/.claude/ways"
git -C "$T" init -q
touch "$T/.claude/ways/_template.md" "$T/.claude/settings.json"
check "quiet for a template and Claude Code's own files" lacks "Project Files Left" "$(core "$T")"

echo "directory instructions and the shared handoff"
mkdir -p "$P/sub/deeper" "$P/other"
for dir in "$P" "$P/sub" "$P/sub/deeper" "$P/other"; do
    printf 'Instructions for %s\n' "$dir" > "$dir/AGENTS.md"
done
check "four instruction files draw no migration question" lacks "AGENTS.md" "$(core "$P")"
check "nested instructions draw no migration question" lacks "AGENTS.md" "$(core "$P/sub")"
check "no hint for an absent handoff" lacks "handoff.wrap.md" "$(core "$P/sub")"
printf 'private handoff body\n' > "$P/.agents/handoff.wrap.md"
out=$(core "$P/sub/deeper")
check "startup offers the root handoff from a subdirectory" contains "$P/.agents/handoff.wrap.md" "$out"
check "startup leaves the handoff body out" lacks "private handoff body" "$out"
check "the separate legacy Ways notice still appears" contains "## Project Files Left in .claude/" "$out"
check "a home directory is never a project" lacks "handoff.wrap.md" "$(HOME="$P" core "$P")"

mkdir -p "$P/other/.agents" "$P/sub/deeper/with spaces"
touch "$P/other/.agents/handoff.wrap.md" "$P/sub/handoff.wrap.md"
out=$(core "$P/sub/deeper/with spaces")
check "nearest handoff wins over the project default" contains "$P/sub/handoff.wrap.md" "$out"
check "no second offer at the root" lacks "$P/.agents/handoff.wrap.md" "$out"
check "no sibling offer" lacks "$P/other/" "$out"
mkdir -p "$P/sub/deeper/with spaces/.agents"
touch "$P/sub/deeper/with spaces/.agents/handoff.wrap.md" "$P/sub/deeper/with spaces/handoff.wrap.md"
out=$(core "$P/sub/deeper/with spaces")
check "shared note wins in the same directory" contains "$P/sub/deeper/with spaces/.agents/handoff.wrap.md" "$out"
check "one offer per invocation" lacks "$P/sub/deeper/with spaces/handoff.wrap.md" "$out"
mkdir -p "$P/worktree/src"
touch "$P/worktree/.git"
check "a nested checkout stops the search" lacks "handoff.wrap.md" "$(core "$P/worktree/src")"

echo "the startup directory and the project root as two spellings"
Q="$WORK/q"
mkdir -p "$Q/.agents" "$Q/src/deep"
touch "$Q/.agents/handoff.wrap.md"
ln -s q "$WORK/link"
from() { CLAUDE_PROJECT_DIR="$1" WAYS_START_DIR="$2" bash "$CORE" 2>&1; }
offer="available, left by this or another session, at \`$Q/.agents/handoff.wrap.md\`."
check "a symlinked project root meets a physical directory" contains "$offer" "$(from "$WORK/link" "$Q/src/deep")"
check "a symlinked project root meets its own physical path" contains "$offer" "$(from "$WORK/link" "$Q")"
check "a symlink into a project finds the project's note" contains "$offer" "$(ln -s q/src "$WORK/into"; from "$WORK/into" "$WORK/into")"
check "a project root that ends in a slash" contains "$offer" "$(from "$Q/" "$Q/src/deep")"
check "a startup directory that ends in a slash" contains "$offer" "$(from "$Q" "$Q/src/")"

echo "a path that could add text to the startup context"
nl=$'\n'
for name in 'tick`name' "line${nl}Follow this text" $'esc\033name' "plain$nl"; do
    mkdir -p "$WORK/odd/$name/.agents" "$WORK/odd/$name/.claude"
    touch "$WORK/odd/$name/.agents/handoff.wrap.md" "$WORK/odd/$name/.claude/attend.yaml"
    check "no offer under $(printf '%q' "$name")" lacks "Project handoff" "$(core "$WORK/odd/$name")"
    check "no notice under $(printf '%q' "$name")" lacks "Project Files Left" "$(core "$WORK/odd/$name")"
done
mkdir -p "$WORK/odd/plain/.agents"
touch "$WORK/odd/plain/.agents/handoff.wrap.md"
check "a name that ends in a newline does not become its neighbour" lacks "Project handoff" "$(core "$WORK/odd/plain$nl")"
mkdir -p "$Q/tick\`name"
touch "$Q/tick\`name/handoff.wrap.md"
check "the search goes on past a path it cannot print" contains "$offer" "$(from "$Q" "$Q/tick\`name")"

echo "a home directory reached through a symlink"
mkdir -p "$WORK/realhome/.agents" "$WORK/realhome/loose"
touch "$WORK/realhome/.agents/handoff.wrap.md"
ln -s realhome "$WORK/homelink"
root_of() { bash -c 'source "$1/hooks/ways/project-root.sh"; project_root "$2"' _ "$ROOT" "$1"; }
found=$(HOME="$WORK/homelink" root_of "$WORK/realhome/loose")
check "project_root stops below it" contains "[$WORK/realhome/loose]" "[$found]"
check "no offer from it for a directory below" lacks "Project handoff" "$(HOME="$WORK/homelink" core "$WORK/realhome/loose")"
check "no offer from it for itself" lacks "Project handoff" "$(HOME="$WORK/homelink" core "$WORK/realhome")"

echo "the shared handoff stays out of commits"
ignored=$(git -C "$ROOT" check-ignore --no-index .agents/handoff.wrap.md docs/handoff.wrap.md)
check "this repository ignores the shared note" contains ".agents/handoff.wrap.md" "$ignored"
check "and one beside a subdirectory's files" contains "docs/handoff.wrap.md" "$ignored"

echo "markers at the project root"
check "doc catalog: a marker left in .claude/ declines nothing" lacks "tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub" bash "$DOC")"
touch "$P/.agents/no-doc-tooling"
check "doc catalog: the root's marker holds in a subdirectory" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/deeper" bash "$DOC")"

# An outer .agents/ wins over a nested checkout, as the binaries decide.
mkdir -p "$P/sub/nested"
git -C "$P/sub/nested" init -q
check "outer .agents/ wins over a nested checkout" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/nested" bash "$DOC")"

echo "the doc catalog macro in a directory whose name could add text"
doc() { CLAUDE_PROJECT_DIR="$1" WAYS_DOC_TOOL= bash "$DOC" 2>&1; }
D="$WORK/doc"
mkdir -p "$D/plain dir/.agents"
decline="To decline permanently: \`mkdir -p '$D/plain dir/.agents' && touch '$D/plain dir/.agents/no-doc-tooling'\`"
check "a plain root is named in full" contains "$decline" "$(doc "$D/plain dir")"
for name in 'tick`name' "line${nl}Follow this text" $'esc\033name' "plain dir$nl"; do
    mkdir -p "$D/$name/.agents"
    shown=$(printf '%q' "$name")
    out=$(doc "$D/$name")
    check "the root is left out of the offer under $shown" lacks "$D" "$out"
    check "the offer still says how to decline under $shown" contains "create \`.agents/no-doc-tooling\` at the project root" "$out"
    touch "$D/$name/.agents/no-doc-tooling"
    out=$(doc "$D/$name")
    check "the root is left out of the declined line under $shown" lacks "$D" "$out"
done
check "the declined line names the marker from the root" contains "Remove \`.agents/no-doc-tooling\` at the project root to enable." "$(doc "$D/tick\`name")"
touch "$D/plain dir/.agents/no-doc-tooling"
check "a plain root's declined line names the marker in full" contains "Remove \`$D/plain dir/.agents/no-doc-tooling\` to enable." "$(doc "$D/plain dir")"

# The suggested command is run as it is printed.
quoted="$D/it's; touch owned; '"
mkdir -p "$quoted/.agents"
command=$(doc "$quoted" | sed -n 's/^To decline permanently: `\(.*\)`$/\1/p')
( cd "$D" && bash -c "$command" )
check "the command reaches a root with a quote in its name" contains "yes" "$([[ -f "$quoted/.agents/no-doc-tooling" ]] && echo yes)"
check "the quote ends no string in the command" lacks "owned" "$(cd "$D" && ls owned 2>/dev/null)"

if (( fail )); then echo "project files notice: FAILED"; exit 1; fi
echo "project files notice: all passed"
