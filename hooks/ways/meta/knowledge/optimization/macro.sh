#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Macro: prepend way vocabulary health when the optimization way fires.
# Runs `ways author suggest` on every way that matches by meaning, shipped
# and project-local, and prints the ways with the highest gap ratio. The
# whole table grows with the corpus and would not fit in a hook output, so
# only `macro.sh --all`, run by hand, prints it.

ROWS=12
ALL=0
[[ "${1:-}" == "--all" ]] && ALL=1

if ! command -v ways &>/dev/null; then
  echo "**ways binary not found** — build with: \`make setup\` in the agent-ways app dir (see docs/install-guide.md)"
  exit 0
fi

# The shipped ways root, three levels above this macro. The macro's own
# folder is BASH_SOURCE cut at the last / or \ (Git Bash can hand a
# backslash path), or . when it has neither.
MACRO_SRC="${BASH_SOURCE[0]}"
MACRO_DIR="${MACRO_SRC%[/\\]*}"
[[ "$MACRO_DIR" == "$MACRO_SRC" ]] && MACRO_DIR=.
WAYS_DIR="$(cd "$MACRO_DIR/../../.." && pwd)"
# Unset when --all runs from an agent's shell rather than from a hook.
PROJECT_WAYS="${CLAUDE_PROJECT_DIR:-$PWD}/.agents/ways"

# match_types ROOT — one "match|file" line per way under ROOT. A file that
# does not open with a frontmatter fence is not a way. A way with a
# description and a vocabulary matches by meaning (embed); any other is named
# by the first trigger field it has.
match_types() {
  find -L "$1" -name "*.md" ! -name "*.check.md" -exec awk '
    function done() { if (open) print (d && v ? "embed" : (m ? m : "regex")) "|" file; open = 0 }
    FNR == 1 { done(); open = ($0 == "---"); fm = open; file = FILENAME; d = v = 0; m = ""; next }
    !fm { nextfile }
    /^---$/ { fm = 0; nextfile }
    /^description:/ { d = 1 }
    /^vocabulary:/ { v = 1 }
    !m && /^pattern:/ { m = "regex" }
    !m && /^files:/ { m = "file" }
    !m && /^commands:/ { m = "cmd" }
    !m && /^trigger:/ { m = "state" }
    END { done() }' {} + 2>/dev/null | sort -t'|' -k2
}

# rows ROOT LABEL — one "ratio|way|gaps|covered|unused|match" line per way
# under ROOT. The ratio, gaps / (gaps + covered) in percent, is -1 for a way
# that does not match by meaning, and -2 for one `ways author suggest` gave
# no counts for. A hook gives the macro three seconds, so the loop starts one
# process a way, `ways author suggest`.
rows() {
  local root="$1" label="$2" match file way said gaps covered unused
  local counts='suggest: ([0-9]+) gaps.*, ([0-9]+) covered, ([0-9]+) unused'
  while IFS='|' read -r match file; do
    way="${file#"$root"/}"
    way="${way%/*}$label"
    if [[ "$match" == embed ]]; then
      said=$(ways author suggest "$file" 2>&1 >/dev/null)
      if [[ ! "$said" =~ $counts ]]; then
        echo "-2|$way|?|?|?|embed"
        continue
      fi
      gaps=${BASH_REMATCH[1]} covered=${BASH_REMATCH[2]} unused=${BASH_REMATCH[3]}
      echo "$(( gaps + covered ? 100 * gaps / (gaps + covered) : 0 ))|$way|$gaps|$covered|$unused|embed"
    else
      echo "-1|$way|-|-|-|$match"
    fi
  done < <(match_types "$root")
}

# print_table — the rows on stdin, under a header
print_table() {
  local ratio way gaps covered unused match
  printf "%-45s %6s %6s %6s %6s %s\n" "Way" "Gap%" "Gaps" "Cover" "Unused" "Match"
  while IFS='|' read -r ratio way gaps covered unused match; do
    case "$ratio" in -1) ratio=- ;; -2) ratio='?' ;; esac
    printf "%-45s %6s %6s %6s %6s %s\n" "$way" "$ratio" "$gaps" "$covered" "$unused" "$match"
  done
}

table=$(rows "$WAYS_DIR" ""; [[ -d "$PROJECT_WAYS" ]] && rows "$PROJECT_WAYS" " (project)")

echo "## Current Way Health"
echo ""
if [[ $ALL -eq 1 ]]; then
  print_table <<< "$table"
  exit 0
fi

scored=$(grep -v '^-[12]|' <<< "$table")
total=$(grep -c . <<< "$table")
unscored=$(grep -c '^-2|' <<< "$table")
if [[ -z "$scored" ]]; then
  echo "The scores are unavailable: \`ways author suggest\` gave no counts for any of the $unscored ways that match by meaning. Run it on one way file to see why."
  exit 0
fi
matching=$(( $(grep -c . <<< "$scored") + unscored ))
left_out=""
[[ $unscored -gt 0 ]] && left_out=" \`ways author suggest\` gave no counts for $unscored of them, which are left out here."
echo "$matching of $total ways match by meaning.$left_out These have the highest gap ratio, the share of their repeated body terms that the vocabulary lacks:"
echo ""
sort -t'|' -k1,1nr -k3,3nr -k2,2 <<< "$scored" | head -n "$ROWS" | print_table
echo ""
printf "Every way, and how the others match: \`bash %q --all\`\n" "$WAYS_DIR/meta/knowledge/optimization/macro.sh"
