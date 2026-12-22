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
WORK=$(mktemp -d)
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

echo "markers at the project root"
check "doc catalog: a marker left in .claude/ declines nothing" lacks "tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub" bash "$DOC")"
touch "$P/.agents/no-doc-tooling"
check "doc catalog: the root's marker holds in a subdirectory" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/deeper" bash "$DOC")"

# An outer .agents/ wins over a nested checkout, as the binaries decide.
mkdir -p "$P/sub/nested"
git -C "$P/sub/nested" init -q
check "outer .agents/ wins over a nested checkout" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/nested" bash "$DOC")"

if (( fail )); then echo "project files notice: FAILED"; exit 1; fi
echo "project files notice: all passed"
