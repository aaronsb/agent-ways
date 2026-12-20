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

echo "markers at the project root"
mkdir -p "$P/sub/deeper"
printf 'x\n' > "$P/sub/AGENTS.md"
check "AGENTS.md notice without a marker" contains "## AGENTS.md Detected" "$(core "$P/sub")"
check "AGENTS.md notice names the root's marker" contains "\`$P/.agents/no-agents-migration\`" "$(core "$P/sub")"
touch "$P/.agents/no-agents-migration"
check "the root's marker holds in a subdirectory" lacks "AGENTS.md Detected" "$(core "$P/sub")"

check "doc catalog: a marker left in .claude/ declines nothing" lacks "tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub" bash "$DOC")"
touch "$P/.agents/no-doc-tooling"
check "doc catalog: the root's marker holds in a subdirectory" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/deeper" bash "$DOC")"

# An outer .agents/ wins over a nested checkout, as the binaries decide.
mkdir -p "$P/sub/nested"
git -C "$P/sub/nested" init -q
check "outer .agents/ wins over a nested checkout" contains "Documentation catalog tooling declined" "$(CLAUDE_PROJECT_DIR="$P/sub/nested" bash "$DOC")"

if (( fail )); then echo "project files notice: FAILED"; exit 1; fi
echo "project files notice: all passed"
