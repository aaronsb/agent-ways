#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Macro for documentation/markdown/density — names the file and the counts.
#
# postcheck.sh detects and records; this reads the record. That handoff exists
# because the post-tool scan (`ways hook post-tool`) discards postcheck stdout
# and reads only the exit code, and macro.sh itself gets no stdin and no arguments — so a
# session-scoped file is the only channel by which a reactive way can name the
# artifact it is reacting to (ADR-123, amended 2026-07-29).
#
# The numbers are the entire point of this way. A restated rule doesn't help,
# because the failure being addressed is that the writer cannot detect the
# violation while producing it. A count can.
#
# Silence is the correct output when there's nothing pending: the way body still
# fires, just without the measurements.
set -uo pipefail

# `ways show way` exports this for every macro. No guessing fallback: inferring
# the session from directory mtimes silently picks the wrong one whenever two
# sessions are active, and naming the wrong file is worse than naming none.
SESSION="${CLAUDE_SESSION_ID:-}"
[[ -n "$SESSION" ]] || exit 0

# A subagent's hooks report its parent's session id, so a fire injected into a
# subagent would take the parent's queue and name files the subagent never
# wrote. The queue is the session's own agent's to consume.
[[ "${WAYS_SCOPE:-}" == subagent ]] && exit 0

PENDING="${WAYS_SESSION_DIR:-${WAYS_SESSIONS_ROOT:?}/${SESSION}}/markdown-density/pending"
[[ -f "$PENDING" ]] || exit 0

NOW=$(date +%s)
TTL=900   # 15 minutes
# The way has to fit in one hook output, so the list stops at LIST_MAX bytes.
# A file past the first FULL_MAX bytes is named without its details.
FULL_MAX=2500
LIST_MAX=5000

# Claim by renaming before reading. Reading and then deleting would silently
# drop any entry a postcheck appended in between; rename is atomic, so a
# concurrent append lands on a fresh file and is reported next fire instead.
CLAIM="${PENDING}.consume.$$"
mv -f "$PENDING" "$CLAIM" 2>/dev/null || exit 0

# Consume unconditionally: a denied fire leaves entries behind, and reporting
# counts from twenty minutes ago is worse than reporting none.
COUNTS='^[0-9]+ [0-9]+ [0-9]+ [0-9]+$'
FRESH=()
PATHS=()
while IFS=$'\t' read -r stamp path words sig sig_rate dash_rate; do
  [[ -n "${path:-}" ]] || continue
  [[ "$stamp" =~ ^[0-9]+$ ]] || continue
  # A path that holds a control character or a backtick could add text of its
  # own to the agent's context, and so could a count that is not a number.
  [[ "$path" != *[[:cntrl:]\`]* ]] || continue
  [[ "$words $sig $sig_rate $dash_rate" =~ $COUNTS ]] || continue
  (( NOW - stamp <= TTL )) || continue
  FRESH+=("$(printf '`%s` — %s words, %s significance clauses (%s per 1k), %s em-dashes per 1k' \
    "$path" "$words" "$sig" "$sig_rate" "$dash_rate")")
  PATHS+=("$path")
done <"$CLAIM"

rm -f "$CLAIM"

(( ${#FRESH[@]} )) || exit 0

if (( ${#FRESH[@]} == 1 )); then
  printf '**Decoration density in markdown just written:** %s\n' "${FRESH[0]}"
else
  printf '**Decoration density in markdown just written:**\n'
  # In this locale ${#...} counts bytes, as the limits do, not characters.
  LC_ALL=C
  used=0 listed=0
  for entry in "${FRESH[@]}"; do
    (( used + ${#entry} > FULL_MAX )) && entry="\`${PATHS[listed]}\`"
    (( used + ${#entry} > LIST_MAX )) && break
    printf -- '- %s\n' "$entry"
    used=$(( used + ${#entry} + 3 ))
    listed=$(( listed + 1 ))
  done
  if (( listed < ${#FRESH[@]} )); then
    printf -- '- and %s more written in the last 15 minutes. `git status --short -uall -- "*.md"` lists the uncommitted ones; read those not named here again.\n' "$(( ${#FRESH[@]} - listed ))"
  fi
fi
