#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Core macro — generates the available ways table for session start.
# This is the archetype macro: other macros follow this pattern.
#
# A macro is a shell script referenced by a way's `macro: prepend` field.
# Its stdout is prepended to the way content before injection.
# Keep macros fast (no network, no heavy computation).

# The shipped ways root: this macro sits at its top.
WAYS_DIR="${BASH_SOURCE[0]%/*}"

# ── Skills context cost ────────────────────────────────────────
# Skills front-load instructions into early context (ROPE position 0-N).
# Too many degrades retrieval and instruction-following.

# `ways` exports the enabled plugin ids, one per line.
skill_count=0
[[ -n "${WAYS_ENABLED_PLUGINS:-}" ]] && skill_count=$(grep -c . <<< "$WAYS_ENABLED_PLUGINS")

if [[ "$skill_count" -gt 12 ]]; then
  echo "Skills loaded: ${skill_count} — **HIGH context cost.** Tell the user: \"You have ${skill_count} skills loaded. Each adds instructions to early context, degrading response quality. Run \`claude plugin list\` and disable unused ones. Aim for ≤5.\""
  echo ""
elif [[ "$skill_count" -gt 5 ]]; then
  echo "Skills loaded: ${skill_count} — moderate context cost. Suggest reviewing with \`claude plugin list\`."
  echo ""
fi

# ── Project notices ────────────────────────────────────────────
# They come before the list of ways: where a hook has no room for both, the
# end of this output is what is cut.
source "$WAYS_DIR/project-root.sh"

# Set `real` to <dir> with its symlinks resolved and no slash at the end.
# The `.` keeps a newline that ends the name, which $(...) would drop.
resolve() {  # resolve <dir>
  real=$(CDPATH='' cd -- "$1" >/dev/null 2>&1 && pwd -P && echo .) || return 1
  real=${real%$'\n.'}
}

# Offer one path on the invocation's ancestry. Never read the note or
# search siblings. A nested checkout or project has its own handoffs. The
# root and the startup directory are resolved first, so that two spellings
# of one directory compare equal. A path that holds a control character or
# a backtick is skipped, because it could add text of its own to the
# startup context.
offer_handoff() {
  local real root dir note
  resolve "$PROJECT_DIR" || return 0
  root=$(project_root "$real")
  resolve "${WAYS_START_DIR:-$PROJECT_DIR}" || return 0
  dir="$real"
  while [[ "$dir" == "$root" || "$dir" == "$root/"* ]]; do
    for note in "$dir/.agents/handoff.wrap.md" "$dir/handoff.wrap.md"; do
      printable "$note" || continue
      if [[ -f "$note" && ! -L "$note" && -r "$note" ]]; then
        printf '\nProject handoff available, left by this or another session, at `%s`.\n' "$note"
        return 0
      fi
    done
    [[ "$dir" == "$root" || -e "$dir/.git" || -d "$dir/.agents" ]] && break
    dir=${dir%/*}
  done
}

# ── Project files left in .claude/ ─────────────────────────────
# A transition notice for the move of a project's files from .claude/ to
# .agents/. A later release removes it once projects have moved their files.
#
# The binaries read none of these paths: gen2 has no .claude/ fallback. This
# macro only checks whether they exist, to tell the user about files gen2
# now ignores; it reads none of them as configuration. A session start runs
# `ways init`, which creates .agents/ in any git project before this macro
# runs, so the test is what remains in .claude/, not whether .agents/ is
# missing. A .claude/ways/ that holds only gen1's _template.md has nothing
# to move. The notice names the root, so a root whose path could add text of
# its own to the startup context gets none.
#
# References:
# - ADR-519 item 1: gen2 reads a project's files only from .agents/, and
#   the base guidance names the migration script for some releases.
left_in_claude() {
  if [[ -d "$ROOT/.claude" ]] && printable "$ROOT"; then
    left=()
    if [[ -d "$ROOT/.claude/ways" ]]; then
      n=$(find "$ROOT/.claude/ways" ! -type d ! -path "$ROOT/.claude/ways/_template.md" 2>/dev/null | wc -l | tr -d ' ')
      [[ "$n" -eq 1 ]] && left+=("\`.claude/ways/\` (1 file)")
      [[ "$n" -gt 1 ]] && left+=("\`.claude/ways/\` (${n} files)")
    fi
    for f in ways.yaml attend.yaml attend/sensors no-doc-tooling no-adr-tooling; do
      [[ -e "$ROOT/.claude/$f" ]] && left+=("\`.claude/$f\`")
    done

    if [[ ${#left[@]} -gt 0 ]]; then
      echo ""
      echo "## Project Files Left in .claude/"
      echo ""
      echo "This version of agent-ways reads a project's ways, settings, sensor specs and opt-out markers only from \`.agents/\`. It ignores these files in \`$ROOT/.claude/\`:"
      echo ""
      for f in "${left[@]}"; do echo "- $f"; done
      echo ""
      echo "Tell the user that agent-ways ignores these files until they move. To move them, the user runs this from the project's root, \`$ROOT\`, not from the agent-ways app directory:"
      echo ""
      echo '    "${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/scripts/migrate-to-agents"'
      echo ""
      echo "The script previews the moves and changes nothing. Run it again with \`--apply\` to move the files. A \`skip ... already exists\` line names a file that \`.agents/\` already holds in another form: the user merges the two by hand, or runs it with \`--apply --force\`, which replaces the file in \`.agents/\` and keeps it as \`<name>.replaced-<timestamp>\`."
    fi
  fi
}

project_notices() {
  PROJECT_DIR="${CLAUDE_PROJECT_DIR:-$PWD}"
  [[ -n "$PROJECT_DIR" && -d "$PROJECT_DIR" ]] && ! is_home "$PROJECT_DIR" || return 0
  ROOT=$(project_root "$PROJECT_DIR")
  [[ -n "$ROOT" ]] && ! is_home "$ROOT" || return 0
  offer_handoff
  left_in_claude
}
notices=$(project_notices)
notices=${notices#$'\n'}
[[ -n "$notices" ]] && printf '%s\n\n' "$notices"

# ── Available ways list ────────────────────────────────────────
# One line per domain: its top-level ways, each with the number of ways
# nested under it. A directory that holds ways but is not one names its
# children instead. The per-way trigger columns this list once carried ran
# past Claude Code's 10,000-character hook cap on their own (#634); the full
# list of way paths is the ways catalog way, shown on request.

source "${BASH_SOURCE[0]%/*}/way-ids.sh"

echo "## Available Ways"
echo ""

way_ids "$WAYS_DIR" | awk -F/ '
  NF == 1 { root[$1] = 1; seen[$1] = 1; next }
  { d = $1; k = d "/" $2; seen[d] = 1
    if (!(k in known)) { known[k] = 1; order[d] = (order[d] == "" ? "" : order[d] " ") $2 }
    if (NF == 2) { own[k] = 1 }
    else { n[k]++; rest = $0; sub(/^[^\/]*\/[^\/]*\//, "", rest)
           kids[k] = (kids[k] == "" ? "" : kids[k] ", ") rest } }
  END {
    cmd = "sort"
    for (d in seen) {
      line = ""
      m = split(order[d], ways, " ")
      for (i = 1; i <= m; i++) {
        k = d "/" ways[i]
        if (k in own) entry = ways[i] (n[k] > 0 ? " (" n[k] ")" : "")
        else entry = ways[i] "/{" kids[k] "}"
        line = line (i > 1 ? ", " : "") entry
      }
      print "- **" d "**" (d in root ? " (also a way)" : "") ": " line | cmd
    }
    close(cmd)
  }'

echo ""
echo "A count is the number of ways nested under that way. Ways fire on their own triggers; \`ways_search\` and \`ways_read\` look one up by id, such as \`softwaredev/code\`."
echo "Project-local ways: \`\$PROJECT/.agents/ways/{domain}/{way}/{way}.md\` override global."
